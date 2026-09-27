# How to code here

Plain, simple TypeScript in `js/` and plain, simple Rust in `rust/`. Keep both small and avoid heavy
runtime dependencies unless they clearly pay for themselves.

Use scripts only for repository tooling, experiments, and one-off data processing.
Library behavior lives in `js/src` and `rust/src`, covered by Vitest and `cargo test`. CRDT behavior must stay identical in both, and `conformance/` checks that.

Keep public API names aligned with the existing RepTree vocabulary: tree, node,
operation, state vector, move op, and property op.

Keep serialization contracts explicit and documented. Do not duplicate wire formats
across files without a clear source of truth.
