import { expect } from 'vitest';
import { isMoveNodeOp, opIdToString, type NodeOperation } from '../js/src/index';
import { JsPeer, RustPeer, type Kind, type Peer, type RustProcess } from './peers';
import { sharedState, type Snapshot } from './snapshot';

/** Deterministic PRNG (mulberry32) so a failing seed replays exactly. */
export function rng(seed: number) {
  let a = seed >>> 0;
  const next = () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const below = (n: number) => Math.floor(next() * n);
  return {
    below,
    chance: (p: number) => next() < p,
    pick: <T>(items: readonly T[]): T => items[below(items.length)],
    shuffle: <T>(items: T[]): T[] => {
      for (let i = items.length - 1; i > 0; i--) {
        const j = below(i + 1);
        [items[i], items[j]] = [items[j], items[i]];
      }
      return items;
    },
  };
}

type Rng = ReturnType<typeof rng>;

// Peer ids that order differently under localeCompare and ordinal comparison.
export const PEER_IDS = ['peer-x', 'peer_y', 'Alice', 'alice', 'b'];

// Property values that stress JSON handling across the two languages.
const VALUES: unknown[] = [
  'plain', '', 'ünïcödé 🌳', 'with "quotes" and \\ and \n', 0, -1, 42, 0.1, -2.5e-7, 1e21, 9007199254740991,
  // Floats that need all 17 significant digits; a parser that isn't correctly rounded gets them wrong.
  1.8448356950295242, -11.530712999999999, 0.30000000000000004, -3.5083546492674403e-15, { p: [0.29101599999999994, 5e-324] },
  true, false, null, [], [1, 'two', null, [3]], {}, { nested: { deep: [true, { x: 1.5 }] } }, { '': 'empty key', 'a@b': 1 },
];
const KEYS = ['name', 'size', 'tags', 'k@1', 'ключ', '_c'];

/** A replica under test plus its twin in the other implementation. Both get exactly the same inputs. */
export class TwinPeer {
  /** Every batch of ops the replica applied, in order: its own local ops and everything merged. */
  readonly inputs: NodeOperation[][] = [];
  /** Node ids this replica has seen in a move op, so actions can target them. */
  readonly knownNodes = new Set<string>();

  constructor(readonly primary: Peer, readonly twin: Peer) {}

  static async create(rust: RustProcess, peerId: string, kind: Kind) {
    const js = JsPeer.create(peerId);
    const rs = await RustPeer.create(rust, peerId);
    const [primary, twin] = kind === 'js' ? [js, rs] : [rs, js];
    // Both start with the same null-node ops (same ids). Drop them from the local queues so every later
    // popLocalOps() holds exactly one edit's ops. Other replicas still get them through state-vector
    // sync, and a replay recreates them from the peer id.
    await primary.popLocalOps();
    await twin.popLocalOps();
    return new TwinPeer(primary, twin);
  }

  get peerId() {
    return this.primary.peerId;
  }

  /**
   * Runs a local edit on the primary and replays the resulting ops into the twin.
   * An edit either implementation rejects (creating under a parent it doesn't have) must change nothing.
   */
  async local(edit: (peer: Peer) => Promise<unknown>): Promise<NodeOperation[]> {
    const before = await this.primary.snapshot();
    try {
      await edit(this.primary);
    } catch (error) {
      if (!/parent node .* not found/i.test(String(error))) throw error;
      expect(await this.primary.popLocalOps(), `${this.primary.kind} left ops behind after rejecting an edit`).toEqual([]);
      expect(await this.primary.snapshot()).toEqual(before);
      return [];
    }
    const ops = await this.primary.popLocalOps();
    await this.twin.merge(ops);
    expect(await this.twin.popLocalOps()).toEqual([]);
    this.record(ops);
    await this.expectTwinsEqual('after a local edit');
    return ops;
  }

  async merge(ops: NodeOperation[]) {
    await this.primary.merge(ops);
    await this.twin.merge(ops);
    this.record(ops);
    await this.expectTwinsEqual('after a merge');
  }

  /** Ops `other` is missing, computed by both implementations. They must agree. */
  async missingFor(other: TwinPeer): Promise<NodeOperation[]> {
    const theirs = await other.primary.stateVectors();
    expect(await other.twin.stateVectors()).toEqual(theirs);
    const missing = await this.primary.missingOps(theirs);
    const twinMissing = await this.twin.missingOps(theirs);
    expect(twinMissing.map(idOf)).toEqual(missing.map(idOf));
    return missing;
  }

  async expectTwinsEqual(context: string) {
    const [a, b] = [await this.primary.snapshot(), await this.twin.snapshot()];
    if (JSON.stringify(a) !== JSON.stringify(b)) {
      expect(b, `${context}: ${this.twin.kind} twin of ${this.peerId} diverged from ${this.primary.kind}`).toEqual(a);
    }
  }

  /** The JS side's snapshot, whichever side is primary. */
  jsSnapshot(): Promise<Snapshot> {
    return (this.primary.kind === 'js' ? this.primary : this.twin).snapshot();
  }

  private record(ops: NodeOperation[]) {
    if (ops.length === 0) return;
    this.inputs.push(ops);
    for (const op of ops) if (isMoveNodeOp(op)) this.knownNodes.add(op.targetId);
  }

