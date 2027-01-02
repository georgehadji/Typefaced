# crates/tf-shape/

Crate `tf-shape`, layer `adapter`: text shaping (implementation plan §5.14). It sets a text with
a compiled font through harfrust, and answers `shape.test` for the engine, so that an agent can
prove that its feature code works. Up: [crates/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `Cargo.toml` | Crate manifest: `harfrust` (the shaper), `tf-engine` (the `ShapeService` trait), `tf-interp` (one source as a font), `tf-ports` (the `FontCompiler` port), `tf-commands`, `tf-model`, `thiserror`; for tests the real compiler and repository (`tf-compile`, `tf-io`) and `tempfile` |

| Subfolder | Context |
|---|---|
| `src/` | [CONTEXT.md](src/CONTEXT.md): the shape function and the service |
| `tests/` | [CONTEXT.md](tests/CONTEXT.md): the service with the real compiler |
