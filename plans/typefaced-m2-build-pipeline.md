# Blueprint: Typefaced M2 — Build pipeline

**Status: COMPLETE** (2027-01-02). Exit review: [m2-exit.md](../docs/milestones/m2-exit.md). Every gate is answered (2027-01-01): G1 fontc `=3.0.0`; G2–G11 take their proposed defaults (G9: option A, a hard CI gate).

**Objective.** Carry out milestone M2 of [docs/implementation-plan.md](../docs/implementation-plan.md) §14. When M2 is done, a document open in the engine builds to fonts:
- static TTF and static CFF OTF for every source or instance, variable TTF for a designspace, WOFF2 of each;
- a preflight that refuses what fontc cannot build, with a suggested fix;
- an instancer for static fonts from a designspace;
- overlap removal, decomposition and rounding before compiling;
- optional ttfautohint for static TTF;
- a JSON build report;
- `export.build` in the catalog and `typefaced build` in the CLI;
- CI that builds the corpus, checks every output with OTS, `ttx` and fontspector, compares it with fontmake, and gates the export budgets.

After that, M3 (AI platform) can start; with a second contributor M3 may already run in parallel.

| | |
|---|---|
| Created | 2026-10-21 |
| Scope | M2 only. M3 gets its own blueprint, created in Step 13 (rolling-wave planning). |
| Mode | Branch / PR / CI for every step. |
| Steps | 15 (Steps 5 and 7 are split in two) · critical path of 8 steps · up to 3 steps in parallel |
| Effort | About 23 working days solo; about 15.5 days on the critical path with parallel agents. §14 estimates 5 weeks. |
| Source documents | `docs/implementation-plan.md` §4.2 (layers), §5.4 (`tf-interp`), §5.8 (`tf-cff`), §5.10 (ports), §5.13 (`tf-build` + `tf-compile`), §5.15 (`tf-qa`), §10.4 (budgets), §12 (quality), §13 (CI), §15 R1, R2, R10, R16, Appendix A (export, QA), Appendix B (licences); ADR-0005, ADR-0006, ADR-0007, ADR-0008, ADR-0018; [m0-exit.md](../docs/milestones/m0-exit.md) and [m1-exit.md](../docs/milestones/m1-exit.md) (carry-over) |

## How to use this plan

- **One step per session and per pull request.** A fresh agent needs only four parts of this file: *Conventions*, *Invariants*, *User gates* and the step's own section.
- **Prompt for a new session:** `Execute Step N of plans/typefaced-m2-build-pipeline.md, including commit, push and PR.`
- **Before you start:**
  - check that every step in *Depends on* is DONE in the status table;
  - check that every gate your step names has an answer in the *Change log*. If a gate has no answer, ask the user and stop;
  - update your local `main`.
- **When you finish:** set your row to `DONE (#PR)` inside your own PR, then stop.
- **Consent.**
  - A request to execute a step covers that step's local commits, the branch push, opening the PR, and the tools listed in its **Installs** row.
  - Merging, changing repository settings, posting on public trackers (for example the fontc issues of Step 13), and anything marked **GATE** each need a separate, explicit yes from the user in chat.

## Status

