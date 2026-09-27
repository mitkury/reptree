use serde_json::{json, Map, Value};

use crate::op_id::{compare_utf16, OpId};
use crate::tree::RepTree;

/// A canonical JSON view of everything that must match between replicas and between the JS and
/// Rust implementations. The JS twin lives in `conformance/snapshot.ts`; keep them in sync.
pub fn snapshot(tree: &RepTree) -> Value {
    let mut nodes = Map::new();
    for id in tree.node_ids() {
        let mut children = tree.children_ids(id);
        children.sort_by(|a, b| compare_utf16(a, b));
        let props: Map<String, Value> = tree
            .persistent_properties(id)
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        let transient: Map<String, Value> = tree.transient_properties(id).iter().cloned().collect();
        nodes.insert(
            id.to_string(),
            json!({
                "parent": tree.parent_id(id).flatten(),
                "children": children,
                "props": props,
                "transient": transient,
            }),
        );
    }

    let move_ops: Vec<String> = tree.move_ops().map(|op| op.id.to_string()).collect();
    let prop_ops = sorted_ids(tree.property_ops().map(|op| op.id));
    let pending_moves = sorted_ids(tree.pending_move_ops().map(|op| op.id.clone()));
    let pending_props = sorted_ids(tree.pending_property_ops().map(|op| op.id.clone()));

    json!({
        "peerId": tree.peer_id(),
        "root": tree.root(),
        "clocks": { "move": tree.move_clock(), "prop": tree.prop_clock() },
        "nodes": nodes,
        "moveOps": move_ops,
        "propOps": prop_ops,
        "pendingMoves": pending_moves,
        "pendingProps": pending_props,
        "stateVectors": tree.state_vectors(),
    })
}

fn sorted_ids(ids: impl Iterator<Item = OpId>) -> Vec<String> {
    let mut ids: Vec<OpId> = ids.collect();
    ids.sort();
    ids.into_iter().map(|id| id.to_string()).collect()
}
