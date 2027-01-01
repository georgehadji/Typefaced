# crates/tf-ops/

Crate `tf-ops`, layer `domain`: pure operations that prepare a font for export (decompose
components, remove overlaps, round, set contour direction). Each takes a `Font` and returns a
new one with the list of glyphs it changed; glyphs run in parallel on `rayon`. Overlap removal
goes through the `BooleanEngine` port of `tf-geometry`. The order of the operations and the
direction rule are in the crate docs (`src/lib.rs`). Up: [crates/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `Cargo.toml` | Crate manifest: `tf-model`, `tf-geometry`, `kurbo`, `rayon`, `thiserror`; for tests `tf-boolean` (the real engine), `norad` (its case set) and `proptest` |

| Subfolder | Context |
|---|---|
| `src/` | [CONTEXT.md](src/CONTEXT.md): the operations |
| `tests/` | [CONTEXT.md](tests/CONTEXT.md): the operations with the real boolean engine |
