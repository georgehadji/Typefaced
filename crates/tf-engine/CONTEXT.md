# crates/tf-engine/

Crate `tf-engine`, layer `application`: the document engine (implementation plan §5.12,
ADR-0003). Pure reducers turn a catalog command into the next `DocState`; a synchronous
`Document` owns one document's state, its undo/redo history, its open transaction and its
sandboxes. The actor runs each `Document` on a thread of its own, publishes snapshots through
`ArcSwap` and writes a command journal through the `tf-ports` `JournalStore` port; the file
commands (`doc.open`, `doc.save`, …) go through the `FontRepository` port. The crate does no
file or network I/O itself. Depends inward only, on `tf-model`, `tf-commands`,
`tf-geometry` (point flags), `tf-ops` (glyph bounds), `tf-ports` and `tf-qa` (`qa.run`). Up: [crates/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `Cargo.toml` | Crate manifest: `tf-model`, `tf-commands`, `tf-geometry`, `tf-ops`, `tf-ports`, `tf-qa`, `arc-swap` (snapshots), `serde` and `serde_json` (journal lines), `thiserror`; `proptest`, `tf-model`'s `testing` generators and `tf-io` (real files) for tests; the `commit` and `memory` benches (no harness) |

| Subfolder | Context |
|---|---|
| `benches/` | [CONTEXT.md](benches/CONTEXT.md): the commit gate and the memory budgets |
| `proptest-regressions/` | [CONTEXT.md](proptest-regressions/CONTEXT.md): failure seeds that proptest replays |
| `src/` | [CONTEXT.md](src/CONTEXT.md): document, actor, journal, recovery tests, history, context, DTO mapping, reducers, patches, sandbox merge |
| `tests/` | [CONTEXT.md](tests/CONTEXT.md): what the commands accept, saved to real files |