| Step | Title | Depends on | Tier | Effort | Status |
|---|---|---|---|---|---|
| 1 | Export baseline: timing harness, a shared-feature variable family, release-build timing | — | default | 1 d | DONE (#45) |
| 2 | fontc 3.0.0, fontations and norad 0.19.2 as one upgrade | — | strongest | 3 d | DONE (#44) |
| 3 | `FontCompiler` port: compile from the engine's `Font` | 1, 2, 4 | strongest | 2.5 d | DONE (#51) |
| 4 | `tf-qa`: build preflight and `qa.run` | 2, 5.1 | strongest | 1.5 d | DONE (#49) |
| 5.1 | `tf-interp`: variation model, glyph instancing, compatibility | 1 | strongest | 1.5 d | DONE (#46) |
| 5.2 | `tf-interp`: kerning, font info, rules, names; corpus check | 5.1 | strongest | 1 d | DONE (#48) |
| 6 | `tf-ops`: decompose, remove overlaps, round, direction | — | default | 1.5 d | DONE (#47) |
| 7.1 | `tf-build`: plan, profiles and stages | 3, 4, 5.2, 6, 8 | strongest | 1.5 d | DONE (#54) |
| 7.2 | `tf-build`: output sink, build report, real-adapter test | 7.1 | strongest | 1.5 d | DONE (#55) |
| 8 | WOFF2 and the ttfautohint sidecar | — | default | 1.5 d | DONE (#52) |
| 9 | `tf-cff`: Top DICT FontInfo and operator merging | — | strongest | 1 d | DONE (#50) |
| 10 | `export.build` and `typefaced build` | 7.2 | default | 1 d | DONE (#56) |
| 11 | CI: corpus builds, OTS, `ttx`, fontspector, export budgets | 1, 9, 10 | default | 1.5 d | DONE (#57) |
| 12 | Differential tests against fontmake | 11 | default | 2.5 d | DONE (#58) |
| 13 | M2 exit review and handoff | all | strongest | 0.5 d | DONE (#59) |

**Tier:**
- `strongest`: run with the most capable model available. Used where the step is correctness-critical: the norad and model migration, compile semantics, preflight, interpolation, the pipeline, the CFF writer.
- `default`: the normal coding model.

## Dependency graph and parallel waves

```mermaid
flowchart LR
  S1["1 Baseline"] --> S3["3 FontCompiler port"]
  S2["2 fontc 3.0.0"] --> S3
  S1 --> S51["5.1 Variation model"]
  S51 --> S52["5.2 Kerning, info, rules"]
  S51 --> S4["4 tf-qa preflight"]
  S2 --> S4
  S4 --> S3
  S3 --> S71["7.1 tf-build stages"]
  S52 --> S71
  S6["6 tf-ops"] --> S71
  S8["8 WOFF2 + ttfautohint"] --> S71
  S71 --> S72["7.2 Sink, report"]
  S72 --> S10["10 export.build + CLI"]
  S1 --> S11["11 CI verification"]
  S9["9 tf-cff gaps"] --> S11
  S10 --> S11
  S11 --> S12["12 fontmake differential"]
  S12 --> S13["13 Exit"]
```

| Wave | Steps (‖ = can run in parallel) | Files shared by the parallel steps |
|---|---|---|
| A | 1 ‖ 2 ‖ 9 | root `Cargo.toml`, `Cargo.lock`, root `CONTEXT.md`, `crates/CONTEXT.md`, status table; `crates/tf-compile/Cargo.toml`, `crates/tf-compile/CONTEXT.md` (1 adds a bench, 2 moves fontc, the fontations crates and norad, 9 touches `src/otf.rs`); `crates/tf-cff/Cargo.toml` (2 bumps read-fonts, 9 edits the crate: 9 rebases onto 2) |
| B | 5.1 ‖ 6 ‖ 8 | root files; `crates/tf-ports/src/lib.rs` and `crates/tf-ports/CONTEXT.md` (8 adds two ports) |
| C | 4 ‖ 5.2 | root files; `crates/tf-interp` (4 calls 5.1's compatibility check while 5.2 extends the crate) |
| C2 | 3 | — (after 4, whose rules it calls) |
| D | 7.1 | — |
| E | 7.2 | — |
| F | 10 | — |
| G | 11 | — |
| H | 12 | — |
| I | 13 | — |

- **Critical path:** 2 → 4 → 3 → 7.1 → 7.2 → 10 → 11 → 12 → 13, about 15.5 working days. Step 4 waits for Step 2 (both change `tf-compile`'s preflight) and Step 3 for Step 4 (the adapter calls `tf-qa`'s rules instead of keeping its own copy).
- Steps 6, 8 and 9 are off the critical path.
- Conflicts in shared files are resolved with the *merge protocol* below.

## Carry-over from M0 and M1

| Carry-over item (source) | Step | Note |
|---|---|---|
| `FontCompiler` port; compile from the engine's `Font`; keep panic capture (M0, M1) | 3 | `tf-compile` is path-only today and reads UFOs with its own norad |
| Decide on a worker process if the release profile moves to `panic = "abort"` (M0) | 3 | The profile keeps `panic = "unwind"`; recorded, not changed (see *Conventions*) |
| Re-time the static TTF on an idle machine before CI sets the budget (M0, ADR-0006) | 1 | The gate itself is in Step 11 (G9) |
| Consider `lto = "thin"` for local release builds (M0) | 1 | Measure and record; add a profile only if it halves the build |
| A variable family with one shared feature file in the corpus (M0) | 1 | fontc 3.0.0 cannot merge Source Sans's per-master features (Step 2), so this family is the variable source with feature code |
| `tf-cff`: Top DICT FontInfo, operator merging (9); `.N` duplicate names (3); static instances from a designspace (5.1, 5.2); rendering comparison against fontmake (12) (M0) | 3, 5.1, 5.2, 9, 12 | `vmtx`/`VORG` is in the scope fence |
| CI: `ttx` and OTS on built OTFs, on every change (M0, ADR-0007) | 11 | |
| Report the fontc panics and the `NonIdenticalFea` limitation upstream (M0) | 13 | fontc 2.0 fixed `NonIdenticalFea` for mergeable features; report only what Step 2 records fontc 3.0.0 still gets wrong. Posting needs the user's yes |
| norad 0.19.x: drop the quick-xml ignores, re-run G1 (M1) | 2 | With fontc 3.0.0, which uses norad 0.19.2 (G1) |
| Watch fontc PR #2070 and new fontc releases (M0, M1) | 1, 13 | |
| The #37 export checks (components, numbers, includes) move into the preflight (M1 fixes, `m1-exit.md` *What M2 inherits*, ADR-0006 amendment of 2027-01-01) | 4, 3 | Components and numbers into `tf-qa`; the include rule stays in the adapter (it reads files) |
| `Checked<Linesweeper>` and `BooleanError::Unreliable` shown to the user (M1 fixes) | 6, 7.1 | |
| The shared feature folder (`CompileOptions::shared_features`) reaches the build (M1 fixes) | 3, 10 | `--shared-features` in the CLI; the export window (M4) needs a picker |
| Remove `vendor/linesweeper` once a release has its fixes; the unposted upstream report F6 (upstream moved to Radicle) (M1 fixes) | 13 | Posting needs the user's yes |
| Designspace losses on the first command that changes a designspace (M1 fixes) | — | No such command in M2 (scope fence) |

## Scope fence (not in M2)

- **Background jobs** (`tf-jobs`), the content-addressed stage cache, idempotent re-requests. M2 builds run synchronously with progress events and a cancel handle (G10).
- **Shaping** (`tf-shape`, harfrust) and the "shape sample strings" verify stage. harfrust (0.16.2 on 2027-01-01) pins its own read-fonts; it comes with the shaping work.
- **In-app binary QA** (a `BinaryQa` port over fontspector). M2 runs fontspector as a CI tool only (G6).
- **`qa.fix`**, `query.qaFindings`, `glyph.applyOperation`, `export.installForTesting` (Appendix A). M2 adds `qa.run` and `export.build` only.
- **The HTML build report.** M2 writes JSON.
- **CFF subroutinisation, CFF hinting, CFF2, `vmtx`/`VORG`** (after 1.0, or with vertical fonts).
- **Variable CFF, hinted variable TTF** (ADR-0007, ADR-0018).
- **The "Proof" export profile.**
- **Bundling the ttfautohint sidecar into the app** (Tauri sidecar config, M4). M2 calls it from a configured path.
- **Designspace features fontc 3.0.0 cannot build** (Step 2 records them). The preflight refuses them (G3).
- **Editing commands** for designspaces, metrics or features.
- **A designspace writer** that keeps v5 data (M7). The temporary designspace for fontc is written fresh from the model (G2).
- `AGENTS.md` changes. Only Step 13 proposes them, and the user approves them.

## Deviations from the implementation plan (deliberate)

1. **Synchronous builds.** §5.13 makes every export a cancellable background job. M1's engine is synchronous (M1 deviation 1), and `tf-jobs` is not in M2. A build runs on the document actor with progress events and a cancel handle the caller holds outside the actor's mailbox (G10).
2. **No stage cache.** §5.13's content-addressed cache waits for `tf-jobs`. A build recomputes every stage.
3. **fontc reads a temporary project written from the model** (§5.13 stage 5 as written, ADR-0006). The `Source`-trait integration stays a later option.
4. **fontspector in CI only** (G6). §5.13's verify stage runs it in-app; M2 parses the output back with read-fonts and checks OTF outlines instead.
5. **The verify stage does not shape** (no harfrust; see the scope fence).
6. **ttfautohint is fetched, not bundled** (G8): `cargo xtask tools fetch` downloads a pinned binary for development; the adapter takes its path from configuration.
7. *(Withdrawn on 2027-01-01.)* One shared `features.fea` per variable build is no longer needed: fontc 3.0.0 compiles per-master features and merges them, as fontmake does (G1), once their includes resolve (Step 3). It refuses masters that differ in more than positions, such as Source Sans 3 (Step 2).
8. **The build report is JSON only** (§5.13 says JSON/HTML).
9. **Corpus builds and their verification run on `ubuntu-latest` only**; `windows-latest` runs the fixture builds in `cargo test`.

## User gates

| Gate | Step | Decision asked for | Proposed default |
|---|---|---|---|
| **G1** | 2 | Which fontc to build M2 on. fontc 1.0.0 pins norad `^0.18.4`, whose quick-xml 0.38 two advisories cover. fontc 2.0.1 (2026-11-09) and 3.0.0 (2026-12-22) both use norad `^0.19.2` (quick-xml 0.42). norad 0.19 also changes the designspace types (`f32` → `f64`, new label types), which `tf-model` mirrors. | **Answered by the user on 2027-01-01: fontc `=3.0.0`**, upgraded as one unit with the fontations crates it uses (write-fonts `^0.56` and its read-fonts and skrifa) and norad `=0.19.2`; `tf_model::designspace` re-typed to `f64`. quick-xml 0.38 leaves the tree, so both `deny.toml` ignores go. fontc 3.0.0 has no GitHub release notes: Step 2 reads its `CHANGELOG`/commit history and stops and asks if a change needs a product decision. |
| **G2** | 3 | How fontc gets the document | A temporary project written from the model by `tf-io` into a `tempfile` folder: one UFO for a single-source font; a fresh designspace 4 file plus `masters/*.ufo` for a designspace font, written by norad from the model (not the kept bytes, which may hold v5 data fontc cannot read). Deleted after the compile. |
| **G3** | 2, 4 | What to do with sources fontc 3.0.0 cannot build | Blocking preflight findings for the Variable profile, for exactly what Step 2 records fontc 3.0.0 as refusing or panicking on, each with a message and a suggested fix. (fontc 1.0.0's list was discrete axes, instance locations in user coordinates, differing per-master features and avar2. Step 2 found for 3.0.0: discrete axes still panic, avar2 mappings are still ignored without a word, and feature code that differs in more than positions is refused; instance locations in user coordinates work.) Static builds from instances (Steps 5.1–5.2) do not depend on fontc's designspace support. |
| **G4** | 7.1 | The M2 export profiles | **Desktop:** a static TTF and a static OTF per output style. **Web:** a static WOFF2 (from the TTF) per output style. **Variable:** one variable TTF and its WOFF2 (designspace documents only). The output styles of a designspace document are its `<instances>`; with none, its masters that use their UFO's default layer (sparse layer masters are never output styles). "Proof" is deferred. Hinting is an option of Desktop and Web (off by default). |
| **G5** | 5.1, 5.2 | Instancer scope | The OpenType variation model over the masters (normalised locations, avar from the designspace `<map>`), per glyph over the masters that have it (sparse masters supported); outlines, widths, anchors and component transforms interpolate; kerning interpolates over the union of pairs (missing = 0); numeric font info interpolates; names come from the instance; designspace rules apply at the instance location by swapping glyphs. Incompatible masters refuse the glyph. Extrapolation outside the axis range is refused. |
| **G6** | 11 | What "fontspector critical checks pass" means, and how fontspector runs | fontspector `=1.9.3` as a CI tool (not a product dependency), from its release binary or a cached `cargo install --locked`. Profile `opentype`, run on every TTF and OTF of the corpus build (WOFF2 is checked with OTS). Every result whose status is FAIL or ERROR (or FATAL, if 1.9.3 has it) fails the job. Exceptions live in a reviewed file with one reason each; adding one needs the user's approval. |
| **G7** | 12 | Differential tests against fontmake: when and how strict | A CI job on `ubuntu-latest` with fontmake pinned in a hashed requirements file. It builds the same corpus sources with fontmake and compares (a) normalised `ttx` of `cmap`, `hmtx` advances, `head`/`hhea`/`OS/2` metrics, `name` IDs 1, 2, 4, 6 and the glyph order, and (b) rendered glyphs at 12, 24 and 96 ppem with an anti-aliased coverage difference ≤ 1% per glyph. Known differences live in a reviewed file. It runs on PRs that touch `crates/tf-compile`, `crates/tf-cff`, `crates/tf-build`, `crates/tf-ops` or `crates/tf-interp`, and on `main` (an ADR-0007 amendment records the path filter). |
| **G8** | 8 | Where the ttfautohint binary comes from | `cargo xtask tools fetch` downloads the official ttfautohint 1.8.4 Windows build, checks a pinned SHA-256, and unpacks it into a git-ignored cache folder (a 7z archive needs a decoder crate, which goes through G11). Linux CI uses the Ubuntu package and prints its version in the log. If no official Windows binary with a stable URL exists, the step stops and asks. |
| **G9** | 1, 11 | The export budgets (§10.4: 1,000-glyph static TTF < 2 s, OTF < 3 s, "regression alerts") | **(A)** A hard CI failure: a bench in `tf-build` runs the Desktop pipeline (preflight, prepare, compile) on InriaSans-Regular (591 glyphs) loaded as a `Font`, in the bench profile, and fails when the time per 1,000 glyphs reaches 2 s (TTF) or 3 s (OTF). **(B)** Alert only: the same bench prints the figures and a CI annotation, as §10.4's "regression alerts". Either way: if the first CI run is over budget, the step stops and asks; nobody raises a limit silently. |
| **G10** | 10 | The build command surface | `export.build { profile, destination, options, overwrite }` in the catalog: kind E, kind D with `overwrite` (as `doc.saveAs`); `options` include the shared feature folder. The engine runs it on the document actor and writes no journal record (saves append `Op::Base`/`Op::Saved`; a build changes nothing). Progress goes out as `EngineEvent::BuildProgress`, warnings as the existing `Event::Warning`. Cancellation goes through a side channel the actor reads during the build: `DocHandle::cancel_build()` sets a shared flag (a message would wait behind the build). `typefaced build <input> <out-dir> [--profile desktop|web|variable] [--hint] [--shared-features <dir>] [--force]`. |
| **G11** | 1, 2, 3, 7.2, 8, 11, 12 | Conditional licence gate: woofwoof (C++ through `cc`), brotli, `tempfile`, `sha2`, a 7z decoder and the CI tools (fontspector, fontmake, OTS) bring code that `cargo deny` has not seen | If `cargo deny check` fails, or a licence is outside Appendix B, stop and ask. ttfautohint is FTL (*Allowed with conditions*: credit in the documentation). CI-only tools that are not shipped are listed in the PR body with their licence. |

## Conventions (apply to every step)

**Branches and PRs**
- Branch name: `m2/<step>-<slug>`, e.g. `m2/03-compiler-port` or `m2/07.1-build-stages`. One PR per step, squash-merged.
- The PR title is a conventional commit: `feat:`, `fix:`, `docs:`, `test:`, `chore:`, `ci:`, `perf:` or `refactor:`.
- **No attribution trailers** (no `Co-Authored-By`, no "Generated with") in commits or PR bodies.
- PR body sections: Summary; How verified (commands plus results); ADRs touched; Follow-ups; New commands (for Step 13 to fold into `AGENTS.md`).

**Rust crates**
- Every new crate uses the template in `crates/CONTEXT.md` ("To add a crate"): workspace fields, `[lints] workspace = true`, `[package.metadata.typefaced] layer`. All four new crates are in the §4 module map, so R7 needs no new ADR for them.
- New crates and layers in M2:

  | Crate | Layer | Created in |
  |---|---|---|
  | `tf-interp` | domain | Step 5.1 |
  | `tf-qa` | application | Step 4 |
  | `tf-ops` | domain | Step 6 |
  | `tf-build` | application | Step 7.1 |

- Allowed edges (checked by `cargo xtask check-deps`):
  - `tf-interp` → `tf-model`; `tf-ops` → `tf-model`, `tf-geometry` (the `BooleanEngine` trait);
  - `tf-qa` → `tf-model`, `tf-commands`, `tf-interp` (the compatibility check);
  - `tf-build` → `tf-model`, `tf-commands` (error codes), `tf-ports`, `tf-qa`, `tf-interp`, `tf-ops`, `tf-geometry`;
  - `tf-engine` → `tf-qa` (Step 4), `tf-build` (Step 10);
  - `tf-compile` → `tf-cff`, `tf-io`, `tf-model`, `tf-ports` (adapter → adapter is allowed);
  - `tf-io` → `tf-ports` (the output sink, Step 7.2);
  - `tf-cli` → everything it wires (`tf-compile`, `tf-boolean`, `tf-io`).
  - Domain crates never depend on application or adapter crates: `tf-interp` and `tf-ops` return their own error enums; `tf-build` maps them to stable codes.
- **No I/O in application crates.** `tf-build` writes outputs and the report through an `OutputSink` port (Step 7.2), as M1 writes documents through `FontRepository`. Time comes in through an injected timer, as M1's `ExecCtx::at_ms`, so tests never read the clock.
- Every Rust file starts with a `//!` comment that says what it does.
- Library code returns `Result` with `thiserror` enums. Errors that reach a client carry a stable code (§10.1). New codes go into `tf_commands::ErrorCode` in the step that first returns them, with the error-code snapshot updated.
- **Panic strategy.** The release profile keeps `panic = "unwind"`, so `catch_unwind` around fontc works. Moving to `abort` would need a worker process for fontc; no M2 step changes the profile.
- **Temporary folders** come from the `tempfile` crate (removed on drop, also on error), never hand-made names.

**Dependencies**
- Shared versions live in `[workspace.dependencies]`; crates use `name = { workspace = true }`.
- Pin font crates with `=` versions. linesweeper is a changed copy in `vendor/linesweeper`, put in place by `[patch.crates-io]` (root `Cargo.toml`); `vendor` is excluded from the workspace and from coverage. fontc and the fontations crates move together (R1, ADR-0006); M2 upgrades them once, in Step 2 (fontc 3.0.0).
- Run `cargo deny check` in every step that adds a dependency. Gate G11 applies.
- Proposed new dependencies (versions as found on crates.io on 2026-10-21; the step re-checks):

  | Crate | Version | Licence | Used by | Step | Note |
  |---|---|---|---|---|---|
  | `fontc` | `=3.0.0` (from `=1.0.0`) | MIT OR Apache-2.0 | `tf-compile` | 2 | One unit with the next three rows (R1, G1) |
  | `write-fonts`, `read-fonts`, `skrifa` (dev) | the versions fontc 3.0.0 resolves (from `=0.52.0`, `=0.43.3`, `=0.46.2`) | MIT OR Apache-2.0 | `tf-compile`, `tf-cff` | 2 | |
  | `fea-rs` | fontc 3.0.0's version (from `=1.0.0`, direct since #37) | MIT OR Apache-2.0 | `tf-compile` | 2 | The include check must parse features as fontc does |
  | `norad` | `=0.19.2` (from `=0.18.4`) | MIT OR Apache-2.0 | `tf-io`, `tf-compile` | 2 | quick-xml 0.38 leaves the tree; `tf-io`'s own quick-xml is already 0.42 |
  | `tempfile` | 3 (re-check the lock) | MIT OR Apache-2.0 | `tf-compile` | 3 | Temporary projects and sidecar files |
  | `rayon` | 1 (already in `Cargo.lock`) | MIT OR Apache-2.0 | `tf-ops`, `tf-build` | 6 | Per-glyph parallelism; no async runtime |
  | `woofwoof` | `=1.0.2` | MIT OR Apache-2.0 | `tf-compile` | 8 | WOFF2 encode; builds C++ through `cc`, uses Rust `brotli` 7. Check whether it also decodes (the round-trip test needs a decoder) |
  | `sha2` | 0.10 (already used by `xtask`) | MIT OR Apache-2.0 | `tf-build` | 7.2 | Output digests in the report |

  CI-only tools (not shipped, not in `Cargo.lock`): fontspector `=1.9.3` (Apache-2.0; Step 11), opentype-sanitizer, fonttools and brotli (BSD-3-Clause, MIT, MIT; Step 11), fontmake (Apache-2.0; Step 12).
- No other dependency is added without a line in the PR body (name, version, licence, why). Copyleft or unknown → stop and ask.

**Clean-room rule**
- Never read, copy or paraphrase source code from GPL/AGPL/LGPL projects: Fontra, FontForge, Glyphr Studio, BirdFont, HT Letterspacer, potrace.
- Specifications, papers and permissively licensed projects are fine: fontc, fontations, norad, fontTools (MIT; its `varLib.models` and `varLib.instancer` may be read for Steps 5.1–5.2), ufoLib, ufo2ft, linesweeper, woofwoof, fontmake.

**Fact checks**
- The APIs of fontc, write-fonts, read-fonts, skrifa, norad, woofwoof, tempfile, and the CLIs of ttfautohint, fontspector (including `--profile` and its status names), fontmake, OTS and `ttx` change between versions. Read docs.rs, the crate source in `~/.cargo/registry/src/`, or `--help` for the pinned version. **Never guess signatures, feature names or CLI flags.**
- Facts this plan checked (re-check before you rely on them):
  - fontc 3.0.0 is the newest release (2026-12-22); its `ufo2fontir` requires `norad = "^0.19.2"`, and fontc and fontbe require `write-fonts = "^0.56.0"`. It has no GitHub release notes; fontc 2.0.1's are on GitHub.
  - fontc 1.0.0 reverses contours for `glyf` by default (`keep_direction` is false unless set; `fontc-1.0.0/src/args.rs`); re-check it in 3.0.0. Prepared outlines stay in the PostScript direction for both flavours.
  - norad 0.19.2's designspace types use `f64` and add label and axis-subset types; `tf_model::designspace` mirrors norad 0.18.4's `f32` fields (its module doc says so).
  - norad's designspace writer writes the minimum format version the document needs.
  - `tf_io::Repository::save_as(Format::Ufo, …)` reuses the document's only UFO session (also one a designspace names) or `UfoSession::default()`; `save_as(Format::Designspace, …)` accepts a document opened from a designspace or a package holding one, and writes the kept bytes unless the designspace changed (then norad, `mapping::designspace_to_norad`). Both return `Saved { session, warnings }`. Step 3 still needs a designspace writer without a session. `Repository::new` takes `(work_root, lock_folder, app_version)`. New port methods since M1: `FontRepository::resume`, `JournalStore::new_base_folder`.
  - `tf-compile` already runs a preflight before fontc (#37): `compile_to_ttf_with`/`compile_to_otf_with` take `CompileOptions { shared_features }` and fail with `CompileError::Preflight(Vec<Finding>)`; its include rule accepts only files inside the source's folder or the one shared folder the caller names. `tf-compile` → `tf-model` exists.
  - `save_ufo` refuses glyph or layer file names a load would refuse (`com0`, `lpt0`, `conin$`) with `E_SAVE_FAILED` (#38); `tf_io::check_name` is exported.
  - `tf-boolean` exports `Checked` (the reliability check around an engine) and `tf-geometry` has `BooleanError::Unreliable`: callers use `Checked<Linesweeper>`, never the bare engine. It costs about 0.09 ms per outline on top of 0.15 ms (ADR-0008 amendment).
  - `Font::warnings()` reports `DanglingComponent`, `ForbiddenCharacter` and `UnitsPerEm`; `tf_model::validate::check_designspace` checks designspace values (#36, `f32` today).
  - `tf_compile::SourceOutlines` implements `FromIterator<(String, BezPath)>`, the hook for building outlines from the model.
  - `cargo bench` uses `[profile.bench]` (`lto = false`, `codegen-units = 16`); `cargo test --release` uses `[profile.release]` (`lto = true`, `codegen-units = 1`), which is slow to link.
- **IPC integers are 32 bits or smaller** in every `tf-commands` type (ADR-0004).

**Tests**
- Product code is written test first: red → green → refactor.
- Corpus tests are `#[ignore]` and need `cargo xtask corpus fetch`. They do not count toward coverage, so every crate reaches its gate from fixture and synthetic tests alone.
- Tests write only into `std::env::temp_dir()`, never into the repository.
- `cargo xtask coverage` gates domain + application ≥ 90% and adapters ≥ 80% (M1 G2). Every PR body gives the own number of each crate it touches, from `cargo llvm-cov -p <crate> --summary-only`.
- Tests never call the network, the system clock, or a real ttfautohint unless marked `#[ignore]`; fake `FontCompiler`, `Woff2Codec`, `Hinter` and `OutputSink` implementations serve the pipeline tests.
- `unwrap_used` and `expect_used` are denied outside tests; benches return `Result`.

**Reviews before opening a PR**
- Run the `ecc:code-reviewer` and `ecc:rust-reviewer` agents.
- Run `ecc:security-reviewer` for Steps 2, 3, 7.2, 8, 10 and 11 (untrusted files, temp folders, an external process, output paths and overwrites, CI downloads).
- Fix every CRITICAL and HIGH finding.

**Generated files**
- `packages/bindings/src/index.ts` must not change in M2 (`git diff --exit-code packages/bindings`). The catalog is still not exported over IPC.
- The file map in the root `CONTEXT.md` is generated by `cargo xtask context update`.
- insta snapshots: review them before you commit.

**Shared files**
- `.github/workflows/ci.yml`: Steps 8 (the ttfautohint package on Linux), 11 and 12 edit it. Nobody else. Since #32 the `gates` job also runs `cargo clippy --workspace --exclude typefaced-desktop` and `cargo test -p tf-cli` on Linux.
- `AGENTS.md`: only Step 13, with the user's approval.
- `deny.toml`: Steps 2 and 8 only.
- ADRs: a step adds a dated *Amendment* section; it never rewrites the decision.

**Secrets**
- Agents never read, type, print or log API keys. M2's only network code is the corpus and tool downloads in `xtask` and CI.

**Merge protocol**
Rebase onto `main`. Then, if there are conflicts:
- `Cargo.lock`: `git checkout origin/main -- Cargo.lock && cargo check --workspace`, then `git add`.
- Root `Cargo.toml` `[workspace.dependencies]`: keep both sides' entries, sorted by name.
- Root `CONTEXT.md` file map: take `main`'s version, then run `cargo xtask context update`.
- Other `CONTEXT.md` tables: keep both sides' rows.
- Status table and change log: keep both rows' updates.
- `.github/workflows/ci.yml`: keep both sides' steps and jobs.
- `tf_commands::ErrorCode`, `tf-ports/src/lib.rs` exports and insta `.snap` files: keep both sides, then regenerate snapshots with `INSTA_UPDATE=always cargo test -p tf-commands` and review.
- Anything else: resolve by hand and re-run the invariants.

## Invariants (after every step; CI enforces them)

Run them in this order: the desktop crate embeds `apps/desktop/dist`, so the frontend must be built before any cargo command.

```bash
pnpm install --frozen-lockfile
wasm-pack build crates/tf-wasm --target web --out-dir ../../packages/geometry-wasm/pkg -- --locked
pnpm --filter @typefaced/desktop build
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy -p typefaced-desktop --all-targets --features bench --locked -- -D warnings
cargo clippy --workspace --exclude typefaced-desktop --all-targets --locked -- -D warnings   # as the Linux `gates` job (process code differs per platform)
cargo test --workspace --locked
git diff --exit-code packages/bindings                           # unchanged in M2
pnpm lint && pnpm typecheck && pnpm test:ci
cargo xtask check-deps && cargo deny check && cargo xtask licenses-npm && cargo xtask coverage
cargo xtask context check
cargo bench -p tf-model --locked                                 # glyph-table budget
cargo bench -p tf-engine --bench commit --locked                 # commit gate (M1 G6)
cargo bench -p tf-engine --bench memory --locked                 # memory budget
! git grep -nE 'sk-(ant|or)-[A-Za-z0-9_-]{16,}'                  # no API keys committed
git status --porcelain                                           # empty: tests don't write into the repo
```

## Definition of done (every step)

1. All tasks are done, and the step's verification commands pass locally. Paste their output into the PR.
2. The invariants pass, and the PR's CI is green.
3. The reviewer agents have run, and every CRITICAL or HIGH finding is fixed.
4. Every new or changed file is in its folder's `CONTEXT.md`; `cargo xtask context check` passes.
5. The step's status row says `DONE (#PR)`.
6. The user has merged the PR, or has explicitly asked you to merge it.

---

## Step 1 — Export baseline: timing harness, a shared-feature variable family, release-build timing

| | |
|---|---|
| Depends on | — |
| Parallel with | 2, 9 |
| Tier | default |
| Effort | 1 d |
| Installs | nothing |
| Gates | G9, G11 |
| Branch | `m2/01-baseline` |
| PR title | `chore: export timing baseline and a shared-feature variable family` |

**Context brief.**
- **Budgets (§10.4).** A 1,000-glyph static TTF in < 2 s and an OTF in < 3 s. Measured so far only by the spikes, on a loaded machine: about 1.7 s per 1,000 glyphs (Spike 1, fat LTO, saturated) and 420 ms for 591 glyphs (Spike 2, LTO off). ADR-0006 asks for a re-timing on an idle machine before CI sets the budget.
- **This step's bench is a diagnostic** of the compiler alone (path API, bench profile). The gated bench measures the whole Desktop pipeline and lives in `tf-build` (Step 11, G9).
- **Corpus gap (M0 carry-over).** The corpus has no variable family whose masters share one `features.fea`. Steps 3, 5.1, 5.2, 7.2, 11 and 12 use one.
- **The corpus manifest** is `tests/corpus/manifest.toml` (pinned archives with SHA-256, fetched by `cargo xtask corpus fetch`). OFL fonts are allowed as test assets (Appendix B). The corpus is downloaded, never committed.
- **Release build time.** A cold release build took 42 min 54 s in M0, 25 min of it the fat-LTO link. The M0 exit asked to consider `lto = "thin"` for local builds.

**Tasks.**
1. Find a permissively licensed (OFL-1.1) variable family whose designspace is version 4, whose masters share one `features.fea` (or have none) and whose includes pass the include rule with no shared folder, with at least two masters, one axis and at least one `<instance>`. Check that fontc 1.0.0 builds it (`cargo run --release -p tf-compile --example compile`). Add it to `tests/corpus/manifest.toml` with its SHA-256, and to `tests/corpus/SOURCES.md` with its licence. Name the candidates you rejected and why in the PR.
2. Add the bench `crates/tf-compile/benches/export.rs` (`harness = false`, the M1 bench pattern): compile InriaSans-Regular to TTF and to OTF, 10 runs each after one warm-up, print p50/p95 and the time per 1,000 glyphs. Without the corpus it prints a skip message and exits 0. No gate.
3. Run it on an idle machine (no other builds; the PR states the machine) and record the numbers in the PR and in `crates/tf-compile/CONTEXT.md`'s bench row.
4. Time a cold `cargo build --release -p tf-cli` with the current profile and with `lto = "thin"` (a temporary edit, not committed). If thin LTO at least halves the time, add a `[profile.release-local]` that inherits `release` with `lto = "thin"` and document it in the PR's *New commands*; otherwise record the two times and change nothing.
5. Source Sans 3: its upright feature files include 5 files that lie above the designspace folder, next to the italic family, so since #37 it is refused (`tf-compile/tests/corpus.rs`, `the_variable_family_is_refused_for_the_feature_files_it_lacks`). Extend the manifest with those shared files (pinned, SHA-256) so Steps 5.2, 11 and 12 can build it with `shared_features`; if the upstream archive cannot give them separately, say so and drop Source Sans from those build lists.
6. Check upstream: `cargo info fontc` and `gh pr view 2070 -R googlefonts/fontc`; record both in the PR.

**Verification.**
```bash
cargo xtask corpus fetch && cargo xtask corpus verify
cargo run --release -p tf-compile --example compile -- tests/corpus/.cache/<family>/<file>.designspace target/new-family.ttf   # optional third argument: the shared feature folder
cargo bench -p tf-compile --bench export --locked
```

**Exit criteria.**
- The new variable family is in the manifest, verified, and builds unchanged with the pinned fontc (1.0.0 before Step 2 merges, 3.0.0 after).
- Idle-machine TTF and OTF times per 1,000 glyphs are recorded.
- The thin-LTO decision is recorded with both timings.

**Rollback.** Revert the PR.

---

## Step 2 — fontc 3.0.0, fontations and norad 0.19.2 as one upgrade

| | |
|---|---|
| Depends on | — |
| Parallel with | 1, 9 (9 rebases onto this step's `tf-cff` read-fonts bump) |
| Tier | **strongest** |
| Effort | 3 d |
| Installs | nothing |
| Gates | G1 (answered: fontc `=3.0.0`), G11 |
| Branch | `m2/02-fontc-3` |
| PR title | `chore: fontc 3.0.0, fontations and norad 0.19.2` |

**Context brief.**
- **Why (R1, R16, G1).** fontc 1.0.0 pins norad `^0.18.4`, whose quick-xml 0.38 two advisories (RUSTSEC-2026-0194, RUSTSEC-2026-0195) cover; `deny.toml` ignores them. fontc 3.0.0 (2026-12-22) uses norad `^0.19.2` (quick-xml 0.42) and write-fonts `^0.56`. ADR-0006 and R1: fontc and the fontations crates move together, pinned with `=`.
- **What moves, all in this PR:** `fontc` `=1.0.0` → `=3.0.0`; `write-fonts`, `read-fonts`, `skrifa` and `fea-rs` to the exact versions fontc 3.0.0's tree resolves (`cargo tree -p tf-compile`); `norad` `=0.18.4` → `=0.19.2` in the workspace; `tf-cff`'s `read-fonts` to the same version. No other crate changes version.
- **Two major fontc versions of API changes.** fontc 2.0's notes (GitHub release `fontc-v2.0.1`) say the library APIs changed; fontc 3.0.0 has no GitHub release notes. Read its `CHANGELOG` or the commits between `fontc-v2.0.1` and the 3.0.0 crate, and list every change that touches `tf-compile` in the PR.
- **Behaviour fontc 2.0 changed that the plan depends on (re-check for 3.0.0):** masters whose `features.fea` differ are compiled per master and merged into variable GPOS when compatible (`NonIdenticalFea` only for unmergeable ones); designspace instance locations in user coordinates are supported; instances outside the axis ranges are skipped; avar2 is built. `tf-compile/tests/designspace_v5.rs` pins fontc's behaviour per designspace 5 feature and is meant to fail after an upgrade: update each expectation and record the new behaviour in the PR; the G3 preflight list (Step 4) is taken from that record.
- **The model changes too.** norad 0.19's designspace types use `f64` and add label and axis-subset types. `tf_model::designspace` mirrors norad 0.18.4's `f32` types field for field so that the round trip is exact. Re-type it to `f64` (update its module doc) and decide, per new norad type, whether the model mirrors it now or the mapping ignores it; list each decision in the PR. The kept designspace bytes (M1 deviation 19) are unaffected.
- **What must not change:** the G1 round trip of M1 (77 of 80 UFOs, 34 of 39 designspaces; the accepted (d) loss list), the fixture and corpus compile tests of `tf-compile` (OTF outline equality included), and `tf-cff`'s read-back tests. G1 compares `tf-io`'s output with norad's own save of the same norad version, so (a) holds by construction; (b), (c) and the (d) list must not get worse.

**Tasks.**
1. Read the changelogs (norad 0.19.0–0.19.2; fontc 2.0 and 3.0; write-fonts, read-fonts and skrifa from the pinned versions to fontc 3.0.0's) and list what touches `tf-model/src/designspace.rs`, `tf-io/src/mapping.rs`, `ufo.rs`, `designspace.rs`, `tf-compile` and `tf-cff`.
2. Move the versions; re-type the model's designspace and `tf_model::validate::check_designspace` (#36, `Option<f32>`); fix the build and the tests (including the `tf-model` generators, the sandbox merge of designspaces, `designspace_v5.rs` and the `discrete-axis` panic test, whose outcome may change).
3. Run the whole test suite and the ignored corpus tests: `cargo test -p tf-io --release -- --ignored --nocapture`, `cargo test -p tf-compile -- --ignored`. Compare the G1 counts and the (d) loss report with the M1 exit report line by line; any new loss kind needs the user's approval before the PR is opened. Check whether Source Sans 3's variable build now succeeds with its per-master features, and record it.
4. `cargo tree -i quick-xml` shows 0.42 (from norad, `plist` and `tf-io`) and no norad 0.18; 0.41 may remain under `glyphs-reader`: say which. Remove the two ignores from `deny.toml` and fix the comment on the workspace `quick-xml` entry ("norad still has 0.38"). `tf-io`'s XML nesting check stays; its rule against a `DOCTYPE` with declarations exists only because 0.38 and 0.42 end one at different places (`tf-io/src/limits.rs`): keep or drop it, and fix its comment.
4b. Move `fea-rs` (a direct `tf-compile` dependency since #37) to fontc 3.0.0's version and re-run `tf-compile/tests/preflight.rs`.
4c. Re-check each #37 rule against fontc 3.0.0 (ADR-0006's 2027-01-01 amendment: fontc 1.0.0 ends the process on component loops, clamps numbers, follows any include) and update the rules, their tests and ADR-0006. #37's 162-of-165 byte-identical corpus baseline cannot be compared across the upgrade: record a new one.
5. Re-run Step 1's bench (if merged) and record the TTF/OTF times against fontc 1.0.0.
6. Add an *Amendment (M2 Step 2)* to ADR-0006 (fontc 3.0.0; what it now builds that 1.0.0 did not) and to ADR-0005 (the model's designspace in `f64`).

**Verification.**
```bash
cargo test --workspace --locked
cargo test -p tf-io --release --locked -- --ignored --nocapture
cargo test -p tf-compile --locked -- --ignored
cargo llvm-cov -p tf-model --summary-only && cargo llvm-cov -p tf-io --summary-only
cargo tree -i quick-xml --locked
cargo deny check
```

**Exit criteria.**
- fontc 3.0.0, its fontations crates and norad 0.19.2 are the only versions in the tree; the quick-xml ignores are gone and `cargo deny check` passes.
- G1 corpus counts and the (d) loss report are unchanged (or the user approved each new item); every `tf-compile` and `tf-cff` test passes.
- The PR records what fontc 3.0.0 still refuses or panics on (the input for G3 and Step 4).

**Rollback.** Revert the PR (back to fontc 1.0.0 and norad 0.18.4).

---

## Step 3 — `FontCompiler` port: compile from the engine's `Font`

| | |
|---|---|
| Depends on | 1, 2, 4 |
| Parallel with | 5.2 |
| Tier | **strongest** |
| Effort | 2.5 d |
| Installs | nothing |
| Gates | G2, G3, G11 |
| Branch | `m2/03-compiler-port` |
| PR title | `feat(tf-compile): FontCompiler port over the engine's model` |

**Context brief.**
- **Today.** `tf-compile` takes paths only: `compile_to_ttf(&Path)` for a `.ufo` or `.designspace`, `compile_to_otf(&Path)` for a `.ufo`, `ttf_to_otf(&[u8], &SourceOutlines)`. `SourceOutlines::from_ufo` reads the default layer with norad, decomposes components and applies fontc's production-name rule, and refuses a duplicate production name where fontc adds `.N`. Nothing in the engine reaches the compiler, and `CompileError` has no stable codes.
- **The port (§5.10, ADR-0006).** Add to `tf-ports`:
  - `trait FontCompiler: Send + Sync`;
  - `fn compile_ttf(&self, font: &Font) -> Result<Vec<u8>, PortError>`: a static TTF of a single-source font, or a variable TTF of a font with a designspace;
  - `fn compile_otf(&self, font: &Font) -> Result<Vec<u8>, PortError>`: a static CFF OTF of a single-source font;
  - `fn version(&self) -> String` (the build report records it).
  - `CompileRequest { source_folder, shared_features }`: the folder the document was loaded from (for feature includes) and the optional shared feature folder (#37). Add other options only when a later step needs them.
- **How fontc gets the font (G2, G3).** `tf-compile` writes a temporary project with `tf-io` into a `tempfile` folder:
  - a single-source font: one UFO through `tf_io::save_ufo` with `UfoSession::default()` (it refuses reserved file names, #38: surface that as a compile error);
  - a designspace font: a **fresh** designspace 4 file plus `masters/<name>.ufo`, written by norad from the model through a new `tf-io` function. Not the kept bytes (M1 deviation 19). Each master keeps its own `features.fea` (fontc 3.0.0 merges them).
  - **Feature includes.** Included files are not in the model (inside a UFO they live in the session as unlisted files). The adapter runs the #37 include rule against `source_folder` and `shared_features`, then copies each file it allowed into the temporary project at the same relative place (or inlines it), so fontc reads exactly what was checked. The include rule stays in the adapter: it reads files, and `tf-qa` does no I/O.
  - **One set of rules.** The component and number rules of #37 move to `tf-qa` in Step 4; the adapter's preflight (path API included) calls them, so they are never written twice. `tf_compile::Finding` gives way to `tf_qa::Finding`.
- **OTF outlines from the model.** Build `SourceOutlines` from the model's default layer (components decomposed with their transforms; mirrored ones reversed), keyed by fontc's production names **including its `.N` rule for duplicates** (read fontc's naming code for the pinned version), through the existing `FromIterator`.
- **Panics and codes.** Keep `catch_unwind` (see *Conventions*, panic strategy). Add `E_COMPILE_FAILED` (fontc refused the source), `E_COMPILER_PANICKED` and `E_PREFLIGHT_FAILED` (moved here from Step 7.1) to `tf_commands::ErrorCode`; an include finding is `E_PATH_OUTSIDE_PROJECT`. `CompileError::code()` maps every variant, `Preflight` included (`#[non_exhaustive]`). `PortError` carries a code and text, so preflight findings cross the port as one line each in the message; `tf-build` runs `tf-qa` itself before compiling (Step 7.1), so only include findings come back through the port.

**Tasks.**
1. Tests first:
   - `tests/fixtures/min.ufo` loaded with `tf_io::load_ufo` and compiled through the port gives the same TTF tables as `compile_to_ttf(path)` on the fixture (compare every table; say in the PR whether fontc's output is byte-for-byte deterministic);
   - the OTF from the model has the same CFF outlines as the OTF from the path (skrifa outline comparison, as in `tests/otf.rs`);
   - a designspace font (two masters of the fixture, as in `tf-io/tests/designspace.rs`) compiles to a variable TTF with an `fvar` axis; masters with different but mergeable `features.fea` compile;
   - `tf-compile/tests/data/discrete-axis.designspace` fails with `E_COMPILER_PANICKED`; an unsupported source fails with `E_COMPILE_FAILED`;
   - the temp folder is gone after success and after each error;
   - a multi-source font refused by `compile_otf` with a stable code;
   - a font with two glyphs whose production names collide builds an OTF with fontc's `.N` names;
   - a UFO with `include(features/kern.fea)` compiles from the model; `fontc-testdata/fea_include_resolve` compiles with `shared_features`; an include outside both folders fails with `E_PATH_OUTSIDE_PROJECT`;
   - a glyph named `com0` fails with a stable code (the temporary UFO cannot be written, #38).
2. Add the port and the fresh designspace writer (`tf-io`, with a round-trip test: written, then loaded again with `load_designspace`, equal model apart from the features).
3. Implement `tf_compile::Compiler` (the adapter) and the stable codes.
4. Re-run the ignored corpus tests of `tf-compile` through the port for InriaSans (6 styles) and Step 1's family; record the time against Step 1's baseline: writing the temporary project must not add more than 20% (report the figure; if it does, say why and propose the `Source`-trait route as a follow-up).

**Verification.**
```bash
cargo test -p tf-ports -p tf-io -p tf-compile --locked
cargo test -p tf-compile --locked -- --ignored
cargo xtask check-deps && cargo deny check && cargo xtask coverage
```

**Exit criteria.**
- The engine's `Font` compiles to static TTF, variable TTF and static OTF through `FontCompiler`, matching the path API on the fixture.
- Every compile error reaches the port with a stable code; temp folders never leak.

**Rollback.** Revert the PR; the path API is unchanged.

---

## Step 4 — `tf-qa`: build preflight and `qa.run`

| | |
|---|---|
| Depends on | 2, 5.1 |
| Parallel with | 5.2 |
| Tier | **strongest** |
| Effort | 1.5 d |
| Installs | nothing |
| Gates | G3 |
| Branch | `m2/04-preflight` |
| PR title | `feat(tf-qa): build preflight and qa.run` |

**Context brief.**
- **§5.15** sketches a rules engine: `trait Check { id, severity, applies_to, run(&DocState) -> Vec<Finding> }`; a `Finding` may carry a fix `Command`. Profiles are composites of checks; a registry finds checks by id.
- **§5.13 stage 2** (preflight) lists what a build checks first, and stops at the first *blocking* finding: `.notdef` and space present, duplicate code points, open contours, incompatible masters, invalid names, vertical metrics that clip. Each failure suggests a fix.
- **Master compatibility has one implementation:** `tf_interp::check_compatibility` (Step 5.1, §5.4). The preflight calls it, so the preflight and the instancer never disagree.
- **G3:** blocking for the Variable profile: what Step 2 recorded that fontc 3.0.0 refuses or panics on.
- **Catalog.** Appendix A lists `qa.run(profile)` as a query. Add it now (kind Q) with a `Finding` DTO; `qa.fix` and `query.qaFindings` are out of scope.
- `tf-qa` is an application crate: it reads `tf-model`, calls `tf-interp`, and refers to `tf-commands` types for fixes. It does no I/O.

**Tasks.**
1. Tests first, one per check with a passing and a failing font built in the test (the `tf-model` `testing` generators help), and a profile test (which checks run for Desktop, Web and Variable).
2. Create `crates/tf-qa`: `Check`, `Severity` (`Blocking`, `Warning`, `Info`), `Finding { check, severity, glyph: Option<GlyphId>, message, fix: Option<Command> }`, a registry, and the build profiles (`Desktop`, `Web`, `Variable`; their ids match G4).
3. Checks: `.notdef` present (Info when fontc will make one up), space present, duplicate code points per source, open contours (Warning for TTF, Blocking for OTF), master compatibility through `tf-interp` (Blocking for Variable and for instancing), the model's own warnings from `Font::warnings()` (dangling components Blocking; forbidden characters and units per em as they are), glyph names that are not valid production names (Warning; the rule fontc applies), glyph and layer names that `tf_io::check_name` logic would refuse as file names (Blocking: the temporary UFO cannot be written, #38; reimplement the rule in `tf-qa`, which cannot call an adapter), vertical metrics that clip glyph extents (Warning), and the G3 checks.
3b. Move the #37 rules out of `tf-compile/src/preflight.rs` into `tf-qa` (Blocking): **components** — loops across all masters, depth 64, at most 1,000,000 points and components when written out, base glyphs in the default master; **numbers** — coordinates, offsets, anchors, kerning and metrics within ±32,767, advances and winAscent/winDescent within 0..65,535, units per em 16..16,384, panose, gasp and bit numbers, an outline at most 32,767 wide or high. `tf-compile`'s preflight calls them (adapter → application is allowed) and keeps only the include rule; `tf-compile/tests/preflight.rs` keeps passing.
4. Add `qa.run { profile }` to the catalog (registry, schema snapshot, kind Q) and its engine query reading a snapshot (`tf-engine/src/query.rs`).
5. Coverage ≥ 90% for `tf-qa`.

**Verification.**
```bash
cargo test -p tf-qa -p tf-commands -p tf-engine --locked
INSTA_UPDATE=no cargo test -p tf-commands --locked
cargo llvm-cov -p tf-qa --summary-only
```

**Exit criteria.**
- Every §5.13 preflight item and every G3 case has a check with tests.
- `qa.run` is in the catalog and returns findings from a snapshot.

**Rollback.** Revert the PR.

---

## Step 5.1 — `tf-interp`: variation model, glyph instancing, compatibility

| | |
|---|---|
| Depends on | 1 |
| Parallel with | 6, 8 |
| Tier | **strongest** |
| Effort | 1.5 d |
| Installs | nothing |
| Gates | G5 |
| Branch | `m2/05.1-variation-model` |
| PR title | `feat(tf-interp): variation model and glyph instancing` |

**Context brief.**
- **Why.** fontc builds variable fonts only. Static TTF/OTF of a family (the Desktop and Web profiles of a designspace document) need one single-source font per output style (§5.13 stage 4). The OTF transplant also needs single-source outlines.
- **The model (G5).** The OpenType variation model: axis user values → design values through the designspace `<map>` (avar), normalised to −1…1 around the default; one region per master; per-glyph models over the masters that contain the glyph (sparse masters); scalars per region; deltas from the default master. Spec: the OpenType *Font Variations Overview*; fontTools `varLib.models` (MIT) may be read.
- **This part:** glyph data only — point coordinates (on- and off-curve), advance widths, anchors, component transforms — plus `check_compatibility(font) -> Vec<Incompatibility>` (point count, contour count and point types per contour, component bases, anchor names), which Step 4 calls.
- **Errors:** `InterpError` variants (`Incompatible { glyph, reason }`, `OutOfRange { axis }`), no `tf-commands` dependency: `tf-interp` is a domain crate. `tf-build` maps them to stable codes (Step 7.1).

**Tasks.**
1. Tests first:
   - a proptest: instancing at each master's location gives that master's glyph data exactly (for compatible generated fonts);
   - linearity: halfway between two masters gives the midpoint;
   - an avar map moves the instance as expected (hand-computed case);
   - a three-master axis (min, default, max) and a two-axis case with an off-corner master, checked against values computed with the spec's formulas in the test;
   - a sparse glyph (missing in one master) interpolates over the masters that have it;
   - incompatible glyphs and out-of-range locations fail with their variants; `check_compatibility` lists each incompatibility.
2. Create `crates/tf-interp`: `VariationModel`, `check_compatibility`, and `instance_glyphs(font, location) -> Result<…>` over the glyph table.
3. Coverage ≥ 90% for `tf-interp`.

**Verification.**
```bash
cargo test -p tf-interp --locked
cargo llvm-cov -p tf-interp --summary-only
cargo xtask check-deps
```

**Exit criteria.**
- The master-location property holds; each G5 glyph item is tested; `check_compatibility` is public.

**Rollback.** Revert the PR.

---

## Step 5.2 — `tf-interp`: kerning, font info, rules, names; corpus check

| | |
|---|---|
| Depends on | 5.1 |
| Parallel with | 3, 4 |
| Tier | **strongest** |
| Effort | 1 d |
| Installs | nothing |
| Gates | G5 |
| Branch | `m2/05.2-instances` |
| PR title | `feat(tf-interp): instance a designspace into a static source` |

**Context brief.**
- **The rest of G5:** kerning over the union of pairs (a missing pair counts as 0; groups from the default source); numeric font-info fields (ascender, descender, x-height, cap height, italic angle, underline, OS/2 metrics); names (family, style, PostScript name) from the instance element; designspace rules: at the instance location, glyphs named by a `<sub>` whose conditions hold take the outlines of their substitute.
- **Result:** `instance(font: &Font, location: &Location, names: &InstanceNames) -> Result<Font, InterpError>` returns a single-source `Font` with the default source's features and lib.

**Tasks.**
1. Tests first: kerning with a pair missing in one master; font-info interpolation; a rule swaps a glyph only inside its condition range; names from the instance.
2. Implement `instance`.
3. A corpus test (ignored): every `<instance>` of the Source Sans 3 designspace and of Step 1's family instantiates without error; spot-check three glyphs of one instance against fontTools `varLib.instancer` output recorded in the test data (generated once by a script committed with the PR, not run in CI).
4. Coverage ≥ 90% for `tf-interp`.

**Verification.**
```bash
cargo test -p tf-interp --locked
cargo test -p tf-interp --locked -- --ignored
cargo llvm-cov -p tf-interp --summary-only
```

**Exit criteria.**
- Every G5 item is implemented and tested; the corpus instances build, and the spot checks match fontTools within 1 unit after rounding.

**Rollback.** Revert the PR.

---

## Step 6 — `tf-ops`: decompose, remove overlaps, round, direction

| | |
|---|---|
| Depends on | — |
| Parallel with | 5.1, 8 |
| Tier | default |
| Effort | 1.5 d |
| Installs | nothing |
| Gates | — |
| Branch | `m2/06-ops` |
| PR title | `feat(tf-ops): pure glyph operations for export preparation` |

**Context brief.**
- **§5.13 stage 3** prepares the source before compiling: a component policy, overlap removal for static targets through the `BooleanEngine` trait (linesweeper adapter `tf-boolean`, ADR-0008; parallel per glyph), rounding to integer coordinates, contour direction.
- **Component policy:** `Keep`; `DecomposeNested` (components of components); `DecomposeMixed` (glyphs with both contours and components); `DecomposeAll` (the CFF flavour: no `seac`, ADR-0007). Before overlap removal, a glyph whose components overlap each other or its contours is decomposed, because overlap removal works on contours only.
- **Direction.** fontc 1.0.0 reverses contours for `glyf` by default (re-check in 3.0.0), so prepared outlines stay in the PostScript direction (outer contours counter-clockwise) for both flavours. `set_direction(PostScript)` runs only after overlap removal, whose output direction linesweeper defines.
- `tf-ops` is a domain crate: functions from `Font`/`GlyphLayer` to new values, generic over `BooleanEngine` (from `tf-geometry`). `rayon` parallelises per glyph. Errors are its own enum.

**Tasks.**
1. Tests first: decomposition with nested, scaled and mirrored components (mirrored contours reversed); each policy; a component cycle refused; overlapping components decomposed before overlap removal; overlap removal on the `tf-boolean` fixtures through a fake and through the real engine, always `Checked<Linesweeper>` (dev-dependency); `BooleanError::Unreliable` passes through with the glyph name; rounding keeps point types; direction of each contour after `set_direction`; per-glyph parallelism gives the same result as serial.
2. Create `crates/tf-ops`: `decompose(font, policy)`, `remove_overlaps(font, engine)`, `round(font)`, `set_direction(font, Direction)`; each returns a new `Font` and the list of glyphs it changed.
3. Coverage ≥ 90% for `tf-ops`.

**Verification.**
```bash
cargo test -p tf-ops --locked
cargo llvm-cov -p tf-ops --summary-only
cargo xtask check-deps
```

**Exit criteria.**
- The operations are pure, tested and parallel per glyph; the direction rule is in the crate docs.

**Rollback.** Revert the PR.

---

## Step 7.1 — `tf-build`: plan, profiles and stages

| | |
|---|---|
| Depends on | 3, 4, 5.2, 6, 8 |
| Parallel with | — |
| Tier | **strongest** |
| Effort | 1.5 d |
| Installs | nothing |
| Gates | G3, G4, G10 |
| Branch | `m2/07.1-build-stages` |
| PR title | `feat(tf-build): export plan, profiles and pipeline stages` |

**Context brief.**
- **§5.13** (patterns): pipes & filters; an `ExportProfile` strategy; `ExportRequest::builder()…validate()` → `ExportPlan<Validated>` (typestate: only a validated plan runs); the preflight stops at the first blocking finding; every stage runs prepare → run → verify; adapters behind ports.
- **The stages:** snapshot (a `Font` value) → preflight (`tf-qa`, the profile's checks) → output styles (G4: instances through `tf-interp`, masters on their default layer, or the variable font) → prepare (`tf-ops`: `DecomposeAll` for OTF, overlap removal and rounding for static targets, then direction) → compile (`FontCompiler`) → optional hinting (`Hinter`, static TTF only) → WOFF2 (`Woff2Codec`, Web and Variable) → outputs in memory.
- **Progress and cancel (G10):** a progress callback (`stage`, `done`, `total`) and a cancel flag (`Arc<AtomicBool>`) checked between stages and between glyphs; `E_EXPORT_CANCELLED`.
- **Codes:** add `E_EXPORT_CANCELLED`, `E_INCOMPATIBLE_MASTERS` and `E_LOCATION_OUT_OF_RANGE` to `ErrorCode` (`E_PREFLIGHT_FAILED` comes from Step 3); map `tf-interp` and `tf-ops` errors to them. `BooleanError::Unreliable` from overlap removal becomes a Blocking finding that names the glyph (the user must see it, M1 fixes).
- `tf-build` is an application crate. It depends on ports, not on adapters, and does no I/O: tests use fakes.

**Tasks.**
1. Tests first (fake `FontCompiler`, `Hinter` and `Woff2Codec` that record calls): each profile produces the G4 outputs for a single-source font and for a designspace with and without `<instances>` (and never for a sparse layer master); a blocking finding stops the build before any compile and returns all findings; cancel between stages and mid-glyph; the typestate refuses an unvalidated plan (a `compile_fail` doc test).
2. Create `crates/tf-build`: `ExportProfile`, `ExportRequest`, `ExportPlan<S>`, `Build` (returns the outputs in memory and the findings), `Progress`, `CancelFlag`.
3. Coverage ≥ 90% for `tf-build`.

**Verification.**
```bash
cargo test -p tf-build --locked
cargo llvm-cov -p tf-build --summary-only
cargo xtask check-deps
```

**Exit criteria.**
- The three profiles produce the right outputs with fakes; a blocking finding never reaches the compiler; cancel works between stages and glyphs.

**Rollback.** Revert the PR.

---

## Step 7.2 — `tf-build`: output sink, build report, real-adapter test

| | |
|---|---|
| Depends on | 7.1 |
| Parallel with | — |
| Tier | **strongest** |
| Effort | 1.5 d |
| Installs | nothing |
| Gates | G4, G11 |
| Branch | `m2/07.2-build-report` |
| PR title | `feat(tf-build): output sink and build report` |

**Context brief.**
- **Writing through a port (§4.2).** Add `OutputSink { fn write(&self, name: &str, bytes: &[u8], overwrite: bool) -> Result<(), PortError> }` to `tf-ports`; implement it in `tf-io` on its crate-private atomic writer (`atomic.rs`: `AtomicFile::create` with `create_new` and unique names, `sync`, `commit`; `write_file`, `sync_folder`), not a new one; plain file names only (`tf_io::check_name`), never through a link; `E_TARGET_EXISTS` without `overwrite`.
- **Names:** `<PostScriptName>.{ttf,otf,woff2}`; Variable: `<Family>[<axis tags>].ttf` and `.woff2`.
- **The build report** `build-report.json`: the profile and options, every finding, every output (name, size, SHA-256), per-stage timings from an injected timer, the tool versions (`FontCompiler::version`, `Hinter::version`) and the document's revision. Written last, through the same sink.
- **Licence fields.** §5.13 stage 10 writes licence and copyright into name IDs 0, 13 and 14 from the font info: check that fontc does this from `fontinfo.plist` (`copyright`, `openTypeNameLicense`, `openTypeNameLicenseURL`), and test it in the integration test.

**Tasks.**
1. Tests first: the sink (atomic write, overwrite, refused names, a planted link); the report has every field (fake timer); an integration test in `tf-build/tests/` with the real `tf-compile` adapter (dev-dependency) builds `tests/fixtures/min.ufo` with Desktop and Web, and a two-master designspace with Variable, and checks every output with read-fonts and name IDs 0, 13 and 14.
2. Add the port and the `tf-io` sink; connect them in `Build`; write the report.
3. Coverage ≥ 90% for `tf-build`, ≥ 80% for `tf-io`.

**Verification.**
```bash
cargo test -p tf-ports -p tf-io -p tf-build --locked
cargo llvm-cov -p tf-build --summary-only
cargo deny check
```

**Exit criteria.**
- Real builds of the fixture and a two-master designspace pass read-fonts; outputs are written atomically; the report is complete.

**Rollback.** Revert the PR.

---

## Step 8 — WOFF2 and the ttfautohint sidecar

| | |
|---|---|
| Depends on | — |
| Parallel with | 5.1, 6 |
| Tier | default |
| Effort | 1.5 d |
| Installs | woofwoof (crate); ttfautohint 1.8.4 through `cargo xtask tools fetch` (G8) |
| Gates | G8, G11 |
| Branch | `m2/08-woff2-hinting` |
| PR title | `feat(tf-compile): WOFF2 and the ttfautohint sidecar` |

**Context brief.**
- **Ports (§5.10):** `Woff2Codec { fn encode(&self, sfnt: &[u8]) -> Result<Vec<u8>, PortError> }` and `Hinter { fn hint_ttf(&self, ttf: &[u8], options: &HintOptions) -> Result<Vec<u8>, PortError>; fn version(&self) -> String }` in `tf-ports`.
- **WOFF2:** `woofwoof =1.0.2` (MIT OR Apache-2.0; C++ through `cc`, Rust `brotli`). Check that it builds on `windows-latest` and `ubuntu-latest`, and whether it decodes (else decode in the test with fontTools in CI only, and say so).
- **ttfautohint (ADR-0018):** optional, static TTF only, a short-lived CLI process (the app's only sidecar), FTL (credit in the documentation and the third-party notices). Variable TTF and CFF stay unhinted. The process gets its input and output as `tempfile` files, a timeout, no shell, and only the options the adapter sets; its stderr goes into the error message. Add `E_TOOL_MISSING` and `E_HINTING_FAILED` to `ErrorCode`.
- **Getting the binary (G8):** `cargo xtask tools fetch` downloads the pinned official Windows build, checks its SHA-256 and unpacks it into a git-ignored cache (the corpus fetch is the pattern). Linux CI installs the Ubuntu package and prints its version. Bundling into the app is M4.

**Tasks.**
1. Tests first: WOFF2 encode then decode gives the same tables as the input (the checksum-adjusted `head` aside); the hinter's command line and timeout with a fake executable (a tiny test binary that copies or fails); `E_TOOL_MISSING` when the path does not exist; an `#[ignore]` test with the real ttfautohint on the fixture TTF (adds `fpgm`, `prep`, `cvt `).
2. Add the ports; implement `tf_compile::Woff2` and `tf_compile::Ttfautohint` (path from configuration).
3. `cargo xtask tools fetch` (and `verify`); add the cache folder to `.gitignore`.
4. `docs/third-party-notices.md` (new) with ttfautohint's FTL credit; the root `CONTEXT.md` maps it.
5. `ci.yml`: install `ttfautohint` in the `corpus` job and run the ignored hinting test there.

**Verification.**
```bash
cargo test -p tf-ports -p tf-compile --locked
cargo xtask tools fetch && cargo xtask tools verify
cargo test -p tf-compile --locked -- --ignored hint
cargo deny check
```

**Exit criteria.**
- WOFF2 round-trips; the hinter runs the real tool in CI and fails cleanly without it.
- The Windows binary is pinned by digest and never committed; Linux CI prints the package version; FTL is credited.

**Rollback.** Revert the PR.

---

## Step 9 — `tf-cff`: Top DICT FontInfo and operator merging

| | |
|---|---|
| Depends on | — |
| Parallel with | 1, 2 |
| Tier | **strongest** |
| Effort | 1 d |
| Installs | nothing |
| Gates | — |
| Branch | `m2/09-cff-gaps` |
| PR title | `feat(tf-cff): FontInfo in the Top DICT and merged charstring operators` |

**Context brief.**
- **§5.8 / ADR-0007 gaps.** `tf-cff` writes `rmoveto`/`rlineto`/`rrcurveto` only, one operator per segment (OTFs about 40% larger than the TTFs), and no Top DICT FontInfo (`Notice`, `FullName`, `FamilyName`, `Weight`, `ItalicAngle`, `UnderlinePosition`, `UnderlineThickness`, `isFixedPitch`). M2 fills FontInfo "from the same values" as `post`/`name` and merges operators. Subroutines and hints stay out (scope fence). Duplicate production names are Step 3's.
- **Operator merging (CFF spec, Type 2 charstrings):** runs of `rlineto`, alternating `hlineto`/`vlineto`, `hhcurveto`/`vvcurveto`/`hvcurveto`/`vhcurveto` and `rrcurveto` runs, within the 48-operand stack limit. Correctness first: outlines must still round-trip exactly.
- `tf-cff` is a domain crate; `ttf_to_otf` in `tf-compile/src/otf.rs` passes the FontInfo values (a small change there).

**Tasks.**
1. Tests first: exact outline round trip with skrifa for every operator form (synthetic outlines that hit each one, including stack-limit splits); FontInfo read back with read-fonts.
2. Implement the merging and FontInfo; update `ttf_to_otf`.
3. Measure the OTF size against the TTF for InriaSans (6 styles) before and after; record it (no budget).
4. Run OTS and `ttx` locally on the outputs (CI adds them in Step 11) and paste the result.

**Verification.**
```bash
cargo test -p tf-cff -p tf-compile --locked
cargo test -p tf-compile --locked -- --ignored
cargo run --release -p tf-compile --example compile -- tests/fixtures/min.ufo target/min.otf
python -m ots target/min.otf && ttx -l target/min.otf
```

**Exit criteria.**
- Outlines round-trip exactly; FontInfo is present; OTS and `ttx` accept the outputs.
- The size change is recorded.

**Rollback.** Revert the PR.

---

## Step 10 — `export.build` and `typefaced build`

| | |
|---|---|
| Depends on | 7.2 |
| Parallel with | — |
| Tier | default |
| Effort | 1 d |
| Installs | nothing |
| Gates | G10 |
| Branch | `m2/10-export-command` |
| PR title | `feat: export.build and typefaced build` |

**Context brief.**
- **ADR-0004:** every effect is a typed command. Appendix A lists `export.build(profile, destination)` (kind E, confirmation for AI/MCP).
- **G10:** `export.build { profile, destination, options, overwrite }`; kind E, D with `overwrite` (the `doc.saveAs` rule in `Command::kind`). The engine runs it on the document actor from the current snapshot and writes no journal record (unlike a save, which appends `Op::Base`/`Op::Saved`; `crates/tf-engine/src/files.rs`), with an injected build service (a trait the engine owns, implemented over `tf-build` and the adapters in the composition root). It returns the build report.
- **Progress and cancel:** add `EngineEvent::BuildProgress { stage, done, total }`; `DocHandle::cancel_build()` sets the shared flag the running build reads (a mailbox message would wait behind the build).
- **CLI (§5.18):** `typefaced build <input> <out-dir> [--profile desktop|web|variable] [--hint] [--shared-features <dir>] [--force]`, through `doc.open` then `export.build`; exit 0, 1 (engine error with its code, including `E_PREFLIGHT_FAILED` with the findings), 2 (usage). Follow the CLI's pattern since #39: `Report { text, warnings }`, `args_os`, `writeln!` on a locked stdout (a closed pipe exits 0), warnings on stderr as `warning: …`, a non-UTF-8 path exits 2, the lock folder for `Repository::new`. The CLI wires `tf-compile`, `tf-boolean` (`Checked<Linesweeper>`) and `tf-io`; the hinter path comes from `--ttfautohint <path>` or the `xtask` cache.

**Tasks.**
1. Tests first: engine tests with a fake build service (the report comes back; progress events arrive in order; `cancel_build` stops a build waiting on a fake gate; refused inside a transaction or sandbox; read-only documents may build; a recovered document builds, #35); CLI integration tests on `tests/fixtures/min.ufo` (`desktop` writes a TTF and an OTF, `web` a WOFF2, `variable` on a UFO fails with a clear message; an existing output needs `--force`).
2. Add the command (registry, schema snapshot) and the engine wiring; add `build` to `tf-cli`.
3. Update `tf-cli`'s module docs and the CLI help text.

**Verification.**
```bash
cargo test -p tf-commands -p tf-engine -p tf-cli --locked
cargo run -p tf-cli --locked -- build tests/fixtures/min.ufo target/out --profile desktop
```

**Exit criteria.**
- `export.build` is in the catalog with the G10 kinds; the CLI builds the fixture with each applicable profile; cancel reaches a running build.

**Rollback.** Revert the PR.

---

## Step 11 — CI: corpus builds, OTS, `ttx`, fontspector, export budgets

| | |
|---|---|
| Depends on | 1, 9, 10 |
| Parallel with | — |
| Tier | default |
| Effort | 1.5 d |
| Installs | Python 3.12 with opentype-sanitizer, fonttools and brotli (CI and local); fontspector `=1.9.3` (CI) |
| Gates | G6, G9, G11 |
| Branch | `m2/11-ci-builds` |
| PR title | `ci: build the corpus and verify every output` |

**Context brief.**
- **M2 exit criteria (§14):** corpus fonts build to TTF + OTF + WOFF2; OTF outlines verified; fontspector critical checks pass; export budgets met.
- **The corpus builds:** InriaSans (6 styles; Desktop and Web), Source Sans 3 upright with its shared feature folder from Step 1 (Desktop and Web from its instances; not Variable: fontc 3.0.0 cannot merge its per-master features, Step 2; if Step 1 could not add the shared files, Source Sans is left out and the PR says so), Step 1's family (Variable, and Desktop from its instances).
- **Checks on every output:** OTS (`python -m ots`, all outputs), `ttx` round trip (dump and re-compile; WOFF2 needs `brotli`), an OTF outline-equality test (prepared outlines against the CFF read back with skrifa), fontspector profile `opentype` on TTF and OTF (G6).
- **Budgets (G9):** a new bench `crates/tf-build/benches/export.rs` runs the Desktop pipeline (preflight, prepare, compile) on InriaSans-Regular loaded as a `Font`, in the bench profile. It is the gated one (or the alerting one, per G9); Step 1's compiler bench stays a diagnostic.
- **CI capacity.** The `corpus` job has `timeout-minutes: 60` and took 4 min 16 s in main run 53179462366 (it also runs the ignored 1,500-glyph save test); `gates` has 20 min and took 2 min 43 s (it now also runs Linux clippy and `cargo test -p tf-cli`); `windows` has 30 min and took 9 min 6 s. Keep them that way:
  - a **new job `build-corpus`** on `ubuntu-latest` (60 min) does the corpus builds and checks;
  - fontspector comes from its release binary (for example through `taiki-e/install-action`, pinned) or a `cargo install --locked` cached under its own key, never rebuilt on every run;
  - a `[profile.ci-corpus]` that inherits `release` with `lto = false` and `codegen-units = 16` is used for the corpus builds (`cargo test --profile ci-corpus`);
  - `cargo xtask coverage` now instruments fontc through `tf-build`'s dev-dependency on `tf-compile`: measure the `gates` job; if it exceeds 15 min, raise its timeout to 30 and say so in the PR.
- ADR-0007 asks for `ttx` and OTS on built OTFs on every change: this step makes them run on every PR.

**Tasks.**
1. An ignored test in `tf-build` that builds the corpus list above into a temp folder through `tf-build` with the real adapters, checks every output's outlines, and prints a table of outputs.
2. `crates/tf-build/benches/export.rs` with the G9 behaviour.
3. `ci.yml`: the `build-corpus` job — `actions/setup-python` (pinned), `pip install --require-hashes -r tests/ci/requirements.txt`, the corpus build, OTS and `ttx` on every output, fontspector on every TTF and OTF with FAIL and ERROR (and FATAL, if 1.9.3 has it) failing the job except reviewed exceptions in `tests/ci/fontspector-exceptions.toml`, the export bench.
4. Measure the cold-cache and warm-cache times of `build-corpus` and `gates`; paste them in the PR. If the first run is over the G9 budget or a fontspector result needs an exception, stop and ask.

**Verification.**
```bash
cargo test -p tf-build --profile ci-corpus --locked -- --ignored --nocapture
python -m ots <each output>
fontspector --profile opentype <each TTF and OTF>
cargo bench -p tf-build --bench export --locked
```

**Exit criteria.**
- CI builds every corpus output listed above, and OTS, `ttx`, outline equality, fontspector and the budget bench pass on every PR, within the job timeouts.

**Rollback.** Revert the PR (CI back to M1's jobs).

---

## Step 12 — Differential tests against fontmake

| | |
|---|---|
| Depends on | 11 |
| Parallel with | — |
| Tier | default |
| Effort | 2.5 d |
| Installs | fontmake (pinned with hashes, CI and local); `pip-tools` to generate the hashed requirements |
| Gates | G7, G11 |
| Branch | `m2/12-differential` |
| PR title | `ci: differential tests against fontmake` |

**Context brief.**
- **§5.13 testing / ADR-0006:** fontmake is the test oracle (Python in CI only). R2 (CFF writer bugs) is mitigated by a differential test against fontmake's OTF.
- **G7:** normalised `ttx` comparison of `cmap`, `hmtx` advances, `head`/`hhea`/`OS/2` metrics, `name` IDs 1, 2, 4, 6 and the glyph order; rendering at 12, 24 and 96 ppem with an anti-aliased coverage difference ≤ 1% per glyph; known differences in a reviewed file; the job runs on PRs that touch the build crates (path filter) and on `main`. The path filter departs from ADR-0007's "every change": add an *Amendment (M2 Step 12)* to ADR-0007.
- **Rendering.** Use skrifa's outlines and a pure-Rust rasteriser (a dev-dependency through G11) in a new `cargo xtask differential` command, so the comparison does not depend on FreeType builds.

**Tasks.**
1. `tests/differential/`: the `ttx` normalisation (Python), the reviewed `known-differences.toml`, a hashed `requirements.txt` generated with `pip-compile --generate-hashes`, and a README.
2. `cargo xtask differential <ours> <theirs>`: the rendering comparison with the G7 thresholds.
3. `ci.yml`: a `differential` job with the path filter; it builds InriaSans-Regular, one Source Sans 3 instance and Step 1's family with both tools, then compares TTF and OTF.
4. Record the first run's differences in the PR; each accepted one gets a reason in the reviewed file.

**Verification.**
```bash
pip install --require-hashes -r tests/differential/requirements.txt
cargo xtask differential <ours> <theirs>
```

**Exit criteria.**
- The differential job is green with every remaining difference explained.

**Rollback.** Revert the PR.

---

## Step 13 — M2 exit review and handoff

| | |
|---|---|
| Depends on | all |
| Parallel with | — |
| Tier | **strongest** |
| Effort | 0.5 d |
| Installs | nothing |
| Gates | — |
| Branch | `m2/13-exit` |
| PR title | `docs: M2 exit review` |

**Context brief.**
- **M2 exit criteria (§14):** corpus fonts build to TTF + OTF + WOFF2; OTF outlines verified; fontspector critical checks pass; export budgets met.
- **This step:** checks those criteria with evidence, folds the changes back into the implementation plan, proposes the `AGENTS.md` update, prepares the upstream reports, and proposes M3. It writes no product code.

**Tasks.**
1. Write `docs/milestones/m2-exit.md` in the shape of `m1-exit.md`: each exit criterion with evidence (CI run links, the corpus build table, the fontspector and differential results), coverage per crate, numbers against budgets (export TTF/OTF per 1,000 glyphs; the M1 budgets still green), the carry-over status (the table at the top of this plan), the decisions that changed (deviations and gate answers), new risks and carry-over items for M3 and later.
2. Check upstream: `cargo info fontc` (a release newer than 3.0.0?), `gh pr view 2070 -R googlefonts/fontc`.
3. Draft the upstream issues for fontc (what Step 2 recorded that fontc 3.0.0 still refuses or panics on) in the exit report, and check whether a linesweeper release has `vendor/linesweeper`'s fixes (then remove the copy in a follow-up) and the state of the unposted report F6. **Post them only after the user says yes.**
4. Update `docs/implementation-plan.md` where M2 changed a decision (§5.4, §5.8, §5.10, §5.13, §5.15, §10.4, §15 R1, R2, R16, Appendix B if a licence was added), with dated rows in its *Revision history*.
5. Propose an `AGENTS.md` diff with the commands and CI jobs M2 added (the PR bodies' *New commands*). Show it to the user and apply it only after approval.
6. Update this plan's status table and change log, and mark the plan COMPLETE after the user has reviewed the report.
7. Propose the next blueprint, `/ecc:blueprint typefaced "M3 AI platform"`. Do not start it without the user.

**Verification.**
```bash
gh run list --branch main --limit 3      # latest main run: success
cargo xtask coverage
```

**Exit criteria.**
- Every M2 criterion has evidence.
- The user has reviewed the exit report.

**Rollback.** This step changes only documentation; revert the PR.

---

## Plan mutation protocol

- **Split.** Step N becomes N.1, N.2, … Keep N's dependencies. Later steps depend on the last part.
- **Insert.** A new step takes the next free number (14, 15, …) with explicit dependencies, and uses the same section template. Never renumber existing steps.
- **Skip or abandon.** Set the status to SKIPPED or ABANDONED, with the reason and the fallback.
- **Reorder.** Only if the dependency graph still holds. Update the waves table.
- **Approvals.** Skipping a GATE, changing a gate's answer, loosening a budget, or changing an exit criterion needs the user's approval.
- **Record** every change in the change log below.

## Change log

| Date | Change | Reason | Approved by |
|---|---|---|---|
| 2026-10-21 | Plan created on branch `m2/00-blueprint` | `/ecc:blueprint` for milestone M2, as proposed in `docs/milestones/m1-exit.md` | — |
| 2026-10-21 | Revised after adversarial review (PASS WITH FIXES, 5 high): Step 1 moved to wave A and made a dependency of Steps 3 and 5.1; duplicate production names moved from Step 9 to Step 3; the gated export bench measures the `tf-build` Desktop pipeline (G9 options A/B, stop-and-ask on a first failure); Step 2 re-types the model's designspace (strongest, 2.5 d); a separate `build-corpus` CI job, cached fontspector, a `ci-corpus` profile; Step 8 no longer depends on Step 3; master compatibility only in `tf-interp`, which returns its own errors; an `OutputSink` port for writing; cancel through a side channel; the path API trusted-only; one shared `features.fea` (deviation 7); Steps 5 and 7 split; Step 12 2.5 d; fontspector statuses and WOFF2 handling; `tempfile` and injected timers; deviations 7–9 | Review findings | — |
| 2027-01-01 | G1 answered: fontc `=3.0.0` (norad 0.19.2, write-fonts 0.56) as one upgrade in Step 2 (3 d), so both quick-xml ignores go; G3 follows what fontc 3.0.0 still refuses; deviation 7 withdrawn (fontc 2.0+ merges per-master features); Step 3's `path-api` feature dropped; fontspector 1.9.3 | fontc 2.0.1 and 3.0.0 moved to norad 0.19 after the plan was written | User |
| 2027-01-01 | Brought up to date with `main` after the M1 fixes (#32–#43): the #37 export checks move into `tf-qa` (Step 4, now after Steps 2 and 5.1), the adapter keeps the include rule and copies allowed includes into the temporary project (Step 3, now after Step 4, 2.5 d; `E_PREFLIGHT_FAILED` moved to it); `fea-rs`, `check_designspace` and the #37 rules re-checked in Step 2; Source Sans 3's shared feature files added in Step 1; `Checked<Linesweeper>` and `Unreliable` in Steps 6 and 7.1; the output sink on `tf-io`'s atomic writer; `--shared-features`, the #39 CLI pattern and no journal record for `export.build`; facts, CI timings and carry-over rows updated; critical path 15.5 d | 12 PRs landed after the plan was written | — |
| 2027-01-01 | Gates G2–G11 answered: every proposed default (G9: option A, a hard CI failure; G11 stays a stop-and-ask rule) | User review of the plan | User |
| 2027-01-01 | Step 2 done. Source Sans 3 is built from its instances only, not as a variable font (Step 11); avar2 mappings are on the G3 list (Step 4); deviation 7 stays withdrawn | What fontc 3.0.0 does with these sources (ADR-0006, amendment M2 Step 2) | Merged (#44) |
| 2027-01-01 | Step 1's family is Exo 2 Italic (`exo-2` in the corpus; its roman, `Exo2.designspace`, differs in feature code that fontc 3.0.0 cannot merge). Source Sans 3 stays in the build lists: its path is now `source-sans-upright/Upright/`, its shared feature folder `source-sans-upright/`. Its instance UFOs cannot be compiled alone (`features.fea` includes paths that do not resolve), only from the designspace. Plus Jakarta Sans panics in fontc 1.0.0's `fvar` and compiles with 3.0.0. Thin LTO saves 3 s of 92 s on a cold `tf-cli` release build (89 s), so the release profile does not change | Step 1 | — |
| 2027-01-01 | Step 6 done. For the steps that use `tf-ops`: only layers that reach a font are prepared; `remove_overlaps` and `set_direction` are for static fonts only; decomposing a sparse layer needs its bases in that layer, so Step 5.2 instances before Step 7.1 decomposes; a glyph without overlaps keeps its contours exactly | What the implementation settled | Merged (#47) |
| 2027-01-02 | Step 5.1: masters with other anchor names are reported but still make an instance. Each anchor varies over the masters that have it, and an anchor the default master lacks is left out. Glyphs the default master lacks are left out too, as in fontc. Closed contours line up at their first on-curve point | 14 glyphs of Source Sans 3 differ in anchors and one is stored from another point; refusing them would stop Step 11 | Step 5.1 |
| 2027-01-02 | Step 5.2: `instance(font, &tf_model::Instance)` instead of a location and `InstanceNames`. A kerning pair that a master lacks takes its group value there before 0. OS/2 weight and width class come from the `wght` and `wdth` axes. A rule swaps a glyph with its substitute, with the kerning, groups and components that refer to them; two glyphs with one substitute at the same location are refused. Localised instance names and the instance lib (`public.fontInfo`) are not used | The model's `Instance` already holds the location and the names; fontc fills missing pairs the same way; ufo2ft sets the classes and swaps the same way | Step 5.2 |
| 2027-01-02 | Step 4: the DTOs of `qa.run` (`Finding`, `Severity`, `ExportProfile`) are in `tf-commands`, and `tf-qa` uses them. Its component and number rules work on plain data (`tf_qa::export`) and return a `Problem`, because the files `tf-compile` reads can hold numbers a model refuses (NaN); so `tf_compile::Finding`, which has a path and no severity, stays until Step 3. What stops a static export of a designspace depends on its instances: without any, masters that do not match are a warning. A missing base glyph is Blocking in the layers that are built and a Warning in others. The feature-code check finds only differences that always stop fontc's merge; the rest (the order of lookups, what a class holds) come back as a compile error. Layer names need no check: every layer folder starts with `glyphs` | About 100 pairs of feature files tried with fontc 3.0.0: it accepts other classes, tables and spellings, which a plain comparison would have refused | Step 4 |
| 2027-01-02 | Step 3: the temporary project holds each source as one uncompressed `.ufoz`, named by its ID, not as a UFO folder; fontc 3.0.0 reads both. `CompileRequest` has the `.ufo` or `.designspace` the document came from (`source`) instead of its folder, and both compile methods take it. Included feature files are copied under numbers, and the includes rewritten to lead there. The designspace keeps its format number and its designspace 5 data, so that it compiles as the file does. `tf_compile::Finding` stays: there is no `tf_qa::Finding`, and messages need the path. The OTF outlines are read from the temporary UFO, by the code the path API uses. `E_COMPILE_FAILED` also covers a model that cannot be written | With a file per glyph the port took four times as long as the path API (393 ms against 95 ms per 1,000 glyphs, TTF); with zips it takes 90 ms. An include may also name a file inside the UFO, so the folder is not enough | Step 3 |
| 2027-01-01 | Step 9 done. Inria Sans OTFs are 18–25% larger than the TTFs (36–42% before); sizes in ADR-0007, amendment M2 Step 9. `Weight` comes from `usWeightClass`, and texts that ASCII cannot hold are left out of the CFF | What the implementation settled | Merged (#50) |
| 2027-01-01 | Step 8 done. woofwoof 1.0.2 also decodes, so the round trip is tested in Rust. `E_WOFF2_FAILED` joins the two planned codes. The hinter takes an explicit path and does not search `PATH`. The ttfautohint pin is the SourceForge copy of the Windows build; its 7z archive is read with `sevenz-rust2` 0.30.0 (Apache-2.0), in `xtask` only | What the implementation settled | Merged (#52) |
| 2027-01-02 | Step 7.1: a request is a plain struct and its plan has two states (`ExportRequest::plan` gives a `Draft`, `validate` a `Validated` plan), without a builder. Every style is prepared before the first compile, so a refused overlap also stops the build before the compiler runs. Outlines of the variable font are not prepared: overlaps must stay, and directions are right only without them. A cancel takes effect between glyphs during overlap removal and between stages elsewhere; a compile runs to its end. `CompileRequest` has a `master` too, because includes of one style start at the UFO of its master. `tf_interp::master` makes a master a font of its own. Hinting a variable font is refused (`E_INVALID_FIELD`). | What the implementation settled | Merged (#54) |
| 2027-01-02 | Step 7.2: `OutputSink` has a `check` besides `write`, so a file that exists stops the build before the compiler runs and not after half of the files. All files are made before the first is written; the report comes last, so a folder without one holds an unfinished export. `build-report.json` follows `overwrite` like the fonts: a second export into one folder needs it. A variable italic is `<Family>-Italic[<axis tags>]`, or it would replace the upright. Characters that Windows refuses are left out of file names; two styles with one file name are a blocking finding. The report holds no paths. fontc writes name IDs 0, 13 and 14 from the font info. | What the implementation settled | Merged (#55) |
| 2027-01-02 | Step 10: the options of `export.build` are `hint` (ttfautohint's default sizes) and `sharedFeatures`. The report comes back as an event (`Event::Exported`) and its types moved to `tf-commands`, where every client finds them. The engine is given a `BuildService`; a panic in it is an error, because the actor holds the document. A cancel is cleared when the next `export.build` is sent, not when it starts, so one that comes while the build waits still counts. The message of `E_PREFLIGHT_FAILED` lists every blocking finding. `typefaced build` takes `desktop` when no profile is given; `--ttfautohint` only names the program, `--hint` turns hinting on. | What the implementation settled | Merged (#56) |
| 2027-01-02 | Step 11: no `ci-corpus` profile: `bench` has the same settings, so the corpus builds use it and CI builds fontc once. The corpus test checks outlines where the compiler and the packer get them, so TTF and WOFF2 are covered too. `ttx` must give every table back unchanged; only `GPOS` may come back with more subtables, because fontTools splits a large one (all 862,952 pairs of Exo 2 Italic stay equal). | What the implementation settled | Merged (#57) |
| 2027-01-02 | Step 12: the comparison is part of the `build-corpus` job, without a path filter: the fonts are there already and fontmake needs seconds. So it runs on every change, as ADR-0007 asks, and the ADR needs no amendment. The folder's `CONTEXT.md` is its README, and `uv pip compile` wrote the hashed requirements, because it covers Linux and Windows in one file. Variable fonts are also drawn at both ends of each axis. | What the implementation settled | Merged (#58) |
| 2027-01-02 | Step 13: the exit report is `docs/milestones/m2-exit.md`. Two of the fontc faults are on file upstream already, so three drafts remain; none is posted. The user reviewed the report and approved the `AGENTS.md` rows, which are applied. The plan is COMPLETE. | What the review found | User |
