# RepTree

RepTree is a replicated tree for TypeScript and Rust. Use it for a folder hierarchy, a document with nested blocks, or a scene graph. Peers can edit offline, move nodes and sync later without a central server deciding how to merge their changes.

Both implementations use the same JSON operations. Your app chooses how to store and send them.

## Get started

For TypeScript or JavaScript, install the [npm package](https://www.npmjs.com/package/reptree). The [TypeScript guide](js/README.md) covers nodes, change events and typed bindings.

```sh
npm install reptree
```

For Rust, add the [crate](rust/README.md) from this repository. The example below uses `serde_json` to read and write operations.

```sh
cargo add reptree --git https://github.com/mitkury/reptree.git
cargo add serde_json
```

## Sync a tree between TypeScript and Rust

Alice creates a project in Node.js and saves its operations. The files in this example stand in for network messages.

```ts
import { readFileSync, writeFileSync } from "node:fs";
import { RepTree } from "reptree";

const alice = new RepTree("alice");
const project = alice.createRoot();
const task = project.newNamedChild("Write README", { done: false });

writeFileSync("project.json", JSON.stringify(alice.getAllOps()));
```

Bob loads the same tree in Rust, marks the task complete and sends back just his edit.

```rust
use reptree::{Op, RepTree};
use std::fs;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ops: Vec<Op> = serde_json::from_slice(&fs::read("project.json")?)?;
    let mut bob = RepTree::from_ops("bob", ops)?;
    let root = bob.root().unwrap();
    let task = bob.children_ids(root)[0].to_owned();
    bob.set_node_property(&task, "done", true);

    fs::write("reply.json", serde_json::to_vec(&bob.pop_local_ops())?)?;
    Ok(())
}
```

Back in Alice's session, the existing task reflects Bob's change.

```ts
alice.merge(JSON.parse(readFileSync("reply.json", "utf8")));
console.log(task.getProperty("done")); // true
```

For ongoing sync, exchange state vectors and use `getMissingOps` in TypeScript or `missing_ops` in Rust to send only the operations the other peer lacks.

## How conflicts resolve

Give each writer a unique peer ID and never reuse an operation ID within a stream. Once peers receive the same persistent edits and their dependencies, they agree on the root, parent links, child membership and saved properties. Sibling order and temporary drafts can differ.

- **Moves** follow the [replicated tree algorithm](https://martin.kleppmann.com/papers/move-op.pdf). Peers replay moves in operation ID order and skip moves that would create a cycle.
- **Properties** resolve independently per node and key. The highest operation ID wins, ordered by counter and then peer ID.
- **Roots** are easiest to manage by creating one root and sharing it. If peers create roots independently, the earliest root operation whose node is still parentless wins. The other subtrees remain accessible by ID.

## Development

With Node.js, npm and Rust installed, run these commands from the repository root.

```sh
npm ci
npm test
```

This runs the TypeScript and Rust tests plus the [cross-language suite](conformance/README.md). It checks mixed peers through concurrent edits, delayed and duplicate deliveries, and reloads. The Rust tests also check every delivery order of four moves involving two movable nodes and a root.

[Optional Kani proofs](rust/README.md#verify-cycle-detection-and-state-vector-updates) check cycle detection on four-node forests and state vector updates starting with up to two ranges. They leave convergence over arbitrary edit histories unproven.
