# reptree (Rust)

A replicated tree with properties. It is the same CRDT as the [`reptree`](https://www.npmjs.com/package/reptree) npm package, and the two are tested against each other: ops from either merge into the other, and both converge to the same state.

```rust
use reptree::{Op, RepTree};
use serde_json::json;

let mut alice = RepTree::new("alice");
let root = alice.create_root()?;
let docs = alice.new_named_node(&root, "Docs")?;
alice.set_node_property(&docs, "icon", "folder");

// Ops use the same JSON as the JS package, so they can come from either side.
let json = serde_json::to_string(&alice.all_ops())?;
let ops: Vec<Op> = serde_json::from_str(&json)?;

let mut bob = RepTree::new("bob");
bob.merge(ops);
assert_eq!(bob.property(&docs, "icon"), Some(&json!("folder")));

// Delta sync with state vectors.
let missing = alice.missing_ops(bob.state_vectors());
bob.merge(missing);
```

What is covered: creating, moving and deleting nodes, LWW properties (JSON values), transient properties, local op queues, state vectors and `missing_ops`, and replicating from ops. What is left out on purpose: observers and change events, typed bindings, and path lookup. Add them when a Rust consumer needs them.

For wasm in a browser or Node, build with `--features js`: creation times then come from `Date` and node ids from `crypto.getRandomValues`.

`cargo run --release --example replay -- ops.json` replays an op log and times it.
