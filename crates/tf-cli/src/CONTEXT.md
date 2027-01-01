# crates/tf-cli/src/

Up: [tf-cli/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `main.rs` | `typefaced info <path> [--json]` (`doc.open`, then `query.fontSummary`: family, units per em, glyph count, sources, axes) and `typefaced convert <input> <output> [--force]` (`doc.open`, `doc.saveAs` with the format from the output's extension, `doc.close`); arguments parsed by hand (one that is not Unicode is a usage error); `Report`, a result with the warnings of the load and the save, which go to the error stream (`--json` has them in its answer); `main` alone prints and maps results to exit 0 (also when the reader closes the pipe), 1 (engine error with its code, or output that cannot be written) or 2 (usage); packages extracted under a temp folder deleted on exit; `lock_folder`, the per-user folder of the save locks |
