# crates/tf-engine/

Crate `tf-engine`, layer `application`: the document engine (implementation plan §5.12,
ADR-0003). Pure reducers turn a catalog command into the next `DocState`; a synchronous
`Document` owns one document's state, its undo/redo history, its open transaction and its
sandboxes.
No threads and no I/O: the actor (M1 Step 8) wraps a `Document`. Depends inward only, on
`tf-model`, `tf-commands` and `tf-geometry` (point flags). Up: [crates/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `Cargo.toml` | Crate manifest: `tf-model`, `tf-commands` and `tf-geometry`; `proptest`, `serde_json` and `tf-model`'s `testing` generators for tests; the `commit` and `memory` benches (no harness) |

| Subfolder | Context |
|---|---|
| `benches/` | [CONTEXT.md](benches/CONTEXT.md): the commit gate and the memory budgets |
| `proptest-regressions/` | [CONTEXT.md](proptest-regressions/CONTEXT.md): failure seeds that proptest replays |
| `src/` | [CONTEXT.md](src/CONTEXT.md): document, history, context, DTO mapping, reducers, patches, sandbox merge |
