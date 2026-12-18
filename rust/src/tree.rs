use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use serde_json::Value;

use crate::op_id::OpId;
use crate::ops::{MoveOp, Op, SetPropertyOp};
use crate::state_vector::StateVectors;
use crate::util::{new_node_id, now_iso};

/// Deleted nodes are moved under this node.
pub const NULL_NODE_ID: &str = "0";
/// Every created node gets its creation time (ISO 8601) under this key.
pub const CREATED_AT_KEY: &str = "_c";

type NodeIdx = usize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    RootAlreadyExists,
    NoRootInOps,
    ParentNotFound(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::RootAlreadyExists => write!(f, "root node already exists"),
            Error::NoRootInOps => write!(f, "there has to be a root node in the operations"),
            Error::ParentNotFound(id) => write!(f, "parent node {id} not found"),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Debug)]
struct NodeState {
    id: Arc<str>,
    parent: Option<NodeIdx>,
    /// In arrival order, like `getChildrenIds` in JS.
    children: Vec<NodeIdx>,
    /// This node's retained property ops, deletes included, as indexes into `RepTree::props`.
    /// A value lives once, in its retained op.
    props: Vec<usize>,
    /// Visible transient overlay.
    transient_props: Vec<(String, Value)>,
    /// Latest transient op id per key. Outlives the overlay when a transient op deletes it.
    transient_ops: Vec<(String, OpId)>,
}

/// The winning op for one (node, key). Stores the node as an index instead of repeating its id.
#[derive(Debug)]
struct RetainedProp {
    id: OpId,
    node: NodeIdx,
    key: Arc<str>,
    value: Option<Value>,
}

#[derive(Debug)]
struct LoggedMove {
    op: MoveOp,
    /// A new node and a previously parentless node both have no incoming edge to restore.
    parent_before: Option<NodeIdx>,
}

/// A replicated tree: a move-tree CRDT for structure and LWW registers for properties.
/// Port of the `RepTree` class from the reptree npm package; both must converge identically.
#[derive(Debug)]
pub struct RepTree {
    peer_id: Arc<str>,
    move_clock: u64,
    prop_clock: u64,
    nodes: Vec<NodeState>,
    node_index: HashMap<Arc<str>, NodeIdx>,
    /// Sorted by op id.
    move_ops: Vec<LoggedMove>,
    /// Winning op per (node, key), in first-seen order like the JS Map.
    props: Vec<RetainedProp>,
    /// Property keys, interned: the same few keys repeat on every node.
    keys: HashSet<Arc<str>>,
    local_ops: Vec<Op>,
    pending_moves: HashMap<String, Vec<MoveOp>>,
    pending_props: HashMap<String, Vec<SetPropertyOp>>,
    seen_moves: HashSet<OpId>,
    seen_props: HashSet<OpId>,
    state_vectors: StateVectors,
}

impl RepTree {
    /// An empty tree. Like JS, it emits a move op for the null node.
    pub fn new(peer_id: &str) -> Self {
        let mut tree = Self::blank(peer_id);
        tree.new_node_internal(NULL_NODE_ID, None);
        tree
    }

    /// Replicates a tree from its ops. The ops must contain a root.
    pub fn from_ops(peer_id: &str, ops: impl IntoIterator<Item = Op>) -> Result<Self, Error> {
        let mut ops = ops.into_iter().peekable();
        if ops.peek().is_none() {
            return Ok(Self::new(peer_id));
        }
        let mut tree = Self::blank(peer_id);
        tree.merge(ops);
        if tree.root().is_none() {
            return Err(Error::NoRootInOps);
        }
        Ok(tree)
    }

    pub fn replicate(&self, new_peer_id: &str) -> Result<Self, Error> {
        Self::from_ops(new_peer_id, self.all_ops())
    }

    fn blank(peer_id: &str) -> Self {
        RepTree {
            peer_id: peer_id.into(),
            move_clock: 0,
            prop_clock: 0,
            nodes: Vec::new(),
            node_index: HashMap::new(),
            move_ops: Vec::new(),
            props: Vec::new(),
            keys: HashSet::new(),
            local_ops: Vec::new(),
            pending_moves: HashMap::new(),
            pending_props: HashMap::new(),
            seen_moves: HashSet::new(),
            seen_props: HashSet::new(),
            state_vectors: StateVectors::default(),
        }
    }

