# Typefaced — project context

Start here. This file explains what the project is, maps every tracked file, and links
to the `CONTEXT.md` of every folder. Each folder's `CONTEXT.md` says what each of its
files does.

## What Typefaced is

A proprietary desktop font editor for Windows first. It has a guided **Studio** for
beginners and a **Workbench** for professionals, with AI built in. It reads and writes
UFO 3 + designspace 5 and exports TrueType (static and variable), CFF-based OpenType
and WOFF2.

- **Shell:** Tauri 2 + WebView2 (`apps/desktop/src-tauri`).
- **Engine:** Rust. The engine owns the document state; the UI is a replica (ADR-0002).
- **UI:** React + TypeScript (`apps/desktop/src`), built with Vite.
- **API:** every document change is a typed command (`crates/tf-commands`). Rust types
  are exported to TypeScript by tauri-specta into `packages/bindings` (generated, never
  edited by hand).
- **Layers:** each Rust crate declares a layer (`domain`, `application`, `adapter`,
  `driver`, `tool`) in `[package.metadata.typefaced]`. Dependencies point inward only;
  `cargo xtask check-deps` enforces this.

**Stage:** milestone M0 (foundations and technical spikes). The app shows its name and
version over typed IPC, its shell exposes the AI egress commands, and `packages/ai` runs the Anthropic SDK over them, against OpenRouter (no page uses it yet). The status of each step is in the table at the top of
`plans/typefaced-m0-foundations-and-spikes.md`.

## Where to look for…

| Need | Go to |
|---|---|
| Hard rules, commands, CI | `AGENTS.md` (`CLAUDE.md` imports it) |
| Why a decision was made | `docs/adr/` |
| Full architecture and roadmap | `docs/implementation-plan.md` |
| Current work and what is left | `plans/` (status table) |
| IPC command types | `crates/tf-commands/src/lib.rs` (`AppInfo`) → `packages/bindings/src/index.ts`; the command catalog (not exported in M1): `crates/tf-commands/src/command.rs`, `query.rs`, `registry.rs` |
| Compiling a UFO or designspace to TTF, or a UFO to OTF | `crates/tf-compile/src/lib.rs` (checks first: `preflight/`) |
| Compiling a font from the model | the port in `crates/tf-ports/src/compiler.rs`; the adapter in `crates/tf-compile/src/compiler.rs`; the temporary project in `crates/tf-io/src/scratch.rs` |
| Writing a `CFF ` table from cubic outlines | `crates/tf-cff/src/lib.rs` |
| Tauri command registration | `apps/desktop/src-tauri/src/lib.rs` |
| AI egress: API key storage, request policy, streaming proxy | `crates/tf-ai-host/src/` → `apps/desktop/src-tauri/src/ai.rs` |
| Whether AI may run (kill switch, projects, budgets); the audit log | `crates/tf-platform/src/ai_settings.rs`, `audit.rs`; the port in `crates/tf-ports/src/audit.rs` |
| AI client in the webview (SDK, custom fetch, tools) | `packages/ai/src/` |
| Running a command on a document; undo, redo, transactions | `crates/tf-engine/src/document.rs` → `reduce/mod.rs` (dispatch) → `reduce/<family>.rs` |
| The document actor: threads, snapshots, events; the command journal and its replay | `crates/tf-engine/src/engine.rs` → `journal.rs`; the port in `crates/tf-ports/src/lib.rs`; the file store in `crates/tf-io/src/journal.rs` |
| Sandboxes: fork, diff, three-way merge, discard | `crates/tf-engine/src/document.rs` → `sandbox.rs` (merge); the entity diff in `crates/tf-model/src/diff.rs`; DTOs in `crates/tf-commands/src/sandbox.rs` |
| Domain model of a font project; where each norad field lives | `crates/tf-model/src/lib.rs` |
| Loading and saving a UFO; checks on untrusted UFO folders | `crates/tf-io/src/ufo.rs`, `crates/tf-io/src/limits.rs` |
| Loading and saving a designspace project (masters, sparse layers, kept file bytes) | `crates/tf-io/src/designspace.rs` → `ufo.rs`; conversions in `mapping.rs` |
| Opening and saving documents (`doc.new`, `doc.open`, `doc.save`, `doc.saveAs`, `doc.close`) | `crates/tf-engine/src/engine.rs` (`Engine::create`, the actor) → `files.rs`; the port in `crates/tf-ports/src/repository.rs`; the adapter in `crates/tf-io/src/repository.rs` |
| The command line (`typefaced info`, `convert`, `build`) | `crates/tf-cli/src/main.rs` |
| Proposals that wait for a person (`typefaced proposal`) | `crates/tf-engine/src/proposal.rs`; the files in `crates/tf-io/src/proposals.rs`; the terminal in `crates/tf-cli/src/proposal.rs` |
| Boolean operations (remove overlap, union, intersection, difference) | `crates/tf-geometry/src/boolean.rs` (port) → `crates/tf-boolean/src/checked.rs` (checks every result) → `lib.rs` (linesweeper, a changed copy in `vendor/linesweeper/`) |
| Preparing glyphs for export (decompose, remove overlaps, round, contour direction) | `crates/tf-ops/src/lib.rs` |
| Geometry kernel (hit testing, point edits) | `crates/tf-geometry/src/lib.rs` → `crates/tf-wasm/src/lib.rs` → `packages/geometry-wasm` |
| Instances of a designspace, master compatibility | `crates/tf-interp/src/instance.rs` (a static font) → `glyphs.rs`, `kerning.rs`, `info.rs`, `rules.rs` → `model.rs` (master weights); `compat.rs` (what stops a glyph) |
| Checks before an export (`qa.run`) | `crates/tf-qa/src/lib.rs` (`CHECKS`) → `glyphs.rs`, `names.rs`, `designspace.rs`; rules shared with `tf-compile`: `export/` |
| Shaping a text with a document or sandbox (`shape.test`) | `crates/tf-shape/src/shaper.rs`; the trait and its dispatch in `crates/tf-engine/src/shape.rs` |
| Export pipeline (profiles, stages, cancel, file names, build report) | `crates/tf-build/src/build.rs`, `plan.rs`, `names.rs` and `report.rs`; the tools behind it are the ports in `crates/tf-ports/src/`; the command `export.build` in `crates/tf-engine/src/build.rs`; the wiring in `crates/tf-cli/src/export.rs` |
| UI code | `apps/desktop/src/` |
| Repository gates (layering, licenses, coverage, corpus) | `xtask/src/` |
| Test fonts | `tests/fixtures/` (committed), `tests/corpus/` (downloaded) |
| Spike code and results | `spikes/`, `docs/spikes/` |
| What a milestone delivered, its evidence and carry-over items | `docs/milestones/` |

