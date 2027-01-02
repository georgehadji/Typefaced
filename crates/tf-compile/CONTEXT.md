# crates/tf-compile/

Crate `tf-compile`, layer `adapter`: compiles UFO and designspace sources to TrueType
with fontc, linked in-process (ADR-0006), and turns a static TTF into a CFF-based OTF
with a `CFF ` table from `tf-cff` (ADR-0007). It checks a source before fontc sees it, and
implements the `FontCompiler` port of `tf-ports` for fonts from the model, packs fonts as
WOFF2, and hints static TTFs with ttfautohint (ADR-0018). Up: [crates/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `Cargo.toml` | Crate manifest: depends on `fontc` (exact version pin, default features off, `rayon` on), `write-fonts`, `kurbo` and `norad` (exact pins, the versions in fontc's tree; norad with its `kurbo` and `ufoz` features), `fea-rs` (exact pin; the parser fontc uses, for the include check), `plist` (the numbers of norad's font info by key), `tf-qa` (the component and number rules), `tf-cff`, `thiserror`, `woofwoof` (exact pin; WOFF2), and for the ports `tf-ports`, `tf-model`, `tf-io` (writes the temporary project), `tf-commands` (error codes) and `tempfile`; `skrifa` for tests and the bench; the binary `fake-hinter` for the hinting tests |

| Subfolder | Context |
|---|---|
| `src/` | [CONTEXT.md](src/CONTEXT.md): the compile functions, the port adapter, the checks before a compile, the OTF transplant, the source outline reader, WOFF2, hinting and the error type |
| `benches/` | [CONTEXT.md](benches/CONTEXT.md): compile timing of one static style. Baseline of 2027-01-02 (fontc 3.0.0, quiet 24-core Core Ultra 9 275HX, p50 per 1,000 glyphs): TTF 110 ms, OTF 137 ms. Through the port on the same day: TTF 90 ms, OTF 101 ms, where the path functions took 95 ms and 120 ms |
| `examples/` | [CONTEXT.md](examples/CONTEXT.md): timing programs for Spikes 1 and 2 |
| `tests/` | [CONTEXT.md](tests/CONTEXT.md): fixture, port, preflight, corpus, designspace 5, OTF, WOFF2 and hinting tests |