    pub fn peer_id(&self) -> &str {
        &self.peer_id
    }

    pub fn move_clock(&self) -> u64 {
        self.move_clock
    }

    pub fn prop_clock(&self) -> u64 {
        self.prop_clock
    }

    // --- Reading ---

    /// Concurrent roots are ordered by the creating move's ID, never by arrival.
    pub fn root(&self) -> Option<&str> {
        self.move_ops()
            .find(|op| {
                op.parent_id.is_none()
                    && op.target_id != NULL_NODE_ID
                    && self.parent_id(&op.target_id) == Some(None)
            })
            .map(|op| op.target_id.as_str())
    }

    pub fn has_node(&self, id: &str) -> bool {
        self.node_index.contains_key(id)
    }

    /// All node ids, including the null node, in creation order.
    pub fn node_ids(&self) -> impl Iterator<Item = &str> {
        self.nodes.iter().map(|n| &*n.id)
    }

    /// `None` if the node does not exist, `Some(None)` for a parentless node.
    pub fn parent_id(&self, id: &str) -> Option<Option<&str>> {
        let node = self.node(id)?;
        Some(node.parent.map(|p| &*self.nodes[p].id))
    }

    /// Children in arrival order.
    pub fn children_ids(&self, id: &str) -> Vec<&str> {
        match self.node(id) {
            Some(node) => node.children.iter().map(|&c| &*self.nodes[c].id).collect(),
            None => Vec::new(),
        }
    }

    /// Children ordered by creation time (`_c`), nodes without one first. Mirrors `getChildren` in JS,
    /// except that `_c` is compared as a string, which matches for the ISO timestamps RepTree writes.
    pub fn children(&self, id: &str) -> Vec<&str> {
        let Some(node) = self.node(id) else {
            return Vec::new();
        };
        let mut children: Vec<&NodeState> = node.children.iter().map(|&c| &self.nodes[c]).collect();
        let created_at = |n: &NodeState| match find(&n.transient_props, CREATED_AT_KEY)
            .or_else(|| self.persistent(n, CREATED_AT_KEY))
        {
            Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
            _ => None,
        };
        children.sort_by_cached_key(|n| created_at(n));
        children.into_iter().map(|n| &*n.id).collect()
    }

    /// The property value, with the transient overlay on top.
    pub fn property(&self, id: &str, key: &str) -> Option<&Value> {
        let node = self.node(id)?;
        find(&node.transient_props, key).or_else(|| self.persistent(node, key))
    }

    pub fn persistent_property(&self, id: &str, key: &str) -> Option<&Value> {
        self.persistent(self.node(id)?, key)
    }

    pub fn persistent_properties(&self, id: &str) -> Vec<(&str, &Value)> {
        let Some(node) = self.node(id) else {
            return Vec::new();
        };
        node.props
            .iter()
            .map(|&s| &self.props[s])
            .filter_map(|p| Some((&*p.key, p.value.as_ref()?)))
            .collect()
    }

    pub fn transient_properties(&self, id: &str) -> &[(String, Value)] {
        self.node(id)
            .map(|n| n.transient_props.as_slice())
            .unwrap_or(&[])
    }

    /// Transient properties first, then persistent ones they don't override (same as JS).
    pub fn properties(&self, id: &str) -> Vec<(&str, &Value)> {
        let Some(node) = self.node(id) else {
            return Vec::new();
        };
        let mut result: Vec<(&str, &Value)> = node
            .transient_props
            .iter()
            .map(|(k, v)| (k.as_str(), v))
            .collect();
        for (k, v) in self.persistent_properties(id) {
            if find(&node.transient_props, k).is_none() {
                result.push((k, v));
            }
        }
        result
    }

