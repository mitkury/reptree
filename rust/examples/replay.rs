//! Replays an op log (a JSON array of ops, as `JSON.stringify(tree.getAllOps())` writes it) and
//! reports how long it took. `cargo run --release --example replay -- ops.json`
use std::time::Instant;

use reptree::{Op, RepTree};

fn main() {
    let path = std::env::args().nth(1).expect("usage: replay <ops.json>");
    let text = std::fs::read_to_string(&path).expect("readable ops file");

    let started = Instant::now();
    let ops: Vec<Op> = serde_json::from_str(&text).expect("valid ops JSON");
    let parsed = started.elapsed();

    let count = ops.len();
    let started = Instant::now();
    let tree = RepTree::from_ops("replay", ops).expect("ops contain a root");
    let merged = started.elapsed();

    println!(
        "{count} ops, {} nodes: parse {:.0} ms, merge {:.0} ms",
        tree.node_ids().count(),
        parsed.as_secs_f64() * 1000.0,
        merged.as_secs_f64() * 1000.0
    );
}
