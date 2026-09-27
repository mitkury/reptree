#![allow(dead_code)]

use reptree::{snapshot, RepTree, Value};

/// Deterministic xorshift PRNG so failures reproduce from a seed.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }

    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            items.swap(i, self.below(i + 1));
        }
    }
}

/// The part of a snapshot every fully synced replica must agree on. Like `normalize` in
/// conformance/snapshot.ts, it blanks the null node's `_c`: two trees with the same peer id each
/// write their own timestamp under the same op id.
pub fn shared_state(tree: &RepTree) -> Value {
    let mut s = snapshot(tree);
    if let Some(created) = s.pointer_mut("/nodes/0/props/_c") {
        *created = Value::String("<null node>".into());
    }
    let obj = s.as_object_mut().unwrap();
    obj.remove("peerId");
    obj.remove("clocks");
    for node in obj["nodes"].as_object_mut().unwrap().values_mut() {
        node.as_object_mut().unwrap().remove("transient");
    }
    s
}
