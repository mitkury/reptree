# RepTree

A replicated tree with properties, in two implementations that converge identically:

- `js/` is the TypeScript package published to npm as [`reptree`](https://www.npmjs.com/package/reptree). Its README is the user guide.
- `rust/` is the Rust crate `reptree`: the same CRDT, same ops, same JSON.
- `conformance/` tests the two against each other.

RepTree uses a move-tree CRDT ([Kleppmann et al.](https://martin.kleppmann.com/papers/move-op.pdf)) for structure and last-writer-wins registers for properties. Peers exchange ops in any order and end up with the same tree. Ops written by one implementation can be merged by the other, and a tree saved by either loads identically in both.

Use a unique ID per writer and never reuse an operation ID within a stream.
Convergence assumes peers eventually receive the same persistent edits and
their dependencies. It covers parent links, child membership and saved
properties. Sibling order and temporary drafts can differ.

If two peers create roots independently, the earliest root move by counter
then peer ID wins among nodes still parentless. Both subtrees remain accessible
by ID. To share a single visible tree from the start, replicate the first root
before editing on other devices.

## Develop

```bash
npm install
npm test
```

`npm test` runs the JS suite, the Rust suite (`cargo test`), and the conformance suite. Each can run alone with `npm run test:js`, `npm run test:rust` or `npm run test:conformance`.

## How compatibility is tested

The conformance suite runs random sessions with several peers, half backed by JS and half by Rust. Every peer has a twin in the other implementation that gets exactly the same inputs, and the two are compared after every edit and every merge. Peers edit concurrently (cycles, deletes, moves under parents that haven't arrived, transient edits), exchange ops through shuffled, duplicated and delayed deliveries and through state-vector sync, and must all agree at the end. Saved trees are also loaded in both implementations and compared.

Sessions are also recorded as fixtures in `conformance/fixtures/`, so `cargo test` checks Rust against the JS reference without Node. See `conformance/README.md`.

## Layout

```
js/            npm package (src, tests, benchmarks)
rust/          crate (src, tests, examples)
conformance/   JS vs Rust harness and recorded fixtures
docs/          design notes and proposals
```
