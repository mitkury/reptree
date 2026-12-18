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

## Verify cycle detection and state vector updates

With Rust installed through rustup, run these commands from the repository root.
Only the first two are needed for setup.

```sh
cargo install --locked kani-verifier --version 0.68.0
cargo kani setup
cargo kani -p reptree --lib
```

Kani checks the same cycle detector used by move replay. For every acyclic
four-node parent graph and every target and proposed parent, rejection must
match whether the new graph contains a cycle.

Kani also checks one addition or removal for a peer starting with zero, one or two
sorted, disjoint, non-adjacent ranges. All endpoints, the updated counter and
the counter queried afterward can take any `u64` value. The proofs check that
the ranges stay valid and that only the requested counter can change membership.
For example, adding 3 to `[1, 2]` and `[4, 7]` must preserve every counter
through 7 when the ranges join.

The harness reserves space for three output ranges so a split or insertion
does not require reallocation.

`cargo test` exercises the full merge path. One test tries all 1,296 four-move
histories with two movable nodes and a root, in all 24 orders, delivering each
move twice. It compares parent links, pending counts and state vectors with
ordered delivery. Longer histories and mixed Rust and JS peers are tested
by `npm test`. These checks leave arbitrary-length convergence unproven.
