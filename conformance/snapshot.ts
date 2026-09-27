import { RepTree, compareOpId, isMoveNodeOp, opIdToString, type NodeOperation } from '../js/src/index';

export type Snapshot = {
  peerId: string;
  root: string | null;
  clocks: { move: number; prop: number };
  nodes: Record<string, { parent: string | null; children: string[]; props: Record<string, unknown>; transient: Record<string, unknown> }>;
  moveOps: string[];
  propOps: string[];
  pendingMoves: string[];
  pendingProps: string[];
  stateVectors: unknown;
};

/**
 * Everything that must match between two replicas. The Rust twin is `rust/src/snapshot.rs`; keep them in sync.
 * Reads a few private fields (clocks, pending ops, raw node state) on purpose: they are part of the contract.
 */
export function snapshotJs(tree: RepTree): Snapshot {
  const t = tree as any;
  const nodes: Snapshot['nodes'] = {};
  for (const node of tree.getAllNodes()) {
    const state = t.state.getNode(node.id);
    nodes[node.id] = {
      parent: state.parentId,
      children: [...state.children].sort(),
      props: Object.fromEntries(state.getAllProperties(false).map((p: any) => [p.key, p.value])),
      transient: Object.fromEntries(state.getTransientProperties().map((p: any) => [p.key, p.value])),
    };
  }
  const sortedIds = (ops: NodeOperation[]) => [...ops].sort((a, b) => compareOpId(a.id, b.id)).map(op => opIdToString(op.id));

  return normalize({
    peerId: tree.peerId,
    root: tree.root?.id ?? null,
    clocks: { move: t.moveClock, prop: t.propClock },
    nodes,
    moveOps: tree.getMoveOps().map(op => opIdToString(op.id)),
    propOps: sortedIds(tree.getAllOps().filter(op => !isMoveNodeOp(op))),
    pendingMoves: sortedIds([...t.pendingMovesWithMissingParent.values()].flat()),
    pendingProps: sortedIds([...t.pendingPropertiesWithMissingNode.values()].flat()),
    stateVectors: tree.getStateVectors(),
  });
}

/**
 * Puts a snapshot in comparable form: plain JSON, and the null node's creation time blanked.
 * Every empty tree writes `_c` on the null node with op id `1@<peerId>`, so two trees with the same
 * peer id (a peer and its twin) each keep their own timestamp under the same op id.
 */
export function normalize(snapshot: Snapshot): Snapshot {
  const s: Snapshot = JSON.parse(JSON.stringify(snapshot));
  const nullNode = s.nodes['0'];
  if (nullNode && '_c' in nullNode.props) nullNode.props._c = '<null node>';
  return s;
}

/** The part every fully synced replica must agree on: no peer id, clocks or transient overlays. */
export function sharedState(snapshot: Snapshot) {
  const { peerId, clocks, ...rest } = snapshot;
  const nodes = Object.fromEntries(Object.entries(rest.nodes).map(([id, { transient, ...node }]) => [id, node]));
  return { ...rest, nodes };
}
