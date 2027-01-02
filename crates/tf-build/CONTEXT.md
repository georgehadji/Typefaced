# crates/tf-build/

Crate `tf-build`, layer `application`: the export pipeline (implementation plan §5.13). It
checks a font, makes its output styles, prepares their outlines and has them compiled, hinted
and packed. Compiler, hinter, WOFF2 codec and boolean engine are ports, and the fonts stay in
memory: no I/O here. Up: [crates/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `Cargo.toml` | Crate manifest: `tf-qa` (the checks), `tf-interp` (styles), `tf-ops` (outlines), `tf-ports`, `tf-geometry` and `kurbo` (the boolean engine port), `tf-commands` (findings, error codes), `tf-model`, `serde_json` and `sha2` (the report); for tests `tf-boolean`, the real adapters (`tf-compile`, `tf-io`), `skrifa`, `woofwoof` (unpacks) and `tempfile` |

| Subfolder | Context |
|---|---|
| `benches/` | [CONTEXT.md](benches/CONTEXT.md): the export budget |
| `src/` | [CONTEXT.md](src/CONTEXT.md): request, plan, pipeline, file names, report, progress, errors |
| `tests/` | [CONTEXT.md](tests/CONTEXT.md): the pipeline with recording fakes, and with the real adapters |
