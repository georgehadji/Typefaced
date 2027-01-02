# xtask/src/

Each module holds the pure, unit-tested logic of one task; `main.rs` does the I/O
(running cargo and pnpm, reading files, downloading). Up: [xtask/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `main.rs` | Parses the task name and dispatches; reads `cargo metadata`, runs `pnpm licenses`, `cargo llvm-cov`, downloads and extracts corpus archives, prints violations |
| `deps.rs` | `check-deps`: the `Layer` enum (domain, application, adapter, driver, tool), the inward-only dependency rule, banned external crates per layer (e.g. no Tauri or async runtime in domain), and the crate-template checks (layer declared, workspace fields and lints inherited) |
| `licenses.rs` | `licenses-npm`: reads the allow-list from `deny.toml`, maps common non-SPDX strings to SPDX, and checks every production npm package's license expression |
| `coverage.rs` | `coverage`: groups workspace crates by layer and builds the line-coverage gates (domain + application ≥ 90%, adapters ≥ 80%; `vendor/` is not measured) and the `cargo llvm-cov` arguments |
| `context.rs` | `context check / update`: the `CONTEXT.md` rules (a map in every folder except exempt ones, every file named, subfolders listed and linked from the root, relative links resolve, Rust files start with `//!`) and the generated file map in the root `CONTEXT.md` |
| `corpus.rs` | `corpus fetch / verify`: parses and validates `tests/corpus/manifest.toml` (name format, `owner/name` repo, full 40-character commit SHA, safe relative paths, allowed license, 64-hex digest), checks archive listings, computes the SHA-256 digest of a fetched source |
| `differential.rs` | `differential <ours> <reference>`: draws every glyph of two fonts at 12, 24 and 96 ppem (variable fonts also at the ends of each axis) with skrifa and `zeno`, and reports each glyph whose pixels differ by more than 1% of its box, unless `tests/differential/known-differences.toml` lists it |
| `tools.rs` | `tools fetch / verify`: the pinned programs the app runs (ttfautohint for Windows) with the SHA-256 of the archive and of the program; unpacks the 7z archive once its digest matches. They go into `.tools/`, which git ignores |
| `tools_json.rs` | `tools-json`: the agent tools and playbooks of `tf_commands::tools` as JSON for `packages/ai`, and the test that the committed file is up to date |
