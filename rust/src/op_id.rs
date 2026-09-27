use std::cmp::Ordering;
use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// Counters travel as JS numbers, so they must stay within `Number.MAX_SAFE_INTEGER`.
pub const MAX_COUNTER: u64 = 9_007_199_254_740_991;

/// Identifies an operation: a Lamport counter plus the peer that created it.
/// Ordered by counter, then by peer id compared as UTF-16 code units (what JS `<` does).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpId {
    pub counter: u64,
    pub peer_id: Arc<str>,
}

impl OpId {
    pub fn new(counter: u64, peer_id: impl Into<Arc<str>>) -> Self {
        OpId {
            counter,
            peer_id: peer_id.into(),
        }
    }
}

/// Orders strings by UTF-16 code unit, like JS `<` and the default `Array.prototype.sort()`.
pub(crate) fn compare_utf16(a: &str, b: &str) -> Ordering {
    if a.is_ascii() && b.is_ascii() {
        a.as_bytes().cmp(b.as_bytes())
    } else {
        a.encode_utf16().cmp(b.encode_utf16())
    }
}

impl Ord for OpId {
    fn cmp(&self, other: &Self) -> Ordering {
        self.counter
            .cmp(&other.counter)
            .then_with(|| compare_utf16(&self.peer_id, &other.peer_id))
    }
}

impl PartialOrd for OpId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for OpId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}@{}", self.counter, self.peer_id)
    }
}