  async close() {
    await this.primary.close();
    await this.twin.close();
  }
}

const idOf = (op: NodeOperation) => `${isMoveNodeOp(op) ? 'move' : 'prop'}:${opIdToString(op.id)}`;

export type SessionOptions = {
  seed: number;
  steps: number;
  peers?: number;
  /** Compare every twin pair after every step, not only the peer that just acted. */
  checkAllEveryStep?: boolean;
};

/**
 * A random session: peers alternate between JS and Rust primaries, make random edits (cycles, deletes,
 * missing parents and all), exchange ops through shuffled, duplicated, delayed inboxes and through
 * state-vector sync, and finish with a full sync. Twins are compared after every step, and all replicas
 * must agree at the end.
 */
export async function runSession(rust: RustProcess, options: SessionOptions) {
  const r = rng(options.seed);
  const peerCount = options.peers ?? 4;
  const peers: TwinPeer[] = [];
  for (let i = 0; i < peerCount; i++) {
    peers.push(await TwinPeer.create(rust, PEER_IDS[i % PEER_IDS.length], i % 2 === 0 ? 'js' : 'rust'));
  }
  const inboxes: NodeOperation[][] = peers.map(() => []);
  const broadcast = (from: number, ops: NodeOperation[]) => {
    inboxes.forEach((inbox, i) => i !== from && inbox.push(...ops));
  };

  let root = '';
  broadcast(0, await peers[0].local(async p => (root = await p.createRoot())));

  for (let step = 0; step < options.steps; step++) {
    const i = r.below(peers.length);
    const peer = peers[i];
    const context = `seed ${options.seed} step ${step}`;
    const nodes = [...peer.knownNodes].filter(id => id !== '0');
    const movable = nodes.filter(id => id !== root);
    const action = r.below(100);

    if (action < 18 && nodes.length > 0) {
      const props = r.chance(0.3) ? { [r.pick(KEYS)]: r.pick(VALUES) } : undefined;
      broadcast(i, await peer.local(p => p.newNode(r.pick(nodes), props)));
    } else if (action < 33 && movable.length > 0) {
      broadcast(i, await peer.local(p => p.moveNode(r.pick(movable), r.pick(nodes))));
    } else if (action < 38 && movable.length > 0) {
      broadcast(i, await peer.local(p => p.deleteNode(r.pick(movable))));
    } else if (action < 55 && nodes.length > 0) {
      const value = r.chance(0.15) ? undefined : r.pick(VALUES);
      broadcast(i, await peer.local(p => p.setProperty(r.pick(nodes), r.pick(KEYS), value)));
    } else if (action < 60 && nodes.length > 0) {
      broadcast(i, await peer.local(p => p.setTransientProperty(r.pick(nodes), r.pick(KEYS), r.pick(VALUES))));
    } else if (action < 63 && nodes.length > 0) {
      broadcast(i, await peer.local(p => p.commitTransients(r.pick(nodes))));
    } else if (action < 88) {
      await deliver(r, peer, inboxes[i]);
    } else {
      const other = peers[(i + 1 + r.below(peers.length - 1)) % peers.length];
      await other.merge(await peer.missingFor(other));
    }

    // The acting peer's twins were compared inside local() and merge().
    if (options.checkAllEveryStep) {
      for (const p of peers) await p.expectTwinsEqual(context);
    }
  }

  await fullSync(peers, inboxes);
  for (const p of peers) await p.expectTwinsEqual(`seed ${options.seed} after full sync`);

  const expected = sharedState(await peers[0].primary.snapshot());
  for (const p of peers.slice(1)) {
    expect(sharedState(await p.primary.snapshot()), `seed ${options.seed}: ${p.primary.kind} ${p.peerId} did not converge`).toEqual(expected);
  }

  return peers;
}

/** Takes a random subset of the inbox (the rest is delayed), maybe duplicates an op, shuffles, and merges. */
async function deliver(r: Rng, peer: TwinPeer, inbox: NodeOperation[]) {
  const delayRate = r.chance(0.5) ? 0.5 : 0;
  const batch: NodeOperation[] = [];
  const delayed: NodeOperation[] = [];
  for (const op of inbox) (r.chance(delayRate) ? delayed : batch).push(op);
  inbox.splice(0, inbox.length, ...delayed);
  if (batch.length > 0 && r.chance(0.3)) batch.push(r.pick(batch));
  await peer.merge(r.shuffle(batch));
}

/** Drains every inbox, then syncs every pair with state vectors until nobody is missing anything. */
export async function fullSync(peers: TwinPeer[], inboxes: NodeOperation[][] = []) {
  for (let i = 0; i < inboxes.length; i++) {
    if (inboxes[i].length > 0) await peers[i].merge(inboxes[i].splice(0));
  }
  for (let round = 0; round < 3; round++) {
    let moved = 0;
    for (const a of peers) {
      for (const b of peers) {
        if (a === b) continue;
        const missing = await a.missingFor(b);
        moved += missing.length;
        if (missing.length > 0) await b.merge(missing);
      }
    }
    if (moved === 0) return;
  }
  throw new Error('peers still exchanging ops after 3 full sync rounds');
}