## Folder map

| Folder | Context file | In one line |
|---|---|---|
| `/` | this file | Workspace manifests, toolchain pins, lint and license config |
| `.cargo/` | [CONTEXT.md](.cargo/CONTEXT.md) | Cargo alias for `cargo xtask` |
| `.github/` | [CONTEXT.md](.github/CONTEXT.md) | PR template |
| `.github/workflows/` | [CONTEXT.md](.github/workflows/CONTEXT.md) | CI pipeline |
| `apps/` | [CONTEXT.md](apps/CONTEXT.md) | Runnable applications |
| `apps/desktop/` | [CONTEXT.md](apps/desktop/CONTEXT.md) | Desktop app package: Vite, TypeScript and Vitest config |
| `apps/desktop/src/` | [CONTEXT.md](apps/desktop/src/CONTEXT.md) | React UI |
| `apps/desktop/src/bench/` | [CONTEXT.md](apps/desktop/src/bench/CONTEXT.md) | Dev-only IPC and WASM benchmark page |
| `apps/desktop/src-tauri/` | [CONTEXT.md](apps/desktop/src-tauri/CONTEXT.md) | Tauri shell crate (driver layer); also covers `capabilities/` |
| `apps/desktop/src-tauri/icons/` | [CONTEXT.md](apps/desktop/src-tauri/icons/CONTEXT.md) | App icons for the bundle |
| `apps/desktop/src-tauri/src/` | [CONTEXT.md](apps/desktop/src-tauri/src/CONTEXT.md) | Tauri entry point and IPC registration |
| `crates/` | [CONTEXT.md](crates/CONTEXT.md) | Rust library crates of the engine |
| `crates/tf-ai-host/` | [CONTEXT.md](crates/tf-ai-host/CONTEXT.md) | AI egress host crate (adapter layer): API key in the OS keychain, streaming proxy to OpenRouter's Messages API |
| `crates/tf-ai-host/src/` | [CONTEXT.md](crates/tf-ai-host/src/CONTEXT.md) | Vault, egress policy, body check, egress host, usage ledger, test server |
| `crates/tf-boolean/` | [CONTEXT.md](crates/tf-boolean/CONTEXT.md) | Boolean engine crate (adapter layer): linesweeper behind the `BooleanEngine` port, regression corpus |
| `crates/tf-boolean/benches/` | [CONTEXT.md](crates/tf-boolean/benches/CONTEXT.md) | Timing of remove-overlap, intersection and difference |
| `crates/tf-boolean/src/` | [CONTEXT.md](crates/tf-boolean/src/CONTEXT.md) | The linesweeper adapter and debris filter |
| `crates/tf-boolean/tests/` | [CONTEXT.md](crates/tf-boolean/tests/CONTEXT.md) | Regression corpus, thin-feature, debris and property tests |
| `crates/tf-boolean/tests/common/` | [CONTEXT.md](crates/tf-boolean/tests/common/CONTEXT.md) | Case set and scanline oracle |
| `crates/tf-build/` | [CONTEXT.md](crates/tf-build/CONTEXT.md) | Export pipeline crate (application layer) |
| `crates/tf-build/benches/` | [CONTEXT.md](crates/tf-build/benches/CONTEXT.md) | The export budget |
| `crates/tf-build/src/` | [CONTEXT.md](crates/tf-build/src/CONTEXT.md) | Request, plan, pipeline, file names, report, progress, errors |
| `crates/tf-build/tests/` | [CONTEXT.md](crates/tf-build/tests/CONTEXT.md) | The pipeline with recording fakes and with the real adapters |
| `crates/tf-cff/` | [CONTEXT.md](crates/tf-cff/CONTEXT.md) | CFF writer crate (domain layer): cubic outlines to a `CFF ` table |
| `crates/tf-cff/src/` | [CONTEXT.md](crates/tf-cff/src/CONTEXT.md) | Builder, charstring encoder, byte encodings |
| `crates/tf-cff/tests/` | [CONTEXT.md](crates/tf-cff/tests/CONTEXT.md) | Tables built and read back with read-fonts and skrifa |
| `crates/tf-cli/` | [CONTEXT.md](crates/tf-cli/CONTEXT.md) | Command-line crate (driver layer): `typefaced info`, `convert`, `build` and `proposal` over the engine |
| `crates/tf-cli/src/` | [CONTEXT.md](crates/tf-cli/src/CONTEXT.md) | The `typefaced` binary |
| `crates/tf-cli/tests/` | [CONTEXT.md](crates/tf-cli/tests/CONTEXT.md) | Tests that run the binary |
| `crates/tf-commands/` | [CONTEXT.md](crates/tf-commands/CONTEXT.md) | Typed command catalog crate (application layer) |
| `crates/tf-commands/src/` | [CONTEXT.md](crates/tf-commands/src/CONTEXT.md) | Commands, queries, registry, error codes, packed-outline codecs, patches, sandbox DTOs |
| `crates/tf-commands/src/snapshots/` | [CONTEXT.md](crates/tf-commands/src/snapshots/CONTEXT.md) | insta snapshots of the command and query schemas |
| `crates/tf-compile/` | [CONTEXT.md](crates/tf-compile/CONTEXT.md) | Font compiler crate (adapter layer): UFO and designspace to TTF through fontc; TTF to OTF |
| `crates/tf-compile/benches/` | [CONTEXT.md](crates/tf-compile/benches/CONTEXT.md) | Compile timing of one static style |
| `crates/tf-compile/src/` | [CONTEXT.md](crates/tf-compile/src/CONTEXT.md) | Compile functions, port adapter, OTF transplant, source outline reader, error type |
| `crates/tf-compile/src/preflight/` | [CONTEXT.md](crates/tf-compile/src/preflight/CONTEXT.md) | Checks before a compile: the files, the rules of `tf-qa`, includes |
| `crates/tf-compile/examples/` | [CONTEXT.md](crates/tf-compile/examples/CONTEXT.md) | Timing programs for Spikes 1 and 2 |
| `crates/tf-compile/tests/` | [CONTEXT.md](crates/tf-compile/tests/CONTEXT.md) | Fixture, port, preflight, corpus, designspace 5, OTF, WOFF2 and hinting tests |
| `crates/tf-compile/tests/bin/` | [CONTEXT.md](crates/tf-compile/tests/bin/CONTEXT.md) | The stand-in for ttfautohint |
| `crates/tf-compile/tests/data/` | [CONTEXT.md](crates/tf-compile/tests/data/CONTEXT.md) | Input files for the tests |
| `crates/tf-engine/` | [CONTEXT.md](crates/tf-engine/CONTEXT.md) | Document engine crate (application layer): reducers, history, transactions, sandboxes, the document actor and its journal |
| `crates/tf-engine/benches/` | [CONTEXT.md](crates/tf-engine/benches/CONTEXT.md) | Commit gate and memory budgets |
| `crates/tf-engine/benches/common/` | [CONTEXT.md](crates/tf-engine/benches/common/CONTEXT.md) | Fonts and edits the engine benches share |
| `crates/tf-engine/proptest-regressions/` | [CONTEXT.md](crates/tf-engine/proptest-regressions/CONTEXT.md) | Failure seeds that proptest replays |
| `crates/tf-engine/src/` | [CONTEXT.md](crates/tf-engine/src/CONTEXT.md) | Document, actor, journal, history, execution context, DTO mapping, patches, sandbox merge |
| `crates/tf-engine/src/reduce/` | [CONTEXT.md](crates/tf-engine/src/reduce/CONTEXT.md) | Reducer dispatch, one file per command family |
| `crates/tf-engine/tests/` | [CONTEXT.md](crates/tf-engine/tests/CONTEXT.md) | Engine tests on saved files |
| `crates/tf-geometry/` | [CONTEXT.md](crates/tf-geometry/CONTEXT.md) | Geometry kernel crate on packed outlines (domain layer) |
| `crates/tf-geometry/benches/` | [CONTEXT.md](crates/tf-geometry/benches/CONTEXT.md) | Headless timing of the hit test |
| `crates/tf-geometry/src/` | [CONTEXT.md](crates/tf-geometry/src/CONTEXT.md) | Hit testing and point edits |
| `crates/tf-interp/` | [CONTEXT.md](crates/tf-interp/CONTEXT.md) | Designspace instances (domain layer) |
| `crates/tf-interp/src/` | [CONTEXT.md](crates/tf-interp/src/CONTEXT.md) | Locations, variation model, glyph and font instances, compatibility check |
| `crates/tf-interp/tests/` | [CONTEXT.md](crates/tf-interp/tests/CONTEXT.md) | Instances of small designspaces and of the corpus families |
| `crates/tf-interp/tests/common/` | [CONTEXT.md](crates/tf-interp/tests/common/CONTEXT.md) | Designspace builder of the tests |
| `crates/tf-interp/tests/data/` | [CONTEXT.md](crates/tf-interp/tests/data/CONTEXT.md) | fontTools reference glyphs and their script |
| `crates/tf-io/` | [CONTEXT.md](crates/tf-io/CONTEXT.md) | File adapter crate (adapter layer): norad ↔ `tf-model`, limits and path checks, shadow font, folder swap; the journal file |
| `crates/tf-io/benches/` | [CONTEXT.md](crates/tf-io/benches/CONTEXT.md) | Journal append + sync timing |
| `crates/tf-io/src/` | [CONTEXT.md](crates/tf-io/src/CONTEXT.md) | UFO and designspace load and save, mapping, limits, errors, the journal file |
| `crates/tf-io/tests/` | [CONTEXT.md](crates/tf-io/tests/CONTEXT.md) | Fixture G1 tests, designspace projects, refused input, recovery; ignored corpus tests |
| `crates/tf-io/tests/common/` | [CONTEXT.md](crates/tf-io/tests/common/CONTEXT.md) | Temp dirs and the G1 checks |
| `crates/tf-model/` | [CONTEXT.md](crates/tf-model/CONTEXT.md) | Domain model crate (domain layer): font, glyph table, sources, designspace |
| `crates/tf-model/benches/` | [CONTEXT.md](crates/tf-model/benches/CONTEXT.md) | Glyph-table and kerning budgets |
| `crates/tf-model/src/` | [CONTEXT.md](crates/tf-model/src/CONTEXT.md) | Model types, glyph table, invariant checks, entity diff, proptest generators |
| `crates/tf-ops/` | [CONTEXT.md](crates/tf-ops/CONTEXT.md) | Export preparation crate (domain layer): decompose, remove overlaps, round, contour direction |
| `crates/tf-ops/src/` | [CONTEXT.md](crates/tf-ops/src/CONTEXT.md) | The operations, one file each |
| `crates/tf-ops/tests/` | [CONTEXT.md](crates/tf-ops/tests/CONTEXT.md) | The operations with the real boolean engine |
| `crates/tf-platform/` | [CONTEXT.md](crates/tf-platform/CONTEXT.md) | OS services crate (adapter layer): data folder, AI settings, audit log, native dialogs |
| `crates/tf-platform/src/` | [CONTEXT.md](crates/tf-platform/src/CONTEXT.md) | Data folder, AI settings and kill switch, audit log, JSON-lines file, native dialogs |
| `crates/tf-ports/` | [CONTEXT.md](crates/tf-ports/CONTEXT.md) | Ports crate (application layer): `JournalStore`, `FontRepository`, `FontCompiler` |
| `crates/tf-ports/src/` | [CONTEXT.md](crates/tf-ports/src/CONTEXT.md) | The port traits |
| `crates/tf-qa/` | [CONTEXT.md](crates/tf-qa/CONTEXT.md) | Export checks crate (application layer): `qa.run` |
| `crates/tf-qa/src/` | [CONTEXT.md](crates/tf-qa/src/CONTEXT.md) | The list of checks and the checks |
| `crates/tf-qa/src/export/` | [CONTEXT.md](crates/tf-qa/src/export/CONTEXT.md) | Component and number rules, shared with `tf-compile` |
| `crates/tf-qa/tests/` | [CONTEXT.md](crates/tf-qa/tests/CONTEXT.md) | One font per check; corpus families |
| `crates/tf-shape/` | [CONTEXT.md](crates/tf-shape/CONTEXT.md) | Text shaping crate (adapter layer): harfrust, `shape.test` |
| `crates/tf-shape/src/` | [CONTEXT.md](crates/tf-shape/src/CONTEXT.md) | The shape function, the service |
| `crates/tf-shape/tests/` | [CONTEXT.md](crates/tf-shape/tests/CONTEXT.md) | `shape.test` with the real compiler |
| `crates/tf-wasm/` | [CONTEXT.md](crates/tf-wasm/CONTEXT.md) | WebAssembly facade crate over `tf-geometry` (driver layer) |
| `crates/tf-wasm/src/` | [CONTEXT.md](crates/tf-wasm/src/CONTEXT.md) | The exported WASM functions |
| `docs/` | [CONTEXT.md](docs/CONTEXT.md) | Research, implementation plan, third-party notices |
| `docs/adr/` | [CONTEXT.md](docs/adr/CONTEXT.md) | Architecture decision records |
| `docs/milestones/` | [CONTEXT.md](docs/milestones/CONTEXT.md) | Milestone exit reviews |
| `docs/spikes/` | [CONTEXT.md](docs/spikes/CONTEXT.md) | Spike reports |
| `packages/` | [CONTEXT.md](packages/CONTEXT.md) | Shared TypeScript packages |
| `packages/ai/` | [CONTEXT.md](packages/ai/CONTEXT.md) | Claude client of the webview (Anthropic SDK, via OpenRouter, over the Rust egress proxy) |
| `packages/ai/src/` | [CONTEXT.md](packages/ai/src/CONTEXT.md) | `tauriFetch`, client and agent loop, demo tools |
| `packages/ai/src/generated/` | [CONTEXT.md](packages/ai/src/generated/CONTEXT.md) | Agent tools and playbook table, written from Rust |
| `packages/bindings/` | [CONTEXT.md](packages/bindings/CONTEXT.md) | Generated IPC bindings package |
| `packages/bindings/src/` | [CONTEXT.md](packages/bindings/src/CONTEXT.md) | The generated `index.ts` |
| `packages/geometry-wasm/` | [CONTEXT.md](packages/geometry-wasm/CONTEXT.md) | Geometry kernel compiled to WebAssembly (`pkg/` is generated) |
| `plans/` | [CONTEXT.md](plans/CONTEXT.md) | Milestone construction plans |
| `spikes/` | [CONTEXT.md](spikes/CONTEXT.md) | Throw-away experiments, each its own Cargo workspace |
| `spikes/spike-boolean/` | [CONTEXT.md](spikes/spike-boolean/CONTEXT.md) | Spike 5: boolean engine for overlap removal |
| `spikes/spike-boolean/src/` | [CONTEXT.md](spikes/spike-boolean/src/CONTEXT.md) | Engines, case set, measurements, report runner |
| `spikes/spike-boolean/benches/` | [CONTEXT.md](spikes/spike-boolean/benches/CONTEXT.md) | Timing benchmark |
| `spikes/spike-collections/` | [CONTEXT.md](spikes/spike-collections/CONTEXT.md) | Spike 6: persistent collections |
| `spikes/spike-collections/src/` | [CONTEXT.md](spikes/spike-collections/src/CONTEXT.md) | Candidate glyph tables |
| `spikes/spike-collections/benches/` | [CONTEXT.md](spikes/spike-collections/benches/CONTEXT.md) | Timing and memory benchmarks |
| `tests/` | [CONTEXT.md](tests/CONTEXT.md) | Shared test data |
| `tests/ci/` | [CONTEXT.md](tests/ci/CONTEXT.md) | Checks of built fonts with OTS, `ttx` and fontspector |
| `tests/differential/` | [CONTEXT.md](tests/differential/CONTEXT.md) | Compares our fonts with fontmake's |
| `tests/corpus/` | [CONTEXT.md](tests/corpus/CONTEXT.md) | Pinned, downloaded font corpus |
| `tests/fixtures/` | [CONTEXT.md](tests/fixtures/CONTEXT.md) | Small committed fonts; also covers `min.ufo/` and `ligatures.ufo/` |
| `vendor/` | [CONTEXT.md](vendor/CONTEXT.md) | Changed copies of third-party crates, outside the workspace |
| `vendor/linesweeper/` | [CONTEXT.md](vendor/linesweeper/CONTEXT.md) | linesweeper 0.4.0 with four fixes: what changed and why |
| `vendor/linesweeper/src/` | [CONTEXT.md](vendor/linesweeper/src/CONTEXT.md) | The library: entry points, topology, output positions |
| `vendor/linesweeper/src/curve/` | [CONTEXT.md](vendor/linesweeper/src/curve/CONTEXT.md) | Order of two curves |
| `vendor/linesweeper/src/sweep/` | [CONTEXT.md](vendor/linesweeper/src/sweep/CONTEXT.md) | The sweep line |
| `xtask/` | [CONTEXT.md](xtask/CONTEXT.md) | Repository task runner crate (tool layer) |
| `xtask/src/` | [CONTEXT.md](xtask/src/CONTEXT.md) | Gate implementations |

