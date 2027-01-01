# crates/tf-cli/src/

Up: [tf-cli/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `main.rs` | `typefaced info <path> [--json]` (`doc.open`, then `query.fontSummary`: family, units per em, glyph count, sources, axes, warnings) and `typefaced convert <input> <output> [--force]` (`doc.open`, `doc.saveAs` with the format from the output's extension, `doc.close`); arguments parsed by hand; exit 0, 1 (engine error with its code) or 2 (usage); packages extracted under a temp folder deleted on exit; `lock_folder`, the per-user folder of the save locks |
