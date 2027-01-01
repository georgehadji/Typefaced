# crates/tf-interp/

Crate `tf-interp`, layer `domain`: glyph data of a designspace at any location between its
masters, for static fonts (implementation plan §5.13). No I/O. The result matches the variable
font fontc builds from the same masters. Up: [crates/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `Cargo.toml` | Crate manifest: `tf-model` and `thiserror`; `proptest` and `tf-model`'s generators for tests |

| Subfolder | Context |
|---|---|
| `src/` | [CONTEXT.md](src/CONTEXT.md): locations, the variation model, glyph instances, the compatibility check |
| `tests/` | [CONTEXT.md](tests/CONTEXT.md): instances of designspaces built in the test |
