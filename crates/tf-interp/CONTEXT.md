# crates/tf-interp/

Crate `tf-interp`, layer `domain`: one `<instance>` of a designspace, or any other location
between its masters, as a static font (implementation plan §5.13). No I/O. Outlines follow the
variation model of fontTools and fontc. Up: [crates/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `Cargo.toml` | Crate manifest: `tf-model` and `thiserror`; `proptest`, `tf-model`'s generators and `tf-io` for tests |

| Subfolder | Context |
|---|---|
| `src/` | [CONTEXT.md](src/CONTEXT.md): locations, the variation model, glyph and font instances, the compatibility check |
| `tests/` | [CONTEXT.md](tests/CONTEXT.md): instances of designspaces built in the test and of the corpus families |
