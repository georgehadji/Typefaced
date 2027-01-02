# Typefaced — agent instructions

Proprietary desktop font editor: Tauri 2 shell, Rust engine, React UI. All rights reserved.

These instructions bind every coding agent. `CLAUDE.md` imports this file, so edit only
this one.

## Read first
- **Before any task, read `CONTEXT.md` in the root.** It says what the project does, maps
  every file and links to the `CONTEXT.md` of every folder.
- Before you read or change files in a folder, read that folder's `CONTEXT.md`. It says
  what each file there does.
- Find files through these maps. Search the whole tree only when the maps do not answer
  the question.
- Architecture: docs/implementation-plan.md · Decisions: docs/adr/ · Active plan: plans/ (status table at the top)

## Keep the maps true
- When you add, remove, rename or change the role of a file, update that folder's
  `CONTEXT.md` in the same commit. A new folder gets its own `CONTEXT.md`, a row in its
  parent's `CONTEXT.md` and a row in the root folder map. Then run
  `cargo xtask context update` (regenerates the root file map) and `cargo xtask context check`.
- No `CONTEXT.md` in folders that tools read in full: `apps/desktop/src-tauri/capabilities/`
  and UFO packages (`*.ufo/`). The nearest parent folder describes their files.
- Every Rust file starts with a `//!` comment that says what it does.
- Keep facts that change often out of `CONTEXT.md` (step status, ADR status, versions).
- If a `CONTEXT.md` disagrees with the code, the code wins: fix the `CONTEXT.md`.

## Hard rules
- Clean room: never read, copy or paraphrase source code of GPL/AGPL/LGPL projects
  (Fontra, FontForge, Glyphr Studio, BirdFont, HT Letterspacer, potrace). Use specs,
  papers and permissively licensed code only.
- Dependencies: licenses must be on the allow-list in docs/implementation-plan.md
  Appendix B. Copyleft or unknown → stop and ask.
- Layers: every Rust crate declares `[package.metadata.typefaced] layer`. Domain crates
  are pure (no I/O, no async runtime, no Tauri). Dependencies point inward only
  (implementation plan §4.2).
- Every document change is a typed command (tf-commands). No back doors for UI, AI, MCP or CLI.
- Third-party APIs (fontc, fontations, Tauri, tauri-specta, @anthropic-ai/sdk, keyring…)
  change often: read the docs for the pinned version; never guess signatures or flags.
  For Claude API code use the claude-api skill.
- Secrets: never read, type, print or log API keys. Keys live only in the OS keychain.
- Product code is written test first; coverage gates are in `cargo xtask coverage`.
- Git: conventional commits; no attribution trailers; commit or push only when the user
  asks; never push to a public remote without the user's go-ahead.

## Commands
Toolchains are pinned: Rust in `rust-toolchain.toml`, Node in `.nvmrc`, pnpm in `package.json`.
The gates also need `cargo install --locked cargo-deny cargo-llvm-cov`; the WASM kernel needs `wasm-pack`.
Build the WASM kernel, then the frontend, before any cargo command: the frontend imports
`packages/geometry-wasm/pkg`, and the desktop crate embeds `apps/desktop/dist`.

