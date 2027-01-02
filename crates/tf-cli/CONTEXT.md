# crates/tf-cli/

Crate `tf-cli`, layer `driver`: the headless command line `typefaced` (implementation plan
§5.18; M1 Step 13). A composition root: it gives the engine `tf-io`'s `Repository` and
reaches documents only through engine calls and catalog commands, never through `tf-io`'s
load and save functions. Up: [crates/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `Cargo.toml` | Crate manifest: binary `typefaced`; `tf-engine`, `tf-commands`, `tf-io` (only to build the repository and the output folder), the tools of a build (`tf-build`, `tf-compile`, `tf-boolean`, `tf-ports`), the shaping service (`tf-shape`), `tf-platform` (the data folder), `serde_json` (`info --json`); `norad` for the convert test |

| Subfolder | Context |
|---|---|
| `src/` | [CONTEXT.md](src/CONTEXT.md): the binary |
| `tests/` | [CONTEXT.md](tests/CONTEXT.md): tests that run the binary |
