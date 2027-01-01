# M1 exit review: headless engine

Date: 2026-10-21 · Bug audit added 2027-01-01 · Plan: [M1 blueprint](../../plans/typefaced-m1-headless-engine.md), Step 14 · Exit criteria: [implementation plan](../implementation-plan.md) §14, row M1.

**Verdict.** Each of the three M1 exit criteria has evidence:
- the byte-stable UFO round trip on the corpus (gate G1);
- green undo and sandbox property tests;
- coverage over the gate G2 sets.

Steps 1–13 are merged (#17–#29), and the latest `main` CI run is green on all three jobs. Every budget the plan set is met, mostly by a wide margin. The known gaps are listed under *New risks* and *Carry-over*, not hidden in the numbers. M2 can start once the user has reviewed this report.

Sources: the merged PRs, CI runs, and two local runs made for this review: the corpus tests with output (release build) and `cargo xtask coverage`. No other benchmark was run again.

## Exit criteria and evidence

### 1. A byte-stable UFO round trip on the corpus (G1)

G1 defines "byte-stable" against norad's own writer. Each check:
- **(a)** no loss beyond what norad itself loses;
- **(b)** a second load and save is a byte fixpoint;
- **(c)** norad reads the output equal to the input;
- **(d)** every remaining difference is listed in a loss report the user accepted.

Step 12 added that an unchanged project writes nothing.

- **UFOs** (Step 9, [#21](https://github.com/georgehadji/Typefaced/pull/21); re-run for this review):
  - `G1 corpus: 80 UFOs, 77 accepted, 3 refused by norad, 0 that norad cannot save`.
  - All 77 pass (a)–(c).
  - Refused by norad:
    - `fontc-testdata/CustomBaseTableInFea.ufo` and `fontc-testdata/fea_include_ufo/FeaInc-Regular.ufo`: the layer folder `glyphs.{600}` has no `contents.plist`;
    - `fontc-testdata/Ufo2Kern-Regular.ufo`: `bar.glif` has the wrong first XML element.
  - The (d) losses, accepted by the user on 2026-10-17:
    - the `metainfo.plist` creator;
    - plist XML comments;
    - `.glif` comments outside `<glyph>`;
    - the UFO 2 → 3 upgrade;
    - an empty `fontinfo.plist` not written;
    - orphan `public.objectLibs`;
    - files a layer folder does not list (dropped and reported).
- **Designspaces** (Step 10, [#26](https://github.com/georgehadji/Typefaced/pull/26); re-run for this review):
  - `G1 designspace corpus: 39 files, 2 refused by norad, 3 with a source outside their folder`.
  - The 34 accepted, including both Source Sans 3 designspaces, pass (a)–(c), and every designspace file comes back byte-identical (M1 deviation 19).
  - Refused:
    - `fea_include` and `ufo2_kern` name a UFO that norad refuses;
    - `dspace_rules/{Basic,CustomFeatures,Last}` name `../WghtVar-Regular.ufo`, which `tf-io` refuses with `E_PATH_OUTSIDE_PROJECT`.
- **No write for an unchanged project** (Step 12, [#28](https://github.com/georgehadji/Typefaced/pull/28)):
  - `tests/incremental.rs` checks that the bytes and modified times of every file stay the same, and that a one-glyph edit rewrites one `.glif`, byte-identical to a full save.
  - `.typefaced` packages: an unchanged save gives the same bytes (Step 11, [#27](https://github.com/georgehadji/Typefaced/pull/27)).
- **CI** (gate G7): the `corpus` job runs `cargo test -p tf-io --release --locked -- --ignored --nocapture` on every PR and on `main`.

### 2. Undo and sandbox property tests green

`proptest!` blocks in `tf-engine`, each green in CI:
- **History** (`crates/tf-engine/src/document.rs`, Steps 4–6):
  - `undo_then_redo_and_redo_then_undo_are_identities`;
  - `undoing_everything_returns_the_initial_state`;
  - `a_commit_after_undo_empties_redo`;
  - `coalescing_follows_keys_origins_and_the_window`;
  - `a_transaction_is_one_undo_step_and_rollback_restores_begin`;
  - `the_cap_drops_the_oldest_step`.

  The generated sessions use every command family. A deterministic check makes sure the generators are not vacuous: at least 50% successes, coalesced joins, transaction steps, more than 100 undo steps.
- **Sandboxes** (`crates/tf-engine/src/sandbox.rs`, Step 7, [#24](https://github.com/georgehadji/Typefaced/pull/24)):
  - `fork_then_discard_leaves_the_document_unchanged`;
  - `merging_everything_equals_replaying_the_sandbox`;
  - `disjoint_edits_merge_into_both`;
  - `conflicts_are_exactly_the_clashes`.

  #24 also ran them with `PROPTEST_CASES=30000`. Over 300 sessions: 237 merges with changes, 143 `bothChanged`, 81 `nameInUse`, 69 `danglingReference`, 73 disjoint. Two regression seeds are kept in `proptest-regressions/sandbox.txt`.
- **Journal** (`crates/tf-engine/src/journal.rs`, Step 8, [#25](https://github.com/georgehadji/Typefaced/pull/25)): `a_cut_journal_replays_to_its_last_complete_record` (also run with `PROPTEST_CASES=10000`).
- Property tests also run in `tf-model` (the glyph table against a model, generated fonts keep every invariant), `tf-commands` (the packed-outline round trip, malformed input) and `tf-boolean` (exact references).

### 3. Coverage (G2)

G2 reads "≥ 90% coverage" as follows:
- domain and application crates at 90% of lines or more;
- adapters at 80% or more;
- driver crates (`tf-cli`, `tf-wasm`, the desktop shell) not gated.

`cargo xtask coverage` (cargo-llvm-cov, run for this review on `a9cd7e2`):

| Gate | Crates | Lines | Missed | Coverage |
|---|---|---|---|---|
| Domain + application ≥ 90% | `tf-geometry`, `tf-cff`, `tf-commands`, `tf-engine`, `tf-model`, `tf-ports` | 11,650 | 119 | **98.98%** |
| Adapter ≥ 80% | `tf-ai-host`, `tf-boolean`, `tf-io`, `tf-compile` | 6,327 | 347 | **94.52%** |

Per crate (lines, from the same run):

| Crate | Layer | Lines | Missed | Coverage |
|---|---|---|---|---|
| `tf-model` | domain | 2,069 | 5 | 99.76% |
| `tf-geometry` | domain | 391 | 3 | 99.23% |
| `tf-cff` | domain | 517 | 2 | 99.61% |
| `tf-commands` | application | 1,239 | 10 | 99.19% |
| `tf-engine` | application | 7,406 | 99 | 98.66% |
| `tf-ports` | application | 28 | 0 | 100.00% |
| `tf-io` | adapter | 3,942 | 301 | 92.36% |
| `tf-boolean` | adapter | 166 | 1 | 99.40% |
| `tf-compile` | adapter | 624 | 21 | 96.63% |
| `tf-ai-host` | adapter | 1,595 | 24 | 98.50% |

The lowest files are in `tf-io`: `repository.rs` 82%, `designspace.rs` 86%, `package.rs` 91% (error paths).

### CI

- The latest `main` run, [39644801286](https://github.com/georgehadji/Typefaced/actions/runs/39644801286), is on `a9cd7e2` (merge of #29) and **succeeded**: jobs `windows`, `corpus` and `gates`.
  - `windows` also runs the model benchmarks and the engine commit and memory gates.
  - `gates` runs `cargo deny`, the npm licences, the `CONTEXT.md` maps and coverage.
- The two runs before it on `main` also succeeded: [39638198506](https://github.com/georgehadji/Typefaced/actions/runs/39638198506) (`3c3af61`, #28) and [39635259615](https://github.com/georgehadji/Typefaced/actions/runs/39635259615) (`da9749e`, #27).

## Numbers against budgets

**Machines.**
- The commit, memory and journal numbers come from an Intel Core Ultra 9 275HX laptop (Windows 11), as the PRs report them.
- The glyph-table, kerning and boolean numbers are local runs under load, as reported in #17 and #19. The model and engine gates also run on CI hardware in every `windows` job.
- The full-load time is from the corpus run for this review (release build).

| Budget (source) | Measured | Result |
|---|---|---|
| Commit gate: decode + reducer + patch encode, p95 < 8 ms (ADR-0002, gate G6; Step 6, [#23](https://github.com/georgehadji/Typefaced/pull/23)) | 1,000-glyph document, a 5,000-point glyph, 200 undo steps. p95: 0.120 ms (1 point), 0.055 ms (100), 0.089 ms (1,000), 0.286 ms (5,000). #24 re-run: 0.122 / 0.055 / 0.091 / 0.269 ms | **Met** about 28× under; a hard CI gate |
| Memory, 1,000 glyphs with 200 undo steps, < 500 MB (§10.4, gate G8) | 8.6 MB live (counting allocator). At 30,000 glyphs, 200 edits: 203.7 → 205.8 MB, growth 1.06% (budget 10%) | **Met**; CI gate |
| Glyph table, middle replace at 30,000 glyphs, < 50 µs p95 (Step 1, [#17](https://github.com/georgehadji/Typefaced/pull/17)) | 23.6 µs through a `Font` (clone + checks). Rename (also updates the name index): 45.9 µs at 30,000 glyphs, 55.7 µs at 65,535 — printed, not gated | **Met**; CI gate |
| Kerning map (Step 1; ADR-0017 amendment) | `OrdMap`: set 15.4–20.8 µs, lookup 4.6–5.0 µs, iterate 3.9–5.6 ms (50,000 pairs). `HashMap`: set 15.5–17.1 µs, lookup 1.5–1.8 µs, iterate 12.8–13.6 ms. `OrdMap` chosen (norad's write order) | **Met**; recorded |
| Full load of a 591-glyph style < 2 s (§10.4; M1 deviation 14) | `full load of InriaSans-Regular (591 glyphs): 70.5924ms` (release; includes the Step 12 stamping of every file) | **Met**, measured not gated |
| Overlap removal: 0 crashes, area error < 0.1% (ADR-0008; Step 2, [#19](https://github.com/georgehadji/Typefaced/pull/19)) | 581 cases (4 fixtures, 29 synthetic, 548 Source Sans): 0 crashes, 0 errors, 0 failures; worst area error 0.00165% (`tiny-circles-200`); all four slivers survive. Timings p50 / p95: remove overlap 161 / 627 µs (fixtures); intersection 397 / 2,875 µs; difference 320 / 3,124 µs; synthetic worst cases up to 779 ms | **Met**; timings recorded, no budget |
| Journal append + sync, < 8 ms (Step 8, [#25](https://github.com/georgehadji/Typefaced/pull/25)) | p50 0.175 ms, p95 0.261 ms, p99 0.378 ms; every record synced | **Met**; local only |

## Carry-over from M0: status

| Item | Status |
|---|---|
| `GlyphTable` on `imbl::Vector` with tombstones | **Done** (#17) |
| 50 µs single-edit regression benchmark, re-run on CI hardware | **Done**: gated in the `windows` job (#17) |
| `imbl::OrdMap` against `imbl::HashMap` for kerning | **Done**: ADR-0017 amendment (#17) |
| `BooleanEngine` on linesweeper `=0.4.0`; debris filter; 581-case corpus; scanline oracle; thin features; intersection and difference timed | **Done** (#19) |
| UFO reader: XML comments in `<outline>` | **Done**: gate G3, refused with `E_UFO_UNSUPPORTED_XML` (#21) |
| quick-xml advisories before norad enters the read path | **Open**: `tf-io` checks untrusted UFOs before norad parses (#21), but the two `deny.toml` ignores stay. norad 0.19.2 (2026-10-12) depends on quick-xml 0.42 → M2 |
| Rust commit benchmark at 8 ms p95 | **Done**: gate G6, CI (#23) |
| Memory, 1,000 glyphs × 200 undo steps on the real model | **Done**: gate G8, CI (#23) |
| Watch fontc PR #2070 and norad releases | Checked 2026-10-21: [googlefonts/fontc#2070](https://github.com/googlefonts/fontc/pull/2070) ("Overlap detection & removal primitives") is still **open**, last updated 2026-09-02; norad is at 0.19.2 |

## Decisions that changed during M1

**Gate answers** (user, 2026-10-14; later decisions dated):

| Gate | Answer |
|---|---|
| G1 | Byte-stable means (a)–(d) above, plus no write for an unchanged project; the (d) list was accepted on 2026-10-17 |
| G2 | Domain + application ≥ 90%, adapters ≥ 80%, drivers not gated |
| G3 | XML comments inside `<glyph>` refuse the whole UFO (`E_UFO_UNSUPPORTED_XML`) |
| G4 | The catalog: 31 commands and 6 queries |
| G5 | The `.typefaced` layout; a single-UFO project stores only `masters/<name>.ufo` (amends ADR-0005) |
| G6 | The commit gate fails CI at p95 ≥ 8 ms |
| G7 | A CI `corpus` job with a cache |
| G8 | `unsafe_code` allowed in one bench file only (the counting allocator) |
| G9 | Stop and ask on a copyleft or unknown licence. Never triggered: `imbl` (MPL-2.0, allowed with conditions), `linesweeper`, `insta`, `zip`, `uuid` and `arc-swap` passed `cargo deny` |
| G10 | A shadow `norad::Font` per open UFO keeps glyph file and layer folder names |

**Deviations from the implementation plan.** All 22 are in the M1 plan's *Deviations* section. The ones that change a decision in the plan are folded into it (*M1 outcome* notes in §5.1, §5.10, §5.12, §5.17 and §9; R16; Appendix B; *Revision history*):
- **Synchronous engine** (1): a `std::thread` actor per document, blocking calls, `ArcSwap` snapshots; time is an input (2).
- **Per-source font data** (3): info, lib, groups, kerning and features belong to each UFO.
- **The model has no serde** (5). **The `BooleanEngine` trait lives in `tf-geometry`** (6).
- **Byte stability is defined against norad**, so key order follows norad, not sorted plist keys (12).
- **The designspace file keeps its loaded bytes** (19, user decision of 2026-10-21): norad drops copy flags, mutes, `<variable-fonts>` and comments that real projects use.
- **Package, incremental-save and document-command details** (20–22): `doc.*` commands run on the engine and the actor, not in reducers or the journal; a save restarts the journal; save-as limits per format.

**ADR amendments:**
- ADR-0005, for Steps 9, 10, 11 and 12: what G1 means, designspace projects, the package, incremental save and the external-change guard;
- ADR-0003, for Step 8: the actor and the journal;
- ADR-0017, for Step 1: kerning `OrdMap` against `HashMap`.

## New risks

- **Designspace writing.** norad 0.18.4 loses designspace data. M1 keeps the bytes, so any designspace-editing command (M7) needs a lossless writer or an upstream fix first.
- **Projects with UFOs in a parent folder** (`../x.ufo`) cannot open: three corpus designspaces. Allowing a chosen project root needs a decision.
- **A designspace cannot always become a package.** A designspace whose UFOs are not under `masters/` cannot be packaged (G5 layout); Source Sans is one. It needs filename rewriting on the way in.
- **External changes.** `doc.save` has no `force` field in the catalog yet, so a file changed by another program blocks the save until the user saves elsewhere.
  - Before a full save, the folder scan compares length and modified time first, so a same-length edit within one Windows tick (about 16 ms) can go unnoticed there.
  - The files a save overwrites are always hashed.
- ~~**Recovery.** A document recovered from a journal has no repository session, so it can only be saved with `doc.saveAs`. If the journal restart after a save fails, journaling stops for that document.~~ Closed by [#35](https://github.com/georgehadji/Typefaced/pull/35): the journal goes on across saves, and a recovered document saves to its own file.
- **One repository lock.** Saves are serialised across documents. That is fine for the CLI; the desktop app (M4) needs per-session locks.
- **quick-xml advisories** stay ignored until the norad upgrade (R16).
- **One machine.** Every budget except the CI gates was measured on one laptop.

## Carry-over items for M2 and later

**M2 (build pipeline):**
- **norad 0.19.x upgrade:** drop the two quick-xml ignores in `deny.toml`, then re-run the G1 corpus (UFO and designspace) and the `tf-compile` tests. fontc must accept the same norad.
- **`FontCompiler` port:** compile from the engine's `Font` (or through `FontRepository`) and keep fontc's panic capture.
- The M0 M2 items still stand: re-time the static TTF on an idle machine, `lto = "thin"`, a variable family with one shared feature file in the corpus, the `tf-cff` gaps, `ttx`/OTS in CI, and reporting the fontc panics upstream.

**M3 / M4:**
- `doc.save` with `force` in the catalog;
- per-session repository locks;
- ~~reopening a recovered document's source in the repository;~~ done (#35)
- ~~a journal restart through a temporary journal and a swap;~~ no longer needed: a save does not restart the journal (#35)
- the recovery folder under `%LOCALAPPDATA%`;
- ~~unique temp names for concurrent saves;~~ done (#33)
- a Unicode-normalised name check for packages.

**M7 (designspace editing):**
- a lossless designspace writer;
- project roots for `../` sources;
- packaging any designspace;
- the per-layer glyph merge (ADR-0010 *Revisit*).

**Smaller follow-ups, already in the PR bodies:**
- per-contour `Arc<Contour>`, so `glyph.movePoints` copies only the touched contour (#23);
- glyph diffs sized to the change (#24);
- `glyph.rename` updating `skipExportGlyphs` and `openTypeCategories` (#22);
- parsing the designspace once from bytes (#26);
- a rename retry for `.glif` writes (#28).

## Bug audit after M1 (added 2027-01-01)

An audit on 2026-12-31 attacked the M1 code (`0d0a52c`) with crafted files, random edits, simulated crashes and programs working on one file at once. It found 19 bugs; one more was found while planning the fixes and one by a random test while they went in. All 21 are fixed. Plan and decisions: [M1 fixes](../../plans/typefaced-m1-fixes.md).

| # | Severity | Bug | Fixed in |
|---|---|---|---|
| 1 | Critical | Opening a UFO while another program saves it could destroy it | [#33](https://github.com/georgehadji/Typefaced/pull/33) |
| 2 | Critical | A crash after a save could not be recovered, or came back wrong | [#35](https://github.com/georgehadji/Typefaced/pull/35) |
| 3 | High | Overlap removal and the other shape operations could return a wrong shape | [#40](https://github.com/georgehadji/Typefaced/pull/40) |
| 4 | High | A glyph that uses itself as a component ended the process on export | [#37](https://github.com/georgehadji/Typefaced/pull/37) |
| 5 | High | Deeply nested XML ended the process on load | [#34](https://github.com/georgehadji/Typefaced/pull/34) |
| 6 | High | A small package could use gigabytes of memory | #34 |
| 7 | High | Numbers a TTF cannot hold were changed on export without a word | #37 |
| 8 | High | The AI proxy refused the six commands with a `source` parameter | [#41](https://github.com/georgehadji/Typefaced/pull/41) |
| 9 | Medium | A conversion left things out without a word | [#38](https://github.com/georgehadji/Typefaced/pull/38), [#39](https://github.com/georgehadji/Typefaced/pull/39) |
| 10 | Medium | A save could write a file that did not open again | #38 |
| 11 | Medium | Two masters whose names differ only in case became one | #38 |
| 12 | Medium | Control characters in names and texts made unreadable XML | [#36](https://github.com/georgehadji/Typefaced/pull/36) |
| 13 | Medium | A UFO save was not flushed to disk | #33 |
| 14 | Medium | Feature code could include any file on the computer | #37 |
| 15 | Medium | An AI answer that was cut off counted as done | [#42](https://github.com/georgehadji/Typefaced/pull/42) |
| 16 | Low | Numbers changed slightly when a journal was replayed | #35 |
| 17 | Low | A save followed a link planted at its temporary file | #33 |
| 18 | Low | The command line tool panicked on a closed pipe or a full disk | #39 |
| 19 | Low | `unitsPerEm` of 0 was accepted | #36, #37 |
| 20 | High | A shape operation could run without end | #40 |
| 21 | Medium | Feature code with Windows line ends could not be saved again after a crash | #40 |

**The audit run again** on the fixes together (Linux, release build, 2027-01-01; all but the fix for bug 21, which came last and has its own tests):

- The audit's programs for files, export, shapes, the AI proxy and two programs on one file find none of the first 20.
- 1,000 random editing sessions with 60,000 calls and 5,703 saves, crashed at 10,977 points: every recovery gave the same font.
- 20,000 random outlines that cross themselves, 2,314 random pairs of outlines joined, intersected and subtracted, and the 581 regression cases: no wrong shape and no panic.
- On Windows, CI runs the save-lock tests and every other test of the workspace. The audit's own programs ran on Linux only.

**Checks and numbers.** CI is green on all three jobs ([#42](https://github.com/georgehadji/Typefaced/pull/42)), which includes every test on Windows. Coverage there: domain and application 98.82% of 13,435 lines (gate 90%), adapters 95.87% of 9,053 lines (gate 80%). The times below come from the same build as the attacks. The machine is a cloud Linux container, not the laptop of the tables above, so the times show that the budgets hold, not a gain.

| Budget | Now |
|---|---|
| Commit p95 < 8 ms | 0.184 ms (1 point), 0.220 ms (100), 0.386 ms (1,000), 0.968 ms (5,000) |
| Memory, 1,000 glyphs with 200 undo steps, < 500 MB | 8.6 MB; 30,000 glyphs: 203.7 → 205.8 MB, as before |
| Glyph table, middle replace at 30,000 glyphs, < 50 µs p95 | 2.28 µs; rename 3.98 µs |
| Full load of InriaSans-Regular (591 glyphs) < 2 s | 21.7 ms |
| Journal append and sync, p95 < 8 ms | 0.181 ms |
| G1 corpus | 80 UFOs (77 accepted) and 39 designspaces (34 accepted), as before |
| Overlap removal on the corpus | 548 cases, 0 failing, worst area error 0.00126% |

**What M2 inherits:**

- The export checks in `tf-compile` (component loops, number ranges, includes) move to `tf-qa` as checks over the engine's `Font`.
- Callers of the shape operations use `Checked<Linesweeper>`, never the bare engine, and show `BooleanError::Unreliable` to the user.
- `vendor/linesweeper` goes away once a release has the four fixes. Upstream is archived on GitHub and moved to Radicle; the faults are not reported there yet.
- Export refuses feature files outside the font's folder unless the caller names one shared folder, so the export window needs a way to pick it.
- The first command that changes a designspace must name what norad drops from it: comments, copy and mute flags, `<variable-fonts>`.

## Agent instructions (applied 2026-10-21)

The M1 plan's scope fence says only this step proposes `AGENTS.md` changes, and the user approves them. **One row already landed out of order:** Step 13 ([#29](https://github.com/georgehadji/Typefaced/pull/29)) added the CLI row. The user approved the rows below on 2026-10-21 and kept the CLI row; they are applied in `AGENTS.md`.

Commands table, rows to add (the CLI row is already on `main`):

| Task | Command |
|---|---|
| CLI: summary or conversion of a `.ufo`, `.designspace` or `.typefaced` (the output extension picks the format) | `cargo run -p tf-cli -- info <path> [--json]` · `cargo run -p tf-cli -- convert <input> <output> [--force]` *(on `main` since #29)* |
| Corpus-backed `tf-io` tests: G1 round trip of every corpus UFO and designspace, full-load timing (after `corpus fetch`) | `cargo test -p tf-io --release -- --ignored --nocapture` |
| Corpus-backed boolean regression (after `corpus fetch`) | `cargo test -p tf-boolean -- --ignored --nocapture` |
| Model benchmarks (glyph table, kerning; 50 µs gates) | `cargo bench -p tf-model` |
| Engine gates (commit p95 < 8 ms; memory) | `cargo bench -p tf-engine --bench commit` · `cargo bench -p tf-engine --bench memory` |
| Boolean timings (no budget) | `cargo bench -p tf-boolean` |
| Journal append + sync timing | `cargo bench -p tf-io --bench journal` |

*CI* section:
- `windows`: after the tests, also the model benchmarks and the engine commit and memory gates.
- A new bullet: `corpus` (ubuntu-latest): `cargo xtask corpus fetch` (cached), then `cargo test -p tf-io --release -- --ignored --nocapture`.

## Next blueprint (proposal)

Once the user has reviewed this report and the Step 14 PR is merged, run `/ecc:blueprint typefaced "M2 build pipeline"` in a fresh session. Its scope is §14's M2 row, starting with the carry-over items above: the norad upgrade with a G1 re-run, and a `FontCompiler` port fed by the engine. Nothing has been started.
