# Conformance

Checks that the JS package (`js/`) and the Rust crate (`rust/`) are the same CRDT.

`npm run test:conformance` builds `reptree-peer` (a Rust binary that hosts trees and takes JSON-lines commands on stdin) and runs the vitest suite in this folder. JS trees run in-process, and Rust trees run in that one process.

## What runs

Random sessions (`session.ts`). Several peers alternate between JS and Rust. Every peer is a `TwinPeer`: a primary in one implementation and a twin in the other. Local edits run on the primary, and the ops it produces are merged into the twin. Merges go to both. Primary and twin are compared after every edit and merge, and so are the `missingOps` both compute for the same state vector. Peer ids are chosen so that `localeCompare` and ordinal order disagree. After a full sync, all replicas must agree, and every replica's `allOps()` must load the same way in both implementations.

Scenarios (`scenarios.ts`). Hand-written edge cases: concurrent moves forming a cycle, ops delivered backwards, same-counter tie-breaks, a delete racing edits, a property delete racing a set, transient overlays, edits on nodes that haven't arrived, and two concurrent roots.

Fixtures (`fixtures/`). Scenarios and a few seeded sessions recorded as each peer's input batches plus the JS snapshot. `rust/tests/fixtures.rs` replays them with `cargo test`, and the JS suite checks JS still produces them. After an intentional behavior change, run `npm run conformance:record` and review the diff.

## The snapshot

`snapshot.ts` and `rust/src/snapshot.rs` build the same JSON view of a tree, and that view is the contract. It contains the root, the clocks, every node's parent, children (as a set), persistent and transient properties, the move op log in order, the retained property ops, pending ops, and both state vectors. Children order and property order are not part of it.

The null node's `_c` is blanked before comparing. Every empty tree writes it with op id `1@<peerId>`, so a peer and its twin each keep their own timestamp under the same id.

## Knobs

`CONFORMANCE_SEEDS=2000 npm run test:conformance` runs more random sessions (the default is 16), and `CONFORMANCE_SEED=123` replays one.
