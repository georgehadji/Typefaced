# crates/tf-build/src/

Up: [tf-build/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `lib.rs` | Public names; doc tests that only a validated plan runs |
| `plan.rs` | `ExportRequest` (profile, hinting, where includes may come from, overwriting, revision) and `ExportPlan<Draft>` / `ExportPlan<Validated>` (`validate` runs `tf-qa`). `styles`: the instances of a designspace, else its masters without layer masters, or the document itself |
| `build.rs` | `Build::run`: makes and prepares every style, then compiles, hints and packs each, then writes every file through the `OutputSink` and the report last. Problems found in the preparation become blocking findings that name the glyph; so do two styles with one file name |
| `names.rs` | `file_stem`: the PostScript name as fontc makes it, or `<Family>[<axis tags>]`, without characters a file name cannot have |
| `report.rs` | Fills the `BuildReport` of `tf-commands` (`build-report.json`: the SHA-256 of each file, the hinting) and the `Timer` with its injected clock |
| `progress.rs` | `CancelFlag` and the boolean engine wrapper that ends overlap removal at the next glyph after a cancel |
| `error.rs` | `BuildError` and its stable codes (`CommandError`) |
