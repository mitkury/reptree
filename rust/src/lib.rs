//! RepTree: a replicated tree with properties.
//!
//! A move-tree CRDT (Kleppmann et al.) resolves structure and last-writer-wins registers resolve
//! properties. This crate implements the same CRDT as the `reptree` npm package: same ops, same
//! JSON, same convergence. `conformance/` in the repo tests the two against each other.

mod op_id;
mod ops;
mod snapshot;
mod state_vector;
mod tree;
mod util;

pub use op_id::{OpId, MAX_COUNTER};
pub use ops::{MoveOp, Op, SetPropertyOp};
pub use snapshot::snapshot;
pub use state_vector::{StateVector, StateVectors};
pub use tree::{Error, RepTree, CREATED_AT_KEY, NULL_NODE_ID};

pub use serde_json::Value;
