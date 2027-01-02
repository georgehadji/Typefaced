# crates/

Rust library crates of the engine. Every crate here is a member of the root workspace
(`crates/*`) and must declare `[package.metadata.typefaced] layer`. Domain crates are
pure: no I/O, no async runtime, no Tauri. Dependencies point inward only
(implementation plan §4.2; checked by `cargo xtask check-deps`). Up: [root CONTEXT.md](../CONTEXT.md).

| Subfolder | Layer | Context |
|---|---|---|
| `tf-ai-host/` | adapter | [CONTEXT.md](tf-ai-host/CONTEXT.md): AI egress host, the API key in the OS keychain and a streaming proxy that adds it |
| `tf-boolean/` | adapter | [CONTEXT.md](tf-boolean/CONTEXT.md): boolean engine on linesweeper behind the `tf-geometry` port, with the regression corpus |
| `tf-build/` | application | [CONTEXT.md](tf-build/CONTEXT.md): the export pipeline: validated plan, output styles, preparation, compile, hinting, WOFF2, files and build report, all behind ports |
| `tf-cff/` | domain | [CONTEXT.md](tf-cff/CONTEXT.md): minimal CFF writer, cubic outlines to a `CFF ` table |
| `tf-cli/` | driver | [CONTEXT.md](tf-cli/CONTEXT.md): the headless command line `typefaced` (`info`, `convert`, `build`, `proposal`) over the engine |
| `tf-commands/` | application | [CONTEXT.md](tf-commands/CONTEXT.md): typed command catalog shared by UI, AI, MCP and CLI |
| `tf-compile/` | adapter | [CONTEXT.md](tf-compile/CONTEXT.md): compiles UFO and designspace sources to TTF through fontc, in-process, and TTF to OTF; the `FontCompiler` adapter |
| `tf-io/` | adapter | [CONTEXT.md](tf-io/CONTEXT.md): UFO, designspace and `.typefaced` load and save between norad and `tf-model`, with checks on untrusted input, the G10 shadow font and incremental saves; the `FontRepository` adapter; the command journal file; the folder of an export |
| `tf-model/` | domain | [CONTEXT.md](tf-model/CONTEXT.md): domain model of a font project on persistent collections (glyph table, sources, designspace) |
| `tf-engine/` | application | [CONTEXT.md](tf-engine/CONTEXT.md): document engine, pure reducers, undo/redo history, transactions, sandboxes, the document actor and its command journal |
| `tf-ops/` | domain | [CONTEXT.md](tf-ops/CONTEXT.md): pure operations that prepare a font for export (decompose, remove overlaps, round, contour direction) |
| `tf-platform/` | adapter | [CONTEXT.md](tf-platform/CONTEXT.md): OS services: the per-user data folder, the AI settings with their kill switch, the audit log, the native dialogs for the API key |
| `tf-ports/` | application | [CONTEXT.md](tf-ports/CONTEXT.md): the ports adapters implement (`JournalStore`, `FontRepository`, `FontCompiler`, `Hinter`, `Woff2Codec`, `OutputSink`, `AuditLog`) |
| `tf-qa/` | application | [CONTEXT.md](tf-qa/CONTEXT.md): checks of a font before an export (`qa.run`), and the component and number rules `tf-compile` shares |
| `tf-shape/` | adapter | [CONTEXT.md](tf-shape/CONTEXT.md): sets text with a compiled font through harfrust; the engine's service for `shape.test` |
| `tf-interp/` | domain | [CONTEXT.md](tf-interp/CONTEXT.md): instances of a designspace as static fonts through the OpenType variation model, and the compatibility check of masters |
| `tf-geometry/` | domain | [CONTEXT.md](tf-geometry/CONTEXT.md): geometry kernel on packed outlines (hit testing, point edits) |
| `tf-wasm/` | driver | [CONTEXT.md](tf-wasm/CONTEXT.md): WebAssembly facade over `tf-geometry` for the UI |

To add a crate: create `crates/<name>/Cargo.toml` with `edition`, `rust-version`,
`license` and `publish` set to `.workspace = true`, `[lints] workspace = true` and
`[package.metadata.typefaced] layer = "<layer>"`. Give it a `CONTEXT.md` (and one in
`src/`), start each Rust file with a `//!` comment, add a row above and to the root
folder map, then run `cargo xtask check-deps`, `cargo xtask context update` and
`cargo xtask context check`.
