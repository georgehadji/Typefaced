# crates/tf-cli/src/

Up: [tf-cli/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `main.rs` | `typefaced info <path> [--json]` (`doc.open`, then `query.fontSummary`: family, units per em, glyph count, sources, axes) and `typefaced convert <input> <output> [--force]` (`doc.open`, `doc.saveAs` with the format from the output's extension, `doc.close`) and `typefaced build <input> <out-dir>` with its options (`doc.open`, `export.build`; prints the files it wrote); arguments parsed by hand (one that is not Unicode is a usage error); `Report`, a result with the warnings of the load and the save, which go to the error stream (`--json` has them in its answer); `main` alone prints and maps results to exit 0 (also when the reader closes the pipe), 1 (engine error with its code, or output that cannot be written) or 2 (usage); packages extracted under a temp folder deleted on exit; `lock_folder`, the per-user folder of the save locks |
| `export.rs` | `Exporter`, the engine's `BuildService` for `typefaced build`: `tf-build` with fontc, the checked boolean engine, ttfautohint, WOFF2 and a folder |
| `proposal.rs` | `typefaced proposal list`, `show`, `accept` and `discard` over `tf_engine::proposal`: the data folder (`AppDirs`, or `TYPEFACED_DATA_DIR`), the texts, the question, which needs a terminal; `plain` and `plain_json`, which show hidden and control characters as escapes |
