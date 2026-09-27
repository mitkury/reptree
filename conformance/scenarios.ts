import type { RustProcess } from './peers';
import { TwinPeer } from './session';

export type Scenario = {
  name: string;
  /** Replicas can legitimately disagree on `root` (two concurrent createRoot calls pick by arrival order). */
  rootMayDiffer?: boolean;
  run(rust: RustProcess): Promise<TwinPeer[]>;
};

const pair = (rust: RustProcess, a = 'alice', b = 'bob') =>
  Promise.all([TwinPeer.create(rust, a, 'js'), TwinPeer.create(rust, b, 'rust')]);

/** A creates a root and some children, and B receives all of it. */
async function sharedStart(rust: RustProcess, children: number, ids?: [string, string]) {
  const [a, b] = await pair(rust, ...(ids ?? []));
  let root = '';
  const kids: string[] = [];
  await b.merge(await a.local(async p => (root = await p.createRoot())));
  for (let i = 0; i < children; i++) {
    await b.merge(await a.local(async p => kids.push(await p.newNode(root))));
  }
  return { a, b, root, kids };
}

export const SCENARIOS: Scenario[] = [
  {
    name: 'concurrent-moves-make-a-cycle',
    async run(rust) {
      const { a, b, kids: [x, y] } = await sharedStart(rust, 2);
      const fromA = await a.local(p => p.moveNode(x, y));
      const fromB = await b.local(p => p.moveNode(y, x));
      await a.merge(fromB);
      await b.merge(fromA);
      return [a, b];
    },
  },
  {
    name: 'ops-delivered-backwards',
    async run(rust) {
      const [a, b] = await pair(rust);
      let parent = '';
      const ops = [...(await a.local(async p => (parent = await p.createRoot())))];
      for (let depth = 0; depth < 20; depth++) {
        ops.push(...(await a.local(async p => (parent = await p.newNode(parent, { depth })))));
      }
      for (const op of ops.reverse()) await b.merge([op]);
      return [a, b];
    },
  },
  {
    name: 'same-counter-tie-breaks-on-peer-id',
    async run(rust) {
      // localeCompare and ordinal order disagree on these two ids.
      const { a, b, root, kids: [x, y] } = await sharedStart(rust, 2, ['peer-x', 'peer_y']);
      const fromA = [...(await a.local(p => p.setProperty(root, 'title', 'from a'))), ...(await a.local(p => p.moveNode(x, y)))];
      const fromB = [...(await b.local(p => p.setProperty(root, 'title', 'from b'))), ...(await b.local(p => p.moveNode(y, x)))];
      await a.merge(fromB);
      await b.merge(fromA);
      return [a, b];
    },
  },
  {
    name: 'delete-races-edits-on-the-deleted-node',
    async run(rust) {
      const { a, b, kids: [x, y] } = await sharedStart(rust, 2);
      const fromA = await a.local(p => p.deleteNode(x));
      const fromB = [...(await b.local(p => p.setProperty(x, 'name', 'still here'))), ...(await b.local(p => p.moveNode(y, x)))];
      await a.merge(fromB);
      await b.merge(fromA);
      return [a, b];
    },
  },
  {
    name: 'property-delete-races-a-set',
    async run(rust) {
      const { a, b, root } = await sharedStart(rust, 0);
      await b.merge(await a.local(p => p.setProperty(root, 'k', 1)));
      const fromA = await a.local(p => p.setProperty(root, 'k', undefined));
      const fromB = await b.local(p => p.setProperty(root, 'k', { v: 2 }));
      await a.merge(fromB);
      await b.merge(fromA);
      return [a, b];
    },
  },
  {
    name: 'transient-overlay-and-commit',
    async run(rust) {
      const { a, b, root } = await sharedStart(rust, 0);
      await b.merge(await a.local(p => p.setProperty(root, 'name', 'saved')));
      await a.local(p => p.setTransientProperty(root, 'name', 'draft'));
      await a.local(p => p.setTransientProperty(root, 'tags', ['x']));
      await a.merge(await b.local(p => p.setProperty(root, 'tags', ['newer persistent'])));
      await b.merge(await a.local(p => p.commitTransients(root)));
      return [a, b];
    },
  },
  {
    name: 'edits-on-nodes-that-have-not-arrived',
    async run(rust) {
      const [a, b] = await pair(rust);
      let root = '';
      let child = '';
      const rootOps = await a.local(async p => (root = await p.createRoot()));
      const childOps = await a.local(async p => (child = await p.newNode(root)));
      const c = await TwinPeer.create(rust, 'carol', 'js');
      // b (Rust) and c (JS) get the child without its parent, then edit the node they can't see yet.
      for (const peer of [b, c]) {
        await peer.merge(childOps);
        await peer.local(p => p.newNode(child)); // rejected: the parent is not in the tree
        await peer.local(p => p.setTransientProperty(child, 'draft', 1)); // dropped, but the clock moves
        await peer.local(p => p.setProperty(child, 'k', peer.peerId)); // waits for the node
        await peer.local(p => p.moveNode(`ghost-${peer.peerId}`, child)); // waits for its parent
        await peer.merge(rootOps);
      }
      return [a, b, c];
    },
  },
  {
    name: 'two-peers-create-a-root',
    rootMayDiffer: true,
    async run(rust) {
      const [a, b] = await pair(rust);
      const fromA = await a.local(p => p.createRoot());
      const fromB = await b.local(p => p.createRoot());
      await a.merge(fromB);
      await b.merge(fromA);
      return [a, b];
    },
  },
];