| Task | Command |
|---|---|
| Install | `pnpm install --frozen-lockfile` |
| Dev (app with hot reload) | `pnpm --filter @typefaced/desktop tauri dev` |
| Build the WASM kernel | `wasm-pack build crates/tf-wasm --target web --out-dir ../../packages/geometry-wasm/pkg -- --locked` |
| Build the frontend | `pnpm --filter @typefaced/desktop build` |
| Build the app (debug, no installer) | `pnpm --filter @typefaced/desktop tauri build --debug --no-bundle` |
| Test | `cargo test --workspace` · `pnpm test` (with coverage gate: `pnpm test:ci`) |
| Lint | `cargo fmt --all --check` · `cargo clippy --workspace --all-targets -- -D warnings` · `pnpm lint` (fix: `pnpm exec biome check --write .`) |
| Typecheck | `pnpm typecheck` |
| Regenerate the TypeScript bindings | `cargo test -p typefaced-desktop export_bindings`, then commit `packages/bindings/src/index.ts` |
| Layering and crate template | `cargo xtask check-deps` |
| Licenses (Rust · npm) | `cargo deny check` · `cargo xtask licenses-npm` (one allow-list: `deny.toml`) |
| Coverage gates (domain + application ≥ 90%, adapters ≥ 80%) | `cargo xtask coverage` |
| `CONTEXT.md` maps | `cargo xtask context check` · regenerate the root file map: `cargo xtask context update` |
| Test corpus (downloaded, not committed) | `cargo xtask corpus fetch` · `cargo xtask corpus verify` |
| Corpus-backed compiler tests (after `corpus fetch`) | `cargo test -p tf-compile -- --ignored` |
| CLI: summary or conversion of a `.ufo`, `.designspace` or `.typefaced` (the output extension picks the format) | `cargo run -p tf-cli -- info <path> [--json]` · `cargo run -p tf-cli -- convert <input> <output> [--force]` |
| CLI: build fonts and `build-report.json` (`--hint` needs ttfautohint: `cargo xtask tools fetch` or `--ttfautohint <path>`) | `cargo run --release -p tf-cli -- build <input> <out-dir> [--profile desktop\|web\|variable] [--hint] [--shared-features <dir>] [--force]` |
| Corpus-backed `tf-io` tests: G1 round trip of every corpus UFO and designspace, full-load timing (after `corpus fetch`) | `cargo test -p tf-io --release -- --ignored --nocapture` |
| Corpus-backed boolean regression (after `corpus fetch`) | `cargo test -p tf-boolean -- --ignored --nocapture` |
| Corpus-backed instancer tests (after `corpus fetch`) | `cargo test -p tf-interp --release -- --ignored` |
| Corpus-backed export checks (after `corpus fetch`) | `cargo test -p tf-qa --release -- --ignored` |
| Build the corpus fonts into `target/tmp/corpus-fonts` and check their outlines (after `corpus fetch`) | `cargo test -p tf-build --profile bench --test corpus -- --ignored` |
| Check the built corpus fonts (OTS, `ttx`; fontspector in CI) | `python tests/ci/check_fonts.py target/tmp/corpus-fonts` |
| Compare them with fontmake's (setup in `tests/differential/CONTEXT.md`) | `python tests/differential/build_reference.py target/fontmake` · `python tests/differential/compare_tables.py target/tmp/corpus-fonts target/fontmake` · `cargo xtask differential target/tmp/corpus-fonts target/fontmake` |
| Export budget (TTF < 2 s, OTF < 3 s per 1,000 glyphs) | `cargo bench -p tf-build --bench export` |
| Compiler timing (no budget) | `cargo bench -p tf-compile --bench export` |
| ttfautohint for Windows: download and check; test with the real program | `cargo xtask tools fetch` · `cargo xtask tools verify` · `cargo test -p tf-compile --test hint -- --ignored` |
| Model benchmarks (glyph table, kerning; 50 µs gates) | `cargo bench -p tf-model` |
| Engine gates (commit p95 < 8 ms; memory) | `cargo bench -p tf-engine --bench commit` · `cargo bench -p tf-engine --bench memory` |
| Boolean timings (no budget) | `cargo bench -p tf-boolean` |
| Journal append + sync timing | `cargo bench -p tf-io --bench journal` |
| Compile a source to TTF or OTF (the output extension picks the format; OTF from `.ufo` only) | `cargo run --release -p tf-compile --example compile -- <input> <out.ttf or out.otf>` |
| Check a built font (needs fontTools and `pip install --user opentype-sanitizer`) | `python -m ots <font>` · `ttx -l <font>` · `ttx -t "CFF " -o <out.ttx> <font.otf>` |
| AI client tests | `pnpm --filter @typefaced/ai test` |
| Geometry kernel timing | `cargo bench -p tf-geometry --bench hit_test` |
| Dev-only `bench` feature (never pass it to `tauri build`) | `cargo clippy -p typefaced-desktop --all-targets --features bench -- -D warnings` · `cargo test -p typefaced-desktop --features bench bench::` |
| Dev-only pages | `#/bench`: `pnpm --filter @typefaced/desktop tauri dev --features bench` · `#/ai-spike`: `pnpm --filter @typefaced/desktop tauri dev` |
| Spike workspaces (outside the root workspace; `spike-boolean` needs `cargo xtask corpus fetch` first) | `cargo test --manifest-path spikes/<name>/Cargo.toml` · `cargo bench --manifest-path spikes/<name>/Cargo.toml` |

## CI
GitHub Actions (`.github/workflows/ci.yml`) runs on every PR and on pushes to `main`:
- `windows` (windows-latest): the invariants in order: install, WASM build, frontend build, fmt, clippy,
  clippy and `bench::` tests with the `bench` feature,
  tests, the model benchmarks and the engine commit and memory gates, bindings diff, `pnpm lint && pnpm typecheck && pnpm test:ci` (TS coverage >= 80%),
  `cargo xtask check-deps`, no API keys, clean tree. On `main` also the debug app build.
- `corpus` (ubuntu-latest): `cargo xtask corpus fetch` (cached), then
  `cargo test -p tf-io --release -- --ignored --nocapture` (the G1 round trip on the corpus),
  then the hinting test of `tf-compile` with Ubuntu's ttfautohint.
- `build-corpus` (ubuntu-latest): builds the corpus fonts, then the export budget, OTS, `ttx`
  and fontspector on every font, and the comparison with fontmake.
- `gates` (ubuntu-latest): `cargo deny check`, `cargo xtask licenses-npm`,
  `cargo xtask context check`, clippy without the desktop crate and the `tf-cli` tests on Linux,
  `cargo xtask coverage`. It never builds the desktop crate.