Two folders have no `CONTEXT.md` on purpose, because tools read every file in them:
`apps/desktop/src-tauri/capabilities/` (Tauri capability files) and
`tests/fixtures/min.ufo/` (a UFO package). Their parent's `CONTEXT.md` describes them.

## Root files

| File | What it does |
|---|---|
| `AGENTS.md` | The instructions for every coding agent: read this file first, keep the maps true, hard rules, commands, CI jobs |
| `CLAUDE.md` | Imports `AGENTS.md` for Claude Code; holds nothing else |
| `CONTEXT.md` | This file: project summary, folder map, file map |
| `README.md` | Short public description and status |
| `LICENSE` | Proprietary license, all rights reserved |
| `Cargo.toml` | Rust workspace: members (`crates/*`, the Tauri crate, `xtask`), shared package fields, shared dependency versions, lints (`unsafe_code`, `unwrap_used`, `expect_used` denied), release profile, bench profile without LTO |
| `Cargo.lock` | Locked Rust dependency versions for the workspace |
| `rust-toolchain.toml` | Pins Rust 1.98.1 with rustfmt, clippy, llvm-tools and the `wasm32-unknown-unknown` target |
| `clippy.toml` | Allows `unwrap`/`expect` inside tests only |
| `deny.toml` | cargo-deny config; its `[licenses] allow` list is the single license allow-list for Rust and npm |
| `package.json` | pnpm workspace root: pinned pnpm, Biome and TypeScript; `lint`, `typecheck`, `test`, `test:ci` scripts run across packages |
| `pnpm-workspace.yaml` | Declares `apps/*` and `packages/*` as pnpm packages |
| `pnpm-lock.yaml` | Locked npm dependency versions |
| `biome.json` | Biome lint and format config; skips the generated bindings |
| `.nvmrc` | Pins Node 24 |
| `.editorconfig` | UTF-8, LF, 2-space indent (4 for Rust and TOML) |
| `.gitattributes` | LF line endings; marks fonts, images and archives as binary |
| `.gitignore` | Ignores build output, `node_modules`, `.env*`, coverage, Claude worktrees and local settings |