    pub fn would_move_create_cycle(&self, target_id: &str, parent_id: Option<&str>) -> bool {
        let Some(parent_id) = parent_id else {
            return false;
        };
        if target_id == parent_id {
            return true;
        }
        match (
            self.node_index.get(parent_id),
            self.node_index.get(target_id),
        ) {
            (Some(&parent), Some(&target)) => self.creates_cycle(target, parent),
            _ => false,
        }
    }

    // --- Ops ---

    pub fn move_ops(&self) -> impl Iterator<Item = &MoveOp> {
        self.move_ops.iter().map(|m| &m.op)
    }

    /// The retained property ops: the LWW winner for every (node, key). Built on demand, since the
    /// tree stores them without repeating node ids.
    pub fn property_ops(&self) -> impl Iterator<Item = SetPropertyOp> + '_ {
        self.props.iter().map(|p| self.retained_op(p))
    }

    /// Include unresolved edits so saving and reloading while waiting for a parent is lossless.
    pub fn all_ops(&self) -> Vec<Op> {
        self.move_ops()
            .chain(self.pending_move_ops())
            .cloned()
            .map(Op::Move)
            .chain(
                self.property_ops()
                    .chain(self.pending_property_ops().cloned())
                    .map(Op::SetProperty),
            )
            .collect()
    }

    /// Ops created locally since the last call, including transient ones.
    pub fn pop_local_ops(&mut self) -> Vec<Op> {
        std::mem::take(&mut self.local_ops)
    }

    /// Moves waiting for their parent to appear.
    pub fn pending_move_ops(&self) -> impl Iterator<Item = &MoveOp> {
        self.pending_moves.values().flatten()
    }

    /// Property ops waiting for their node to appear.
    pub fn pending_property_ops(&self) -> impl Iterator<Item = &SetPropertyOp> {
        self.pending_props.values().flatten()
    }

    pub fn state_vectors(&self) -> &StateVectors {
        &self.state_vectors
    }

    /// Ops the other side is missing according to its state vectors, sorted by op id within each stream.
    /// Every retained op is in our own vectors, so "missing" is simply "not in theirs".
    pub fn missing_ops(&self, theirs: &StateVectors) -> Vec<Op> {
        // The move log is already sorted by op id.
        let moves = self.move_ops().filter(|op| !theirs.moves.contains(&op.id));
        let mut props: Vec<&RetainedProp> = self
            .props
            .iter()
            .filter(|p| !theirs.props.contains(&p.id))
            .collect();
        props.sort_by(|a, b| a.id.cmp(&b.id));

        moves
            .cloned()
            .map(Op::Move)
            .chain(
                props
                    .into_iter()
                    .map(|p| Op::SetProperty(self.retained_op(p))),
            )
            .collect()
    }

    /// Applies foreign ops: all moves first, then all property ops, skipping ops already seen.
    pub fn merge(&mut self, ops: impl IntoIterator<Item = Op>) {
        let mut props = Vec::new();
        for op in ops {
            match op {
                Op::Move(op) => {
                    if !self.seen_moves.contains(&op.id) {
                        self.apply_move(op);
                    }
                }
                Op::SetProperty(op) => props.push(op),
            }
        }
        for op in props {
            if !self.seen_props.contains(&op.id) {
                self.apply_property(op);
            }
        }
    }

    // --- Local edits ---

    pub fn create_root(&mut self) -> Result<String, Error> {
        if self.root().is_some() {
            return Err(Error::RootAlreadyExists);
        }
        let id = new_node_id();
        self.new_node_internal(&id, None);
        Ok(id)
    }

    /// Fails without creating anything if the parent is not in the tree.
    pub fn new_node(&mut self, parent_id: &str) -> Result<String, Error> {
        if !self.has_node(parent_id) {
            return Err(Error::ParentNotFound(parent_id.to_string()));
        }
        let id = new_node_id();
        self.new_node_internal(&id, Some(parent_id));
        Ok(id)
    }

    pub fn new_node_with_props<K: Into<String>>(
        &mut self,
        parent_id: &str,
        props: impl IntoIterator<Item = (K, Value)>,
    ) -> Result<String, Error> {
        let id = self.new_node(parent_id)?;
        for (key, value) in props {
            self.local_property(&id, key.into(), Some(value), false);
        }
        Ok(id)
    }

    pub fn new_named_node(&mut self, parent_id: &str, name: &str) -> Result<String, Error> {
        let id = self.new_node(parent_id)?;
        self.set_node_property(&id, "name", name);
        Ok(id)
    }

    pub fn move_node(&mut self, node_id: &str, parent_id: &str) {
        self.local_move(node_id, Some(parent_id));
    }

    pub fn delete_node(&mut self, node_id: &str) {
        self.local_move(node_id, Some(NULL_NODE_ID));
    }

    pub fn set_node_property(&mut self, node_id: &str, key: &str, value: impl Into<Value>) {
        self.local_property(node_id, key.to_string(), Some(value.into()), false);
    }

    pub fn remove_node_property(&mut self, node_id: &str, key: &str) {
        self.local_property(node_id, key.to_string(), None, false);
    }

    /// A local overlay that wins over the persistent value until committed. Never synced by state vectors.
    pub fn set_transient_node_property(
        &mut self,
        node_id: &str,
        key: &str,
        value: impl Into<Value>,
    ) {
        self.local_property(node_id, key.to_string(), Some(value.into()), true);
    }

    /// Promotes the node's visible transient properties to persistent ones.
    pub fn commit_transients(&mut self, node_id: &str) {
        let Some(t) = self.node_index.get(node_id).copied() else {
            return;
        };
        let visible = self.nodes[t].transient_props.clone();
        for (key, value) in &visible {
            self.local_property(node_id, key.clone(), Some(value.clone()), false);
        }
        let node = &mut self.nodes[t];
        node.transient_ops
            .retain(|(key, _)| find(&visible, key).is_none());
        node.transient_props.clear();
    }

    // --- Internals ---

    fn node(&self, id: &str) -> Option<&NodeState> {
        self.node_index.get(id).map(|&i| &self.nodes[i])
    }

    fn persistent<'a>(&'a self, node: &NodeState, key: &str) -> Option<&'a Value> {
        let slot = node.props.iter().find(|&&s| &*self.props[s].key == key)?;
        self.props[*slot].value.as_ref()
    }

    fn retained_op(&self, p: &RetainedProp) -> SetPropertyOp {
        SetPropertyOp {
            id: p.id.clone(),
            target_id: self.nodes[p.node].id.to_string(),
            key: p.key.to_string(),
            value: p.value.clone(),
            transient: false,
        }
    }

    fn intern_key(&mut self, key: String) -> Arc<str> {
        if let Some(interned) = self.keys.get(key.as_str()) {
            return interned.clone();
        }
        let interned: Arc<str> = key.into();
        self.keys.insert(interned.clone());
        interned
    }

    fn new_node_internal(&mut self, id: &str, parent_id: Option<&str>) {
        self.local_move(id, parent_id);
        self.local_property(
            id,
            CREATED_AT_KEY.to_string(),
            Some(Value::String(now_iso())),
            false,
        );
    }

    fn local_move(&mut self, target_id: &str, parent_id: Option<&str>) {
        self.move_clock += 1;
        let op = MoveOp {
            id: OpId {
                counter: self.move_clock,
                peer_id: self.peer_id.clone(),
            },
            target_id: target_id.to_string(),
            parent_id: parent_id.map(str::to_string),
        };
        self.local_ops.push(Op::Move(op.clone()));
        self.apply_move(op);
    }

    fn local_property(
        &mut self,
        node_id: &str,
        key: String,
        value: Option<Value>,
        transient: bool,
    ) {
        self.prop_clock += 1;
        let op = SetPropertyOp {
            id: OpId {
                counter: self.prop_clock,
                peer_id: self.peer_id.clone(),
            },
            target_id: node_id.to_string(),
            key,
            value,
            transient,
        };
        self.local_ops.push(Op::SetProperty(op.clone()));
        self.apply_property(op);
    }

    /// Applies a move and then every move it unblocks, depth first
    /// with an explicit stack so long chains of out-of-order creates can't overflow.
    fn apply_move(&mut self, op: MoveOp) {
        let mut stack = vec![op];
        while let Some(op) = stack.pop() {
            let unblocked = self.apply_one_move(op);
            stack.extend(unblocked.into_iter().rev());
        }
    }

    /// Kleppmann et al., "A highly-available move operation for replicated trees": undo every logged
    /// move newer than `op`, apply `op`, redo them. All replicas end up applying moves in op id order.
    fn apply_one_move(&mut self, op: MoveOp) -> Vec<MoveOp> {
        // The clock counts pending ops too, so a peer reloaded from its own ops never reuses an op id.
        self.move_clock = self.move_clock.max(op.id.counter);

        if let Some(parent_id) = &op.parent_id {
            if !self.node_index.contains_key(parent_id.as_str()) {
                self.seen_moves.insert(op.id.clone());
                self.pending_moves
                    .entry(parent_id.clone())
                    .or_default()
                    .push(op);
                return Vec::new();
            }
        }

        let mut at = self.move_ops.len();
        while at > 0 && op.id <= self.move_ops[at - 1].op.id {
            at -= 1;
            self.undo_move(at);
        }

        let target_id = op.target_id.clone();
        self.seen_moves.insert(op.id.clone());
        self.state_vectors.moves.add(&op.id);
        self.move_ops.insert(
            at,
            LoggedMove {
                op,
                parent_before: None,
            },
        );
        for i in at..self.move_ops.len() {
            self.try_to_move(i);
        }

        // The target may be the missing parent some moves were waiting for.
        if self.node_index.contains_key(target_id.as_str()) {
            self.pending_moves.remove(&target_id).unwrap_or_default()
        } else {
            Vec::new()
        }
    }

    fn try_to_move(&mut self, i: usize) {
        let op = &self.move_ops[i].op;
        let target = self.node_index.get(op.target_id.as_str()).copied();
        let parent = op.parent_id.as_deref().map(|p| self.node_index[p]);

        self.move_ops[i].parent_before = target.and_then(|t| self.nodes[t].parent);

        if let Some(p) = parent {
            if target.is_some_and(|t| self.creates_cycle(t, p)) {
                return;
            }
        }

        let t = match target {
            Some(t) => t,
            None => {
                let id = self.move_ops[i].op.target_id.clone();
                self.create_node(id)
            }
        };
        self.set_parent(t, parent);

        if target.is_none() {
            if let Some(pending) = self.pending_props.remove(&*self.nodes[t].id) {
                for op in pending {
                    self.apply_property(op);
                }
            }
        }
    }

    fn undo_move(&mut self, i: usize) {
        let Some(t) = self
            .node_index
            .get(self.move_ops[i].op.target_id.as_str())
            .copied()
        else {
            return;
        };
        // Undo the first attachment too, or a later edge can block an earlier move as a cycle.
        self.set_parent(t, self.move_ops[i].parent_before);
    }

    fn create_node(&mut self, id: String) -> NodeIdx {
        let idx = self.nodes.len();
        let id: Arc<str> = id.into();
        self.node_index.insert(id.clone(), idx);
        self.nodes.push(NodeState {
            id,
            parent: None,
            children: Vec::new(),
            props: Vec::new(),
            transient_props: Vec::new(),
            transient_ops: Vec::new(),
        });
        idx
    }

    fn set_parent(&mut self, t: NodeIdx, parent: Option<NodeIdx>) {
        let old = self.nodes[t].parent;
        if old == parent {
            return;
        }
        self.nodes[t].parent = parent;
        if let Some(old) = old {
            self.nodes[old].children.retain(|&c| c != t);
        }
        if let Some(parent) = parent {
            self.nodes[parent].children.push(t);
        }
    }

    fn creates_cycle(&self, target: NodeIdx, parent: NodeIdx) -> bool {
        closes_cycle(target, parent, self.nodes.len(), |i| self.nodes[i].parent)
    }

    fn apply_property(&mut self, op: SetPropertyOp) {
        // The clock counts every op it sees, applied, pending or dropped (see apply_one_move).
        self.prop_clock = self.prop_clock.max(op.id.counter);

        let Some(t) = self.node_index.get(op.target_id.as_str()).copied() else {
            // Transient ops for unknown nodes are dropped; persistent ones wait for the node.
            if !op.transient {
                self.seen_props.insert(op.id.clone());
                self.pending_props
                    .entry(op.target_id.clone())
                    .or_default()
                    .push(op);
            }
            return;
        };

        let prev_slot = self.nodes[t]
            .props
            .iter()
            .copied()
            .find(|&s| *self.props[s].key == *op.key);
        self.seen_props.insert(op.id.clone());
        if prev_slot.is_some_and(|s| op.id <= self.props[s].id) {
            return;
        }

        let transient_slot = self.nodes[t]
            .transient_ops
            .iter()
            .position(|(key, _)| *key == op.key);
        let newer_than_transient = transient_slot.map(|s| op.id > self.nodes[t].transient_ops[s].1);

        if op.transient {
            if newer_than_transient.unwrap_or(true) {
                let node = &mut self.nodes[t];
                match transient_slot {
                    Some(s) => node.transient_ops[s].1 = op.id.clone(),
                    None => node.transient_ops.push((op.key.clone(), op.id.clone())),
                }
                set_visible(&mut node.transient_props, &op.key, op.value);
            }
            return;
        }

        // A newer persistent write clears the transient overlay for that key.
        if let (Some(slot), Some(true)) = (transient_slot, newer_than_transient) {
            let node = &mut self.nodes[t];
            node.transient_ops.remove(slot);
            node.transient_props.retain(|(key, _)| *key != op.key);
        }

        self.state_vectors.props.add(&op.id);
        match prev_slot {
            Some(s) => {
                let retained = &mut self.props[s];
                let prev = std::mem::replace(&mut retained.id, op.id);
                retained.value = op.value;
                self.state_vectors.props.remove(&prev);
            }
            None => {
                let key = self.intern_key(op.key);
                self.nodes[t].props.push(self.props.len());
                self.props.push(RetainedProp {
                    id: op.id,
                    node: t,
                    key,
                    value: op.value,
                });
            }
        }
    }
}

