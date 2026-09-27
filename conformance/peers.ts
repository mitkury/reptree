import { spawn, type ChildProcessWithoutNullStreams } from 'node:child_process';
import { existsSync } from 'node:fs';
import { resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { RepTree, type NodeOperation, type StateVectors } from '../js/src/index';
import { normalize, snapshotJs, type Snapshot } from './snapshot';

export type Kind = 'js' | 'rust';

/** One replica, backed by either implementation. Ops cross this interface as plain JSON, like on a wire. */
export interface Peer {
  readonly kind: Kind;
  readonly peerId: string;
  createRoot(): Promise<string>;
  newNode(parentId: string, props?: Record<string, unknown>): Promise<string>;
  moveNode(nodeId: string, parentId: string): Promise<void>;
  deleteNode(nodeId: string): Promise<void>;
  /** `undefined` deletes the property. */
  setProperty(nodeId: string, key: string, value: unknown): Promise<void>;
  setTransientProperty(nodeId: string, key: string, value: unknown): Promise<void>;
  commitTransients(nodeId: string): Promise<void>;
  popLocalOps(): Promise<NodeOperation[]>;
  merge(ops: NodeOperation[]): Promise<void>;
  allOps(): Promise<NodeOperation[]>;
  stateVectors(): Promise<StateVectors>;
  missingOps(theirs: StateVectors): Promise<NodeOperation[]>;
  snapshot(): Promise<Snapshot>;
  close(): Promise<void>;
}

const wire = <T>(value: T): T => (value === undefined ? value : JSON.parse(JSON.stringify(value)));

export class JsPeer implements Peer {
  readonly kind = 'js';
  private constructor(private tree: RepTree) {}

  static create(peerId: string) {
    return new JsPeer(new RepTree(peerId));
  }

  static fromOps(peerId: string, ops: NodeOperation[]) {
    return new JsPeer(new RepTree(peerId, wire(ops)));
  }

  get peerId() { return this.tree.peerId; }
  async createRoot() { return this.tree.createRoot().id; }
  async newNode(parentId: string, props?: Record<string, unknown>) { return this.tree.newNode(parentId, wire(props ?? null)).id; }
  async moveNode(nodeId: string, parentId: string) { this.tree.moveNode(nodeId, parentId); }
  async deleteNode(nodeId: string) { this.tree.deleteNode(nodeId); }
  async setProperty(nodeId: string, key: string, value: unknown) { this.tree.setNodeProperty(nodeId, key, wire(value) as any); }
  async setTransientProperty(nodeId: string, key: string, value: unknown) { this.tree.setTransientNodeProperty(nodeId, key, wire(value) as any); }
  async commitTransients(nodeId: string) { this.tree.commitTransients(nodeId); }
  async popLocalOps() { return wire(this.tree.popLocalOps()); }
  async merge(ops: NodeOperation[]) { this.tree.merge(wire(ops)); }
  async allOps() { return wire([...this.tree.getAllOps()]); }
  async stateVectors() { return wire(this.tree.getStateVectors()!) as StateVectors; }
  async missingOps(theirs: StateVectors) { return wire(this.tree.getMissingOps(wire(theirs))); }
  async snapshot() { return snapshotJs(this.tree); }
  async close() { this.tree.dispose(); }
}

const RUST_PEER_BIN = resolve(__dirname, '../target/debug/reptree-peer');

/** One `reptree-peer` process hosting any number of Rust trees. */
export class RustProcess {
  private child: ChildProcessWithoutNullStreams;
  private waiting: { resolve: (v: any) => void; reject: (e: Error) => void }[] = [];
  private nextHandle = 0;

  constructor() {
    if (!existsSync(RUST_PEER_BIN)) {
      throw new Error(`${RUST_PEER_BIN} not found. Run "cargo build --bin reptree-peer" (npm run test:conformance does it).`);
    }
    this.child = spawn(RUST_PEER_BIN, [], { stdio: ['pipe', 'pipe', 'pipe'] });
    createInterface({ input: this.child.stdout }).on('line', line => {
      const waiter = this.waiting.shift();
      if (!waiter) throw new Error(`unexpected output from reptree-peer: ${line}`);
      const response = JSON.parse(line);
      if (response.ok) waiter.resolve(response.result);
      else waiter.reject(new Error(`reptree-peer: ${response.error}`));
    });
    let stderr = '';
    this.child.stderr.on('data', chunk => (stderr += chunk));
    this.child.on('exit', code => {
      for (const waiter of this.waiting.splice(0)) waiter.reject(new Error(`reptree-peer exited with ${code}: ${stderr}`));
    });
  }

  request(body: Record<string, unknown>): Promise<any> {
    return new Promise((resolve, reject) => {
      this.waiting.push({ resolve, reject });
      this.child.stdin.write(JSON.stringify(body) + '\n');
    });
  }

  newHandle() {
    return `t${this.nextHandle++}`;
  }

  close() {
    this.child.stdin.end();
  }
}

export class RustPeer implements Peer {
  readonly kind = 'rust';
  private constructor(private rust: RustProcess, private tree: string, readonly peerId: string) {}

  static async create(rust: RustProcess, peerId: string) {
    const peer = new RustPeer(rust, rust.newHandle(), peerId);
    await peer.call('new', { peerId });
    return peer;
  }

  static async fromOps(rust: RustProcess, peerId: string, ops: NodeOperation[]) {
    const peer = new RustPeer(rust, rust.newHandle(), peerId);
    await peer.call('fromOps', { peerId, ops });
    return peer;
  }

  private call(cmd: string, args: Record<string, unknown> = {}) {
    return this.rust.request({ cmd, tree: this.tree, ...args });
  }

  createRoot() { return this.call('createRoot'); }
  newNode(parentId: string, props?: Record<string, unknown>) { return this.call('newNode', { parentId, props }); }
  moveNode(nodeId: string, parentId: string) { return this.call('moveNode', { nodeId, parentId }); }
  deleteNode(nodeId: string) { return this.call('deleteNode', { nodeId }); }
  setProperty(nodeId: string, key: string, value: unknown) { return this.call('setProperty', { nodeId, key, value }); }
  setTransientProperty(nodeId: string, key: string, value: unknown) { return this.call('setTransientProperty', { nodeId, key, value }); }
  commitTransients(nodeId: string) { return this.call('commitTransients', { nodeId }); }
  popLocalOps() { return this.call('popLocalOps'); }
  merge(ops: NodeOperation[]) { return this.call('merge', { ops }); }
  allOps() { return this.call('allOps'); }
  stateVectors() { return this.call('stateVectors'); }
  missingOps(theirs: StateVectors) { return this.call('missingOps', { stateVectors: theirs }); }
  async snapshot() { return normalize(await this.call('snapshot')); }
  async close() { await this.call('drop'); }
}