## File map

Every file in the repository except the `CONTEXT.md` files. `cargo xtask context update`
generates this block; never edit it by hand. Not shown because git ignores them:
`target/`, `apps/desktop/dist/` and `packages/geometry-wasm/pkg/` (build output), `node_modules/`, `tests/corpus/.cache/`
(downloaded corpus) and `.claude/` (agent worktrees and local settings).

<!-- file-map:start (generated by `cargo xtask context update`) -->
```text
.
├── .cargo/config.toml
├── .github/
│   ├── workflows/ci.yml
│   └── pull_request_template.md
├── apps/desktop/
│   ├── src/
│   │   ├── bench/
│   │   │   ├── BenchPage.test.tsx
│   │   │   ├── BenchPage.tsx
│   │   │   ├── bench.css
│   │   │   ├── draw.test.ts
│   │   │   ├── draw.ts
│   │   │   ├── kernel.test.ts
│   │   │   ├── kernel.ts
│   │   │   ├── outline.test.ts
│   │   │   ├── outline.ts
│   │   │   ├── runners.ts
│   │   │   ├── stats.test.ts
│   │   │   └── stats.ts
│   │   ├── App.css
│   │   ├── App.test.tsx
│   │   ├── App.tsx
│   │   ├── main.tsx
│   │   └── vite-env.d.ts
│   ├── src-tauri/
│   │   ├── capabilities/default.json
│   │   ├── icons/
│   │   │   ├── 128x128.png
│   │   │   ├── 128x128@2x.png
│   │   │   ├── 32x32.png
│   │   │   ├── Square107x107Logo.png
│   │   │   ├── Square142x142Logo.png
│   │   │   ├── Square150x150Logo.png
│   │   │   ├── Square284x284Logo.png
│   │   │   ├── Square30x30Logo.png
│   │   │   ├── Square310x310Logo.png
│   │   │   ├── Square44x44Logo.png
│   │   │   ├── Square71x71Logo.png
│   │   │   ├── Square89x89Logo.png
│   │   │   ├── StoreLogo.png
│   │   │   ├── icon.icns
│   │   │   ├── icon.ico
│   │   │   └── icon.png
│   │   ├── src/
│   │   │   ├── ai.rs
│   │   │   ├── bench.rs
│   │   │   ├── lib.rs
│   │   │   └── main.rs
│   │   ├── .gitignore
│   │   ├── Cargo.toml
│   │   ├── build.rs
│   │   ├── tauri.conf.json
│   │   └── windows-app-manifest.xml
│   ├── .gitignore
│   ├── index.html
│   ├── package.json
│   ├── tsconfig.json
│   ├── tsconfig.node.json
│   └── vite.config.ts
├── crates/
│   ├── tf-ai-host/
│   │   ├── src/
│   │   │   ├── body.rs
│   │   │   ├── host.rs
│   │   │   ├── ledger.rs
│   │   │   ├── lib.rs
│   │   │   ├── policy.rs
│   │   │   ├── test_server.rs
│   │   │   └── vault.rs
│   │   └── Cargo.toml
│   ├── tf-boolean/
│   │   ├── benches/ops.rs
│   │   ├── src/
│   │   │   ├── checked.rs
│   │   │   └── lib.rs
│   │   ├── tests/
│   │   │   ├── common/
│   │   │   │   ├── cases.rs
│   │   │   │   ├── mod.rs
│   │   │   │   └── oracle.rs
│   │   │   ├── checked.rs
│   │   │   ├── properties.proptest-regressions
│   │   │   ├── properties.rs
│   │   │   └── regression.rs
│   │   └── Cargo.toml
│   ├── tf-build/
│   │   ├── benches/export.rs
│   │   ├── src/
│   │   │   ├── build.rs
│   │   │   ├── error.rs
│   │   │   ├── lib.rs
│   │   │   ├── names.rs
│   │   │   ├── plan.rs
│   │   │   ├── progress.rs
│   │   │   └── report.rs
│   │   ├── tests/
│   │   │   ├── adapters.rs
│   │   │   ├── build.rs
│   │   │   └── corpus.rs
│   │   └── Cargo.toml
│   ├── tf-cff/
│   │   ├── src/
│   │   │   ├── charstring.rs
│   │   │   ├── encode.rs
│   │   │   ├── lib.rs
│   │   │   └── outline.rs
│   │   ├── tests/read_back.rs
│   │   └── Cargo.toml
│   ├── tf-cli/
│   │   ├── src/
│   │   │   ├── export.rs
│   │   │   ├── main.rs
│   │   │   └── proposal.rs
│   │   ├── tests/cli.rs
│   │   └── Cargo.toml
│   ├── tf-commands/
│   │   ├── src/
│   │   │   ├── snapshots/
│   │   │   │   ├── doc.close.snap
│   │   │   │   ├── doc.new.snap
│   │   │   │   ├── doc.open.snap
│   │   │   │   ├── doc.redo.snap
│   │   │   │   ├── doc.save.snap
│   │   │   │   ├── doc.saveAs.snap
│   │   │   │   ├── doc.undo.snap
│   │   │   │   ├── export.build.snap
│   │   │   │   ├── features.editCode.snap
│   │   │   │   ├── features.setCode.snap
│   │   │   │   ├── font.setInfo.snap
│   │   │   │   ├── font.setVerticalMetrics.snap
│   │   │   │   ├── glyph.addAnchor.snap
│   │   │   │   ├── glyph.addComponent.snap
│   │   │   │   ├── glyph.create.snap
│   │   │   │   ├── glyph.decompose.snap
│   │   │   │   ├── glyph.delete.snap
│   │   │   │   ├── glyph.deletePoints.snap
│   │   │   │   ├── glyph.duplicate.snap
│   │   │   │   ├── glyph.insertPoint.snap
│   │   │   │   ├── glyph.moveAnchor.snap
│   │   │   │   ├── glyph.movePoints.snap
│   │   │   │   ├── glyph.removeAnchor.snap
│   │   │   │   ├── glyph.removeComponent.snap
│   │   │   │   ├── glyph.rename.snap
│   │   │   │   ├── glyph.setCodepoints.snap
│   │   │   │   ├── glyph.setOutline.snap
│   │   │   │   ├── glyph.setWidth.snap
│   │   │   │   ├── glyph.toggleSmooth.snap
│   │   │   │   ├── glyph.transform.snap
│   │   │   │   ├── kerning.removePairs.snap
│   │   │   │   ├── kerning.setGroup.snap
│   │   │   │   ├── kerning.setPairs.snap
│   │   │   │   ├── qa.run.snap
│   │   │   │   ├── query.diff.snap
│   │   │   │   ├── query.features.snap
│   │   │   │   ├── query.fontSummary.snap
│   │   │   │   ├── query.getGlyph.snap
│   │   │   │   ├── query.kerning.snap
│   │   │   │   ├── query.listGlyphs.snap
│   │   │   │   └── shape.test.snap
│   │   │   ├── build.rs
│   │   │   ├── command.rs
│   │   │   ├── error.rs
│   │   │   ├── lib.rs
│   │   │   ├── packed.rs
│   │   │   ├── patch.rs
│   │   │   ├── query.rs
│   │   │   ├── registry.rs
│   │   │   ├── sandbox.rs
│   │   │   └── tools.rs
│   │   └── Cargo.toml
│   ├── tf-compile/
│   │   ├── benches/export.rs
│   │   ├── examples/
│   │   │   ├── baseline.rs
│   │   │   └── compile.rs
│   │   ├── src/
│   │   │   ├── preflight/
│   │   │   │   ├── includes.rs
│   │   │   │   ├── mod.rs
│   │   │   │   └── project.rs
│   │   │   ├── compiler.rs
│   │   │   ├── hint.rs
│   │   │   ├── lib.rs
│   │   │   ├── otf.rs
│   │   │   ├── source.rs
│   │   │   └── woff2.rs
│   │   ├── tests/
│   │   │   ├── bin/fake_hinter.rs
│   │   │   ├── data/
│   │   │   │   ├── discrete-axis.designspace
│   │   │   │   └── two-masters.designspace
│   │   │   ├── compile_fixture.rs
│   │   │   ├── corpus.rs
│   │   │   ├── designspace_v5.rs
│   │   │   ├── hint.rs
│   │   │   ├── otf.rs
│   │   │   ├── port.rs
│   │   │   ├── preflight.rs
│   │   │   └── woff2.rs
│   │   └── Cargo.toml
│   ├── tf-engine/
│   │   ├── benches/
│   │   │   ├── common/mod.rs
│   │   │   ├── commit.rs
│   │   │   └── memory.rs
│   │   ├── proptest-regressions/sandbox.txt
│   │   ├── src/
│   │   │   ├── reduce/
│   │   │   │   ├── font.rs
│   │   │   │   ├── mod.rs
│   │   │   │   ├── outline.rs
│   │   │   │   ├── parts.rs
│   │   │   │   └── structure.rs
│   │   │   ├── agent.rs
│   │   │   ├── build.rs
│   │   │   ├── ctx.rs
│   │   │   ├── document.rs
│   │   │   ├── engine.rs
│   │   │   ├── files.rs
│   │   │   ├── history.rs
│   │   │   ├── journal.rs
│   │   │   ├── lib.rs
│   │   │   ├── line_diff.rs
│   │   │   ├── map.rs
│   │   │   ├── patch.rs
│   │   │   ├── proposal.rs
│   │   │   ├── query.rs
│   │   │   ├── recovery.rs
│   │   │   ├── sandbox.rs
│   │   │   └── shape.rs
│   │   ├── tests/
│   │   │   ├── proposals.rs
│   │   │   └── saved_files.rs
│   │   └── Cargo.toml
│   ├── tf-geometry/
│   │   ├── benches/hit_test.rs
│   │   ├── src/
│   │   │   ├── boolean.rs
│   │   │   ├── deviation.rs
│   │   │   └── lib.rs
│   │   └── Cargo.toml
│   ├── tf-interp/
│   │   ├── src/
│   │   │   ├── axes.rs
│   │   │   ├── compat.rs
│   │   │   ├── glyphs.rs
│   │   │   ├── info.rs
│   │   │   ├── instance.rs
│   │   │   ├── kerning.rs
│   │   │   ├── lib.rs
│   │   │   ├── masters.rs
│   │   │   ├── model.rs
│   │   │   └── rules.rs
│   │   ├── tests/
│   │   │   ├── common/mod.rs
│   │   │   ├── data/
│   │   │   │   ├── fonttools_instance.py
│   │   │   │   └── source-sans-light.txt
│   │   │   ├── corpus.rs
│   │   │   ├── fonts.rs
│   │   │   └── instances.rs
│   │   └── Cargo.toml
│   ├── tf-io/
│   │   ├── benches/journal.rs
│   │   ├── src/
│   │   │   ├── atomic.rs
│   │   │   ├── designspace.rs
│   │   │   ├── error.rs
│   │   │   ├── incremental.rs
│   │   │   ├── journal.rs
│   │   │   ├── lib.rs
│   │   │   ├── limits.rs
│   │   │   ├── lock.rs
│   │   │   ├── losses.rs
│   │   │   ├── mapping.rs
│   │   │   ├── names.rs
│   │   │   ├── package.rs
│   │   │   ├── proposals.rs
│   │   │   ├── repository.rs
│   │   │   ├── scratch.rs
│   │   │   ├── sink.rs
│   │   │   └── ufo.rs
│   │   ├── tests/
│   │   │   ├── common/
│   │   │   │   ├── mod.rs
│   │   │   │   └── rich.rs
│   │   │   ├── concurrent.rs
│   │   │   ├── corpus.rs
│   │   │   ├── designspace.rs
│   │   │   ├── edits.rs
│   │   │   ├── incremental.rs
│   │   │   ├── nesting.rs
│   │   │   ├── package.rs
│   │   │   ├── repository.rs
│   │   │   ├── saves.rs
│   │   │   ├── sink.rs
│   │   │   └── ufo.rs
│   │   └── Cargo.toml
│   ├── tf-model/
│   │   ├── benches/
│   │   │   ├── glyph_table.rs
│   │   │   └── kerning.rs
│   │   ├── src/
│   │   │   ├── designspace.rs
│   │   │   ├── diff.rs
│   │   │   ├── error.rs
│   │   │   ├── font.rs
│   │   │   ├── glyph.rs
│   │   │   ├── ids.rs
│   │   │   ├── lib.rs
│   │   │   ├── lib_value.rs
│   │   │   ├── name.rs
│   │   │   ├── source.rs
│   │   │   ├── table.rs
│   │   │   ├── testing.rs
│   │   │   └── validate.rs
│   │   └── Cargo.toml
│   ├── tf-ops/
│   │   ├── src/
│   │   │   ├── decompose.rs
│   │   │   ├── direction.rs
│   │   │   ├── error.rs
│   │   │   ├── lib.rs
│   │   │   ├── outline.rs
│   │   │   ├── overlap.rs
│   │   │   ├── round.rs
│   │   │   └── test_fonts.rs
│   │   ├── tests/engine.rs
│   │   └── Cargo.toml
│   ├── tf-platform/
│   │   ├── src/
│   │   │   ├── ai_settings.rs
│   │   │   ├── app_dirs.rs
│   │   │   ├── audit.rs
│   │   │   ├── json_lines.rs
│   │   │   ├── lib.rs
│   │   │   ├── lock.rs
│   │   │   ├── prompt.rs
│   │   │   └── test_folder.rs
│   │   └── Cargo.toml
│   ├── tf-ports/
│   │   ├── src/
│   │   │   ├── audit.rs
│   │   │   ├── compiler.rs
│   │   │   ├── lib.rs
│   │   │   ├── output.rs
│   │   │   ├── packaging.rs
│   │   │   ├── proposal.rs
│   │   │   └── repository.rs
│   │   └── Cargo.toml
│   ├── tf-qa/
│   │   ├── src/
│   │   │   ├── export/
│   │   │   │   ├── components.rs
│   │   │   │   ├── graph.rs
│   │   │   │   ├── mod.rs
│   │   │   │   └── numbers.rs
│   │   │   ├── designspace.rs
│   │   │   ├── glyphs.rs
│   │   │   ├── lib.rs
│   │   │   ├── names.rs
│   │   │   └── subject.rs
│   │   ├── tests/
│   │   │   ├── checks.rs
│   │   │   └── corpus.rs
│   │   └── Cargo.toml
│   ├── tf-shape/
│   │   ├── src/
│   │   │   ├── lib.rs
│   │   │   └── shaper.rs
│   │   ├── tests/shape_test.rs
│   │   └── Cargo.toml
│   └── tf-wasm/
│       ├── src/lib.rs
│       └── Cargo.toml
├── docs/
│   ├── adr/
│   │   ├── 0001-desktop-shell-tauri-2-webview2.md
│   │   ├── 0002-rust-engine-owns-document-state.md
│   │   ├── 0003-persistent-state-snapshot-undo-actor-rcu.md
│   │   ├── 0004-commands-as-single-api.md
│   │   ├── 0005-native-formats-ufo-designspace-typefaced-package.md
│   │   ├── 0006-compiler-fontc-in-process.md
│   │   ├── 0007-cff-otf-via-ttf-transplant.md
│   │   ├── 0008-boolean-engine.md
│   │   ├── 0009-ai-orchestration-typescript-sdk-rust-egress.md
│   │   ├── 0010-ai-edits-as-sandbox-proposals.md
│   │   ├── 0011-model-configuration.md
│   │   ├── 0012-mcp-server-rmcp.md
│   │   ├── 0013-ui-stack-react-zustand-canvas2d-wasm.md
│   │   ├── 0014-studio-and-workbench-workspace-profiles.md
│   │   ├── 0015-parametric-glyph-engine.md
│   │   ├── 0016-proprietary-license-dependency-policy-clean-room.md
│   │   ├── 0017-persistent-collections.md
│   │   ├── 0018-hinting-ttfautohint-sidecar.md
│   │   ├── 0019-clean-room-spacing-algorithm.md
│   │   ├── README.md
│   │   └── template.md
│   ├── milestones/
│   │   ├── m0-exit.md
│   │   ├── m1-exit.md
│   │   └── m2-exit.md
│   ├── spikes/
│   │   ├── spike-1-fontc.md
│   │   ├── spike-2-cff.md
│   │   ├── spike-2-fontview-inria-sans.png
│   │   ├── spike-3-ipc.md
│   │   ├── spike-4-ai-egress.md
│   │   ├── spike-5-boolean.md
│   │   └── spike-6-collections.md
│   ├── implementation-plan.md
│   ├── research.md
│   └── third-party-notices.md
├── packages/
│   ├── ai/
│   │   ├── src/
│   │   │   ├── generated/tools.json
│   │   │   ├── agent.test.ts
│   │   │   ├── agent.ts
│   │   │   ├── fakeProxy.ts
│   │   │   ├── fontTools.test.ts
│   │   │   ├── fontTools.ts
│   │   │   ├── index.ts
│   │   │   ├── outcome.test.ts
│   │   │   ├── outcome.ts
│   │   │   ├── tauriFetch.test.ts
│   │   │   └── tauriFetch.ts
│   │   ├── package.json
│   │   ├── tsconfig.json
│   │   └── vitest.config.ts
│   ├── bindings/
│   │   ├── src/index.ts
│   │   ├── package.json
│   │   └── tsconfig.json
│   └── geometry-wasm/
│       ├── .gitignore
│       └── package.json
├── plans/
│   ├── typefaced-m0-foundations-and-spikes.md
│   ├── typefaced-m1-fixes.md
│   ├── typefaced-m1-headless-engine.md
│   ├── typefaced-m2-build-pipeline.md
│   └── typefaced-m3-ai-platform.md
├── spikes/
│   ├── spike-boolean/
│   │   ├── benches/engines.rs
│   │   ├── src/
│   │   │   ├── cases.rs
│   │   │   ├── engines.rs
│   │   │   ├── lib.rs
│   │   │   ├── main.rs
│   │   │   └── measure.rs
│   │   ├── Cargo.lock
│   │   └── Cargo.toml
│   └── spike-collections/
│       ├── benches/
│       │   ├── memory.rs
│       │   └── ops.rs
│       ├── src/lib.rs
│       ├── Cargo.lock
│       └── Cargo.toml
├── tests/
│   ├── ci/
│   │   ├── check_fonts.py
│   │   ├── fontspector-exceptions.toml
│   │   ├── requirements.txt
│   │   └── test_check_fonts.py
│   ├── corpus/
│   │   ├── .gitignore
│   │   ├── SOURCES.md
│   │   └── manifest.toml
│   ├── differential/
│   │   ├── build_reference.py
│   │   ├── compare_tables.py
│   │   ├── known-differences.toml
│   │   ├── requirements.in
│   │   ├── requirements.txt
│   │   └── test_compare_tables.py
│   └── fixtures/
│       ├── ligatures.ufo/
│       │   ├── glyphs/
│       │   │   ├── _notdef.glif
│       │   │   ├── contents.plist
│       │   │   ├── f.glif
│       │   │   ├── f_i.glif
│       │   │   ├── f_l.glif
│       │   │   ├── i.glif
│       │   │   ├── l.glif
│       │   │   └── space.glif
│       │   ├── fontinfo.plist
│       │   ├── layercontents.plist
│       │   └── metainfo.plist
│       └── min.ufo/
│           ├── glyphs/
│           │   ├── A_.glif
│           │   ├── A_acute.glif
│           │   ├── O_.glif
│           │   ├── _notdef.glif
│           │   ├── acute.glif
│           │   ├── contents.plist
│           │   └── space.glif
│           ├── fontinfo.plist
│           ├── layercontents.plist
│           └── metainfo.plist
├── vendor/linesweeper/
│   ├── src/
│   │   ├── curve/
│   │   │   ├── line.rs
│   │   │   ├── mod.rs
│   │   │   ├── split_quad.rs
│   │   │   └── transverse.rs
│   │   ├── sweep/
│   │   │   ├── mod.rs
│   │   │   ├── output_event.rs
│   │   │   ├── range.rs
│   │   │   └── sweep_line.rs
│   │   ├── arbitrary.rs
│   │   ├── generators.rs
│   │   ├── geom.rs
│   │   ├── lib.rs
│   │   ├── num.rs
│   │   ├── order.rs
│   │   ├── perturbation.rs
│   │   ├── position.rs
│   │   ├── segments.rs
│   │   ├── topology.rs
│   │   ├── treevec.rs
│   │   └── typed_vec.rs
│   ├── Cargo.toml
│   ├── LICENSE-APACHE
│   ├── LICENSE-MIT
│   └── README.md
├── xtask/
│   ├── src/
│   │   ├── context.rs
│   │   ├── corpus.rs
│   │   ├── coverage.rs
│   │   ├── deps.rs
│   │   ├── differential.rs
│   │   ├── licenses.rs
│   │   ├── main.rs
│   │   ├── tools.rs
│   │   └── tools_json.rs
│   └── Cargo.toml
├── .editorconfig
├── .gitattributes
├── .gitignore
├── .nvmrc
├── AGENTS.md
├── CLAUDE.md
├── Cargo.lock
├── Cargo.toml
├── LICENSE
├── README.md
├── biome.json
├── clippy.toml
├── deny.toml
├── package.json
├── pnpm-lock.yaml
├── pnpm-workspace.yaml
└── rust-toolchain.toml
```
<!-- file-map:end -->

## Keeping these files true

`cargo xtask context check` runs in CI and fails when:
- a folder has no `CONTEXT.md`, or an exempt folder has one;
- a file is not named, in backticks, in its folder's `CONTEXT.md`;
- a subfolder is not listed in its parent's `CONTEXT.md`, or its `CONTEXT.md` is not
  linked from the folder map above;
- a relative link in a `CONTEXT.md` points to nothing;
- a Rust file does not start with a `//!` comment that says what it does;
- the file map above is out of date.

Keep facts that change often out of `CONTEXT.md`: step status lives in `plans/`, ADR
status on each ADR's `Status:` line, versions in the manifests.