fn find<'a>(list: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    list.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// Same list semantics as `NodeState.setProperty` in JS: update in place, append new keys, `None` removes.
fn set_visible(list: &mut Vec<(String, Value)>, key: &str, value: Option<Value>) {
    let existing = list.iter().position(|(k, _)| k == key);
    match (existing, value) {
        (Some(i), Some(value)) => list[i].1 = value,
        (Some(i), None) => {
            list.remove(i);
        }
        (None, Some(value)) => list.push((key.to_string(), value)),
        (None, None) => {}
    }
}

// A move closes a cycle exactly when the parent chain reaches the target.
// Bound the walk by the number of nodes even if the input is already corrupt.
fn closes_cycle(
    target: NodeIdx,
    mut parent: NodeIdx,
    node_count: usize,
    parent_of: impl Fn(NodeIdx) -> Option<NodeIdx>,
) -> bool {
    for _ in 0..node_count {
        if parent == target {
            return true;
        }
        let Some(next) = parent_of(parent) else {
            return false;
        };
        parent = next;
    }
    false
}

#[cfg(kani)]
mod proofs {
    use super::*;

    const N: usize = 4;

    // Independent oracle: in a forest every walk reaches a root within N steps.
    fn forest(parents: &[Option<usize>; N]) -> bool {
        for start in 0..N {
            let mut current = Some(start);
            for _ in 0..N {
                current = current.and_then(|i| parents[i]);
            }
            if current.is_some() {
                return false;
            }
        }
        true
    }

    #[kani::proof]
    #[kani::unwind(5)]
    fn rejects_exactly_the_moves_that_create_cycles() {
        let mut parents: [Option<usize>; N] = kani::any();
        kani::assume(parents.iter().all(|p| p.is_none_or(|i| i < N)));
        kani::assume(forest(&parents));
        let (target, parent): (usize, usize) = kani::any();
        kani::assume(target < N && parent < N);
        let reject = closes_cycle(target, parent, N, |i| parents[i]);
        parents[target] = Some(parent);
        assert_eq!(reject, !forest(&parents));
    }
}
