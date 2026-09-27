use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::op_id::OpId;

/// The set of op ids a replica has, per peer, as sorted, disjoint, non-adjacent `[start, end]` ranges.
/// Serializes like the JS `StateVector.getState()`: `{ "peer": [[1, 5], [7, 7]] }`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StateVector {
    ranges: BTreeMap<Arc<str>, Vec<[u64; 2]>>,
}

/// Move and property streams have separate clocks, so they have separate vectors.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateVectors {
    #[serde(rename = "move")]
    pub moves: StateVector,
    #[serde(rename = "prop")]
    pub props: StateVector,
}

impl StateVector {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, id: &OpId) {
        let ranges = match self.ranges.get_mut(&*id.peer_id) {
            Some(ranges) => ranges,
            None => self.ranges.entry(id.peer_id.clone()).or_default(),
        };
        let counter = id.counter;
        // First range that starts after the counter.
        let next = ranges.partition_point(|r| r[0] <= counter);
        if next > 0 && counter <= ranges[next - 1][1] {
            return;
        }
        let joins_prev = next > 0 && ranges[next - 1][1] + 1 == counter;
        let joins_next = next < ranges.len() && ranges[next][0] == counter + 1;
        match (joins_prev, joins_next) {
            (true, true) => {
                ranges[next - 1][1] = ranges[next][1];
                ranges.remove(next);
            }
            (true, false) => ranges[next - 1][1] = counter,
            (false, true) => ranges[next][0] = counter,
            (false, false) => ranges.insert(next, [counter, counter]),
        }
    }

    pub fn remove(&mut self, id: &OpId) {
        let Some(ranges) = self.ranges.get_mut(&*id.peer_id) else {
            return;
        };
        let counter = id.counter;
        let i = ranges.partition_point(|r| r[1] < counter);
        if i == ranges.len() || ranges[i][0] > counter {
            return;
        }
        let [start, end] = ranges[i];
        if start == end {
            ranges.remove(i);
        } else if counter == start {
            ranges[i][0] = start + 1;
        } else if counter == end {
            ranges[i][1] = end - 1;
        } else {
            ranges[i][1] = counter - 1;
            ranges.insert(i + 1, [counter + 1, end]);
        }
        if ranges.is_empty() {
            self.ranges.remove(&*id.peer_id);
        }
    }

    pub fn contains(&self, id: &OpId) -> bool {
        let Some(ranges) = self.ranges.get(&*id.peer_id) else {
            return false;
        };
        let i = ranges.partition_point(|r| r[1] < id.counter);
        i < ranges.len() && ranges[i][0] <= id.counter
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(counter: u64) -> OpId {
        OpId::new(counter, "a")
    }

    fn ranges(sv: &StateVector) -> Vec<[u64; 2]> {
        sv.ranges.get("a").cloned().unwrap_or_default()
    }

    #[test]
    fn add_merges_adjacent_ranges() {
        let mut sv = StateVector::new();
        for c in [1, 3, 5, 2, 4, 9] {
            sv.add(&id(c));
        }
        assert_eq!(ranges(&sv), vec![[1, 5], [9, 9]]);
    }

    #[test]
    fn remove_splits_and_drops_empty_peers() {
        let mut sv = StateVector::new();
        for c in 1..=5 {
            sv.add(&id(c));
        }
        sv.remove(&id(3));
        assert_eq!(ranges(&sv), vec![[1, 2], [4, 5]]);
        sv.remove(&id(3));
        assert_eq!(ranges(&sv), vec![[1, 2], [4, 5]]);
        for c in [1, 2, 4, 5] {
            sv.remove(&id(c));
        }
        assert!(sv.ranges.is_empty());
    }
}
