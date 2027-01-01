# Blueprint: Typefaced M1 fixes — the 2026-12-31 bug audit

**Status: COMPLETE.** The user accepted the plan and every proposed default on 2026-12-31. The result is in [m1-exit.md](../docs/milestones/m1-exit.md), section *Bug audit after M1*.

**Objective.** Fix the 19 bugs of the bug audit of 2026-12-31, a boolean hang found while planning, and the Linux clippy failure, inside the architecture of `docs/implementation-plan.md`. When this plan is done:
- no open, save or crash loses or silently changes a user's work;
- no crafted file crashes the process or exhausts memory through a path the audit found;
- every export either is correct or fails with a reason and a suggested fix.

| | |
|---|---|
| Created | 2026-12-31, against `main` at `0d0a52c` |
| Scope | The audit's bugs only. M2 (build pipeline) has its own blueprint, in open PR #31; see *Relation to M2*. |
| Mode | Branch / PR / CI for every step, as in M1 |
| Steps | 12 · longest chain of 6 steps (1 → 2 → 4 → 7 → 8 → 12) · up to 5 steps in parallel |
| Source documents | `docs/implementation-plan.md` §4.2 (layers), §4.3 (paradigms and patterns), §5.1, §5.2, §5.10–5.13, §5.17–5.18, §10.1 (errors), §10.4 (budgets), §11.1 (threat model), §12 (quality), R10, R16. ADRs 0003, 0005, 0006, 0008, 0009. `plans/typefaced-m1-headless-engine.md` (deviations 1–22, gate G10). |
| Reproductions | The audit's own programs are not in this repository. Each step turned its own into a regression test. |

## How to use this plan

- **One step per session and per pull request.** A fresh agent needs *Design rules*, *Gates*, *Conventions* and the step's own section.
- **Prompt:** `Execute Step N of plans/typefaced-m1-fixes.md, including commit, push and PR.`
- **Before you start:** every step in *Depends on* is DONE, and every gate the step names is answered in the *Change log*. If not, ask the user and stop.
- **This file stayed out of the repo until Step 12.** The repo is public, and the plan described bugs that were still open.
- **When you finish:** set your row to `DONE (#PR)`.
- **Consent.** Asking for a step covers its commits, branch push and PR. Merging, posting on public trackers, editing `AGENTS.md` and anything marked **GATE** each need a separate yes.

## Status

| Step | Title | Bugs | Depends on | Tier | Size | Status |
|---|---|---|---|---|---|---|
| 1 | Linux lint and test coverage in CI | clippy | — | default | S | DONE (#32) |
| 2 | `tf-io`: atomic writes and the save lock | **1**, 13, 17 | 1 | strongest | L | DONE (#33) |
| 3 | `tf-io`: limits on nesting and package names | 5, 6 | 1 | default | M | DONE (#34) |
| 4 | `tf-engine`: a journal that survives saves | **2**, 16 | 2 | strongest | L | DONE (#35) |
| 5 | `tf-model`: value rules for text and numbers | 12, 19 | 1 | default | M | DONE (#36) |
| 6 | `tf-compile`: preflight before fontc | 4, 7, 14, 19 (export) | 5 | strongest | L | DONE (#37) |
| 7 | `tf-ports`/`tf-io`: save rules and loss reports | 9, 10, 11 | 3, 4 | default | M | DONE (#38) |
| 8 | `tf-cli`: a shell that never panics | 9 (CLI half), 18 | 7 | default | S | DONE (#39) |
| 9 | `tf-boolean`: checked results | 3, 20 | 1 | strongest | M | DONE (#40) |
| 10 | `tf-ai-host`: egress rule by position | 8 | 1 | strongest | S | DONE (#41) |
| 11 | `@typefaced/ai`: every stop reason has an outcome | 15 | — | default | S | DONE (#42) |
| 12 | Re-run the audit and close | all | 2–11 | strongest | S | DONE (#43) |

**Tier:** `strongest` where a mistake loses data or opens a security hole; `default` otherwise. **Size** is relative (S, M, L).

**If only a few can be done now:** Steps 1, 2 and 4 fix both critical bugs. Bugs 3, 8 and 20 have no caller in the app today, so Steps 9 and 10 must land before the first feature that uses them, not before anything else.

## Dependency graph and waves

```mermaid
flowchart LR
  S1["1 CI on Linux"] --> S2["2 Atomic writes, save lock"]
  S1 --> S3["3 Load limits"]
  S1 --> S5["5 Value rules"]
  S1 --> S9["9 Boolean checks"]
  S1 --> S10["10 Egress rule"]
  S2 --> S4["4 Journal across saves"]
  S5 --> S6["6 Compile preflight"]
  S3 --> S7["7 Save rules, loss reports"]
  S4 --> S7
  S7 --> S8["8 CLI"]
  S11["11 AI outcomes"] --> S12["12 Re-run the audit"]
  S6 --> S12
  S8 --> S12
  S9 --> S12
  S10 --> S12
```

| Wave | Steps | Shared files to watch |
|---|---|---|
| A | 1, 11 | none |
| B | 2, 3, 5, 9, 10 | 2 and 3 both edit `tf-io/src/package.rs` (the writer; `Names`). 3 and 5 both touch the `tf-io` load path. Merge 2 first, then rebase. |
| C | 4, 6 | none |
| D | 7, then 8 | `tf-engine/src/engine.rs` (after 4), `tf-cli/src/main.rs` |
| E | 12 | — |

## Design rules: paradigm and patterns per module

Each fix uses the paradigm that §4.3 already gives its module. No step adds a crate, a layer or a new wire error code.

| Module (layer) | Paradigm (§4.3) | Patterns used here | Fixes |
|---|---|---|---|
| `tf-model` (domain) | Immutable, value-oriented DDD | **Specification** as pure functions, checked at the aggregate boundary: one rule, used by reducers, load and export | 12, 19 |
| `tf-geometry` (domain) | Pure functions, data-oriented | **Strategy** port `BooleanEngine`, unchanged except for one error variant; a pure scanline comparison | 3 |
| `tf-ports` (application) | Hexagonal ports | **Result object** carrying a **Notification**: `Saved { session, warnings }` | 9 |
| `tf-engine` (application) | Functional core, actor shell | **Event sourcing** (append-only journal) with a **Memento** base; Actor stays the only writer; Reducers stay pure | 2, 16 |
| `tf-io` (adapter) | Imperative shell around pure mappers | **Template Method** (one atomic writer), **RAII guard** (save lock), **Command–Query Separation** (a load never deletes), **Anti-Corruption Layer** (limits before parsing), **Notification** (loss report) | 1, 5, 6, 9, 10, 11, 13, 17 |
| `tf-compile` (adapter) | Imperative adapter | **Chain of Responsibility** of pure rules behind the existing **Facade**; **Proxy** for include paths | 4, 7, 14, 19 |
| `tf-boolean` (adapter) | Adapter | **Decorator** that checks results; ordered **Strategy** fallback | 3, 20 |
| `tf-ai-host` (adapter) | Security proxy | **Visitor** that knows its position; fail closed | 8 |
| `tf-cli` (driver) | Imperative shell | **Composition Root**, **Facade**; errors turned into exit codes in one place | 9, 18 |
| `@typefaced/ai` | Async orchestration | **State Machine** with an exhaustive transition function | 15 |

**Allowed new edges:** `tf-compile` → `tf-model` (adapter → domain; Step 6, for the shared rules). Every other dependency stays as `cargo xtask check-deps` has it today.

## Scope fence

Not in this plan: a parse-time limit (M1 deviation 8), the norad 0.19 upgrade (M2, R16), journal compaction and the recovery user interface (M4), per-session repository locks (M3/M4), a designspace writer (M7), and the `FontCompiler` port (M2). Step 4 does pull three M3/M4 carry-over items forward because bug 2 needs them: reopening a recovered document's source, the journal restart, and unique temporary names (Step 2).

## Relation to M2

The M2 blueprint (`plans/typefaced-m2-build-pipeline.md`, PR #31, open since 2026-10-21) touches the same modules. The first draft of this plan missed it. Rules for both:

| This plan | M2 | Rule |
|---|---|---|
| Step 3 (nesting check) | Step 2, norad 0.19 | Independent. The check runs before norad, whichever version. If M2 Step 2 lands first, use its `quick-xml`. |
| Step 5 (`tf-model` rules) | Step 2, designspace types become `f64` | Either order; the second one rebases. |
| Step 6 (preflight) | Step 3, `FontCompiler` port; Step 4, `tf-qa` checks | Step 6 lands first and protects the path API, which M2 keeps for tests and tools. M2 Step 4 then moves the component, number and include rules into `tf-qa` checks over the engine's `Font` instead of writing them again. M2 lists neither component loops, number ranges nor includes among its checks today. |
| Step 7 (`FontRepository` returns warnings) | Steps 3 and 10 use the repository | Land Step 7 first; otherwise M2 adapts one signature. |
| Step 9 (checked booleans) | Step 6, `tf-ops` removes overlaps | Step 9 must land **before** M2 Step 6. It is the first caller. |

## Gates

Answered by the user on 2026-12-31: every gate takes its proposed default. F6 still needs a yes to the text of the report before it is posted.


| Gate | Step | Decision | Proposed default |
|---|---|---|---|
| **F1** | 4 | How recovery works after a save | **Keep the whole journal and a private copy of the font as first opened.** Replaying makes the same calls as before, so IDs, counters, undo and sandboxes all come back. Cost: disk space for one copy of the font per open document, written at the first save, and a journal that grows until the document closes. *Alternative:* restart the journal at each save with a checkpoint of IDs and counters. It is smaller on disk, but undo steps and sandboxes from before the save cannot be replayed, so they would be dropped at every save. Amends ADR-0003 and M1 deviation 22(a) |
| **F2** | 2 | Where the save lock lives | **A per-user folder** (`%LOCALAPPDATA%\Typefaced\locks`; the XDG state folder on Linux; `~/Library/Application Support` on macOS). Nothing appears next to the fonts or in their Git repositories. It does not cover two computers on one network share; there the rule "a load never deletes" still prevents data loss. *Alternative:* a lock file next to the font |
| **F3** | 6 | What export does with a coordinate, width or component TTF cannot hold | **Refuse, listing every problem and a fix.** *Alternative:* clamp and warn |
| **F4** | 5 | A UFO that already has `unitsPerEm` 0 or control characters in its text | **Open it with a warning**; the commands refuse such values and export refuses the em size. Numbers that are not finite (NaN, infinity) are refused on load, because NaN never equals itself and the document would always look unsaved |
| **F5** | 1 | Two `AGENTS.md` lines: clippy and tests on Linux (*CI* section) | Yes |
| **F6** | 9 | Report the wrong shapes and the hang to linesweeper's maintainer | Yes, with the shapes only (no project details). Posted only after the user approves the text |
| **F7** | 3, 6 | Licences: `quick-xml` (MIT) in `tf-io` and `fea-rs` `=1.0.0` (MIT/Apache-2.0) in `tf-compile` become direct dependencies. Both are already in `Cargo.lock` | Accept if `cargo deny check` passes; if it does not, stop and ask |

## Conventions

As in the M1 plan, with these values:
- Branch `fix/<step>-<slug>`; one squash-merged PR per step; PR title a conventional commit; no attribution trailers.
- PR body: Summary; How verified; ADRs touched; Follow-ups.
- **Test first.** The first commit of a step adds the failing regression test, named after the behaviour. The PR body shows it failing before the fix and passing after it.
- A decision that changes an ADR is a dated amendment section in that ADR, in the same PR. The original decision text is not rewritten.
- `CONTEXT.md` files change in the same commit as the files they describe.
- Messages name the file or glyph, the problem and what the user can do.

**Invariants** (every step, before its PR; build the WASM kernel and the frontend first, as `AGENTS.md` says):

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm lint && pnpm typecheck && pnpm test:ci
cargo xtask check-deps && cargo xtask context check
cargo deny check && cargo xtask licenses-npm && cargo xtask coverage
```

Steps 2, 3, 5 and 7 also run `cargo test -p tf-io --release -- --ignored --nocapture` (G1 round trip) after `cargo xtask corpus fetch`; Step 6 runs `cargo test -p tf-compile -- --ignored`; Step 9 runs `cargo test -p tf-boolean -- --ignored --nocapture`; Steps 4 and 5 run the engine benchmarks.

---

## Step 1 — Linux lint and test coverage in CI

| | |
|---|---|
| Depends on / parallel with | — / 11 |
| Branch · PR title | `fix/01-linux-ci` · `ci: lint and test the engine crates on Linux` |
| Gate | F5 |

**Context.** Clippy with `-D warnings` fails on Linux: an unused `mut` at `crates/tf-io/src/limits.rs:461`, and Windows-only imports and helpers in the tests of `apps/desktop/src-tauri/src/lib.rs:83-114`. CI runs clippy on Windows only. Steps 2 and 7 change behaviour that differs between file systems, so Linux has to be checked first.

**Tasks**
1. Put `#[cfg(windows)]` on the Windows-only items themselves. Do not use `#[allow]`.
2. In the `gates` job, add `cargo clippy --workspace --exclude typefaced-desktop --all-targets --locked -- -D warnings`.
3. Run the `tf-cli` tests in the `gates` job. The coverage run there already tests the domain, application and adapter crates on Linux (found while doing this step; the draft asked for more).
4. After F5: update the *CI* section of `AGENTS.md`.

**Exit.** Clippy is clean on both systems, and a deliberate unused `mut` on a throwaway branch fails `gates`.
**Rollback.** Revert; no product code changes.

---

## Step 2 — `tf-io`: atomic writes and the save lock (bugs 1, 13, 17)

| | |
|---|---|
| Depends on / parallel with | 1 / 3, 5, 9, 10 |
| Branch · PR title | `fix/02-atomic-save` · `fix: make saves safe against readers, crashes and planted links` |
| Gate | F2 |

**Context.** Three faults in one mechanism.
- **Bug 1.** Every load calls `recover()` (`ufo.rs:93`, `:501`), which deletes `.tf-tmp` and `.tf-done`. If another process is saving, the recursive delete follows the renamed folder and removes the new font's files. In the audit, 5 of 6 saves became unopenable while another process kept reading.
- **Bug 13.** `norad` writes the UFO without syncing it. Only 4 of 10 files are flushed before the old copy is deleted.
- **Bug 17.** Temporary names are predictable and `File::create` follows a planted link (`package.rs:396,408`, `designspace.rs:311-312`, `incremental.rs:216-218`).

**Design**
- **Template Method: `src/atomic.rs`.** One module owns *create → write → sync → rename → sync the folder*, and the three hand-written copies go away.
  - `AtomicFile` opens `<name>.<uuid>.tf-tmp` with `create_new`, so an existing file or link is an error. It is a small **typestate**: only a synced file has `commit()`. Dropping it without a commit deletes its own temporary file and nothing else.
  - `commit_dir(tmp, target)` does the same for a UFO folder: sync every file below `tmp`, then its folders, then swap. Windows needs a write handle to flush a file and has no folder sync, so that part is `cfg`-specific.
  - Temporary names keep their suffix, so `SAVE_SIBLINGS` in `package.rs` still recognises them.
- **RAII guard: `src/lock.rs`.** `SaveLock::shared(path)` for loads and `SaveLock::exclusive(path)` for saves, on `std::fs::File::lock_shared`/`lock` (in the standard library; no new dependency).
  - The lock file's name is a fixed 64-bit FNV-1a hash of the canonical path. A collision only makes two saves wait for each other. Do not use `DefaultHasher`: its output may change between Rust versions.
  - The operating system releases the lock when a process dies, so there are no stale locks. Lock files are never deleted.
  - Only the public entry points take locks, a designspace takes its own and its masters' in sorted order, and waiting ends after 10 s with an error that says another save is running.
  - If the lock folder cannot be written, a load continues without a lock and a save fails.
- **Command–Query Separation.** `recover()` is split:
  - *Load* deletes nothing. If the target is missing and a `.tf-old` UFO exists, it takes the exclusive lock, checks again, and only then renames `.tf-old` back.
  - *Save*, under the exclusive lock, removes leftovers of its own target that are older than 24 hours. The age limit protects a save running on another computer.
- The lock folder is passed to `Repository::new` by the composition roots (`tf-cli` now, the desktop shell in M3). `tf-io` never reads environment variables.

**Tasks**
1. Tests: a child process loads in a loop while the test saves a 1,500-glyph UFO 20 times; after each save the font loads and every file is present. A planted link at a temporary path is not followed. A leftover `.tf-tmp` survives a load. A missing target with `.tf-old` is restored once with two loaders racing. The rename-failure tests of M1 still pass.
2. A fault-injection test for order: the file-system calls go through the same kind of injected closure as `Rename` today, and the test asserts that every file is synced before the first rename.
3. `atomic.rs`, `lock.rs`, then move `ufo.rs`, `designspace.rs`, `incremental.rs` and `package.rs` onto them.
4. Measure a full save of the 1,510-file UFO before and after. If syncing makes it more than 2 s slower, sync from a few scoped threads and record both numbers in the PR.
5. Amend ADR-0005: loads never delete; the lock; the order of syncs.

**Verification.** `cargo test -p tf-io`; the audit's `race.py` and `race2.py` against the new build; the G1 corpus run; the same tests on Windows CI, where renaming a folder with open files fails and must be retried.
**Exit.** 20 of 20 saves intact with a reader looping; every written file synced before the old copy goes; no `File::create` left in the save paths of `tf-io`.
**Rollback.** Revert the PR; the on-disk formats do not change.

---

## Step 3 — `tf-io`: limits on nesting and package names (bugs 5, 6)

| | |
|---|---|
| Depends on / parallel with | 1 / 2, 5, 9, 10 |
| Branch · PR title | `fix/03-load-limits` · `fix: bound nesting depth and package entry names on load` |
| Gate | F7 (`quick-xml`) |

**Context.**
- **Bug 5.** 200,000 nested arrays (3 MB) in `lib.plist` or a `.glif` overflow the stack in `plist` or norad. A stack overflow aborts the process and cannot be caught.
- **Bug 6.** `Names::add` (`package.rs:649`) stores the full text of every prefix of every entry name, so a 124 KB package uses 1.8 GB.

**Design**
- **Anti-Corruption Layer.** `limits.rs` already refuses bad input before norad sees it, so both rules go there and use `IoError::LimitExceeded` (`E_LIMIT_EXCEEDED`).
- **Nesting.** `check_xml_depth(bytes, MAX_XML_DEPTH = 128)` is a loop over `quick-xml` events with a counter, never recursive. It runs on every `.plist`, `.glif` and `.designspace` before any other parser. 128 is also `serde_json`'s recursion limit, so a value that a command can carry can be saved and loaded again.
- **One format.** UFO 3 property lists are XML. A binary or ASCII property list is refused as `E_UFO_MALFORMED`; it would otherwise pass around the XML check.
- **Entry names.** First refuse names longer than 1,024 bytes or deeper than `MAX_DEPTH`. Then replace the prefix map with a **tree**: a node per path component, keyed by parent and lower-case component. Memory then grows with the size of the names, not with length times depth.

**Tasks**
1. Tests: 200,000 levels in `lib.plist`, `fontinfo.plist`, `layerinfo.plist`, a `.glif` lib and a designspace lib, each run on a thread with a 512 KB stack; depth 128 loads and 129 does not; a binary plist is refused; the audit's two packages are refused; the existing collision tests pass unchanged; a property test compares the tree with the old map on random short names.
2. Implement. Use the newest `quick-xml` in `Cargo.lock` (0.42), not 0.38, which has two open advisories.
3. Measure the corpus load time. The 2 s full-load budget (§10.4) still holds; report the change.

**Exit.** Every file from the audit gives an error in under a second, and peak memory for the 484 KB package stays below 50 MB.
**Rollback.** Revert; no format change.

---

## Step 4 — `tf-engine`: a journal that survives saves (bugs 2, 16)

| | |
|---|---|
| Depends on / parallel with | 2 / 6 |
| Branch · PR title | `fix/04-journal-across-saves` · `fix: recover documents that were saved` |
| Gate | F1 |

**Context.** `Actor::saved` (`engine.rs:590`) clears the journal and starts it again from the saved file. The live document keeps its undo history, sandboxes, transaction and sandbox counters and glyph IDs. A replay starts with none of them, and the reloaded font numbers its glyphs by name (`mapping.rs:607`). So recovery fails after an undo, a second transaction or a merge, and after creating or renaming a glyph it changes **the wrong glyph**. Clearing also leaves a moment with neither the old journal nor a new one.
**Bug 16:** `serde_json` rounds some floats differently when it reads them back.

**Design (F1 default).** ADR-0003 already describes event sourcing: an append-only journal, and the same `apply` for live calls and replay. The save is what breaks it, so the save stops being special.
- **The journal is never cleared by a save.** A save appends a record, `Op::Saved { path }`. Replaying it changes no font data; it only sets the document's path and the state that `doc.close` compares with.
- **Memento base.** The replay needs the font as it was first opened, and a save overwrites that file. Before the first save, the actor writes `files.saved` (that font, still in memory) into the recovery folder through the existing `FontRepository::save_as`, closes the session that returns, and appends `Op::Base { path }`. No new port and no serde on the model (M1 deviation 5 stands).
  - It reloads with the same glyph IDs because a load numbers glyphs by name and this font came from a load.
  - A new document needs no base: its template is code. A document that never saved needs none either: its source is untouched.
- **Order of writes:** base (synced by Step 2) → `Base` record → the save → `Saved` record. A crash between any two leaves a journal that replays.
- **A failed base never blocks the user's save.** The save goes on, the journal stops, and the existing `JournalFailed` event says that recovery is off.
- **Recovery.** `journal::initial(lines)` says what to load: the base, the source, or the template. `Engine::recover` takes the repository's `Loaded` for it, so a recovered document can be saved again (an M3/M4 carry-over). If a save already happened, the document saves to the last `Saved` path.
- `FORMAT` becomes 2. A format 1 journal is refused with the existing message; the shipped programs have never written one to disk (`tf-cli` uses `MemoryJournal`, and the desktop shell opens no documents yet).
- **Bug 16.** Turn on `serde_json`'s `float_roundtrip` in the root `Cargo.toml`.
- `doc.close` still clears the journal, and now also deletes the base.

`// ponytail:` the journal grows until the document closes. Compaction (a new base when the undo stack no longer reaches back) belongs to M4's periodic snapshots.

**Tasks**
1. Tests, all through a real `Repository` and `FileJournal`: the audit's five cases (undo after a save; a second transaction; a sandbox open across a save; create then edit; rename then edit). In each, the recovered font, revision, undo labels and next IDs equal the live document's.
2. A property test: random commands with saves, save-as, undo, sandboxes and transactions in between. Stop after every record, recover, compare. Seed it with the audit's fuzzer.
3. A crash test for each gap in the order of writes, with a store and a repository that fail on demand.
4. 100,000 random `f64` values survive a journal round trip bit for bit.
5. Implement `Op::Base` and `Op::Saved`, `initial`, and the change to `saved()`.
6. Amend ADR-0003, and add a pointer to M1 deviation 22(a).

**Verification.** `cargo test -p tf-engine -p tf-io -p tf-cli`; `cargo bench -p tf-engine --bench commit` (p95 < 8 ms) and `--bench memory`; `cargo bench -p tf-io --bench journal`.
**Exit.** 1,000 random sessions with saves recover with no difference.
**Rollback.** Revert. Journals of format 2 are then refused, not misread.

---

## Step 5 — `tf-model`: value rules for text and numbers (bugs 12, 19)

| | |
|---|---|
| Depends on / parallel with | 1 / 2, 3, 9, 10 |
| Branch · PR title | `fix/05-value-rules` · `fix: refuse values that no font file can hold` |
| Gate | F4 |

**Context.** `font.setInfo` accepts characters that XML 1.0 cannot contain (U+0000, U+0001, U+FFFE), and the saved UFO is then unreadable for other tools. It also accepts `unitsPerEm` 0, and a UFO with 0, infinity or NaN loads without a word. The error appears only at export.

**Design**
- **Specification.** Three pure functions in `tf-model/src/validate.rs`, next to `check_lib` and `check_font_info`:
  - `check_text(&str)`: every character is in XML 1.0's `Char` set;
  - `check_finite(f64)`;
  - `check_units_per_em(f64)`: finite and greater than 0. The OpenType range 16–16,384 is an export rule (Step 6), not a model rule.
- **Who calls them.** The reducers refuse with `E_INVALID_FIELD`. The aggregate boundary (`check_glyph_layer`, `check_font_info`) refuses numbers that are not finite, which also covers a transform that overflows. `Font::warnings()` gains two variants for text and em size, so a load reports them through the `Loaded::warnings` that exists.
- `fontinfo` stays a map of `LibValue`. A `UnitsPerEm` newtype would need a special case in every generic key path, for a value that F4 lets a loaded file hold.

**Tasks**
1. Tests: each forbidden character in `font.setInfo`, a kerning group, a glyph note and `features.setCode`; em size 0, −1 and 0.5; `nan` and `inf` in a `.glif` coordinate, an advance, an anchor, a guideline, a transform, `fontinfo` and kerning; a file with em size 0 opens with one warning.
2. Go through the commands in `tf-commands` that take free text or floats, and list in the PR which rule each now uses.
3. Implement; run the corpus: no corpus font may gain an error.

**Verification.** `cargo test -p tf-model -p tf-engine -p tf-io`; the model and commit benchmarks (the finite check runs on every edited layer).
**Exit.** A property test: any font that the commands can build saves to a UFO that Python's `plistlib` reads (the audit's `files.py`; run by hand, result in the PR).
**Rollback.** Revert.

---

## Step 6 — `tf-compile`: preflight before fontc (bugs 4, 7, 14 and 19 at export)

| | |
|---|---|
| Depends on / parallel with | 5 / 4 |
| Branch · PR title | `fix/06-compile-preflight` · `fix: check a source before fontc compiles it` |
| Gates | F3, F7 (`fea-rs`) |

**Context.** `compile_to_ttf` hands the source straight to fontc.
- **Bug 4.** A component loop, or a 6,000-long chain, overflows the stack and aborts the process, so `catch_unwind` does not help. Doubling components 24 levels deep takes 4.7 s. `source.rs` has a loop check, but it runs after fontc.
- **Bug 7.** TTF export silently writes 32,767 for 40,000, 65,535 for a 70,000 width, 0 for NaN or a width of −50, and an empty glyph for a missing component base.
- **Bug 14.** `include(/etc/passwd);` makes the compiler read that file and show its first line.

**Design**
- **Chain of Responsibility.** §5.13 asks for a preflight chain where every failure suggests a fix. New module `src/preflight.rs`: `trait Rule { fn check(&self, project: &Project, out: &mut Vec<Finding>) }`, with `Finding { source, glyph, problem, fix }`. All rules run, so the user sees every problem at once, and `CompileError::Preflight(Vec<Finding>)` carries them. The existing **Facade** calls it first for TTF **and** OTF.
- `Project` is a read-only view: the masters, their default layers and their feature files, loaded once with norad after the Step 3 limits have passed. They are pure functions of `Project`, so M2 Step 4 can move them into `tf-qa` checks over the engine's `Font` (see *Relation to M2*).
- **Rules**
  1. *Components* — a loop, a depth over 64, a missing base, and more than 1,000,000 expanded points. An iterative walk with memoised counts and saturating addition, so 24 doublings cost 24 additions.
  2. *Numbers* — `tf-model`'s `check_finite`; coordinates and component offsets, also after expansion, within −32,768…32,767; advance widths within 0…65,535; em size within 16…16,384.
  3. *Includes* — parse the feature code with `fea-rs` and a `ConfinedResolver`, a **Proxy** around file access. It canonicalises each path, links included, and refuses anything outside the project folder: the folder that holds the designspace, or the UFO's parent for a single UFO (where the UFO specification resolves includes). An error names the path as written and never quotes file contents.
- `Decomposer` in `source.rs` keeps its own checks: `SourceOutlines` is public and is called without the facade.
- **Known limit, stated in the module docs:** a file that changes between the check and the compile is not covered. M2's temporary source folder closes that.

**Tasks**
1. Tests, each for TTF and OTF: a self-reference, a two-glyph loop, a 6,000-long chain, 24 doublings (under 100 ms), a missing base in the default and in a sparse master, every number in bug 7, a scaled component that overflows, `include` with an absolute path, `../..`, and a link that leaves the project; and one source with five problems reports five.
2. Test first whether kerning values and font metrics are clamped in the same silent way. If they are, add them to rule 2; if not, say so in the PR.
3. Implement; replace the overlapping OTF-only checks where a rule now covers them.
4. Run the corpus. It has families that share a feature file. If a legitimate include leaves the project folder as defined above, stop and ask instead of widening the rule.
5. Amend ADR-0006.

**Exit.** Every source from the audit's `comp.py` returns findings, no process aborts, and the compiled bytes of the corpus do not change.
**Rollback.** Revert; no format change.

---

## Step 7 — `tf-ports`/`tf-io`: save rules and loss reports (bugs 9, 10, 11)

| | |
|---|---|
| Depends on / parallel with | 3, 4 / — |
| Branch · PR title | `fix/07-loss-reports` · `fix: tell the user what a save cannot keep` |

**Context.**
- **Bug 9.** Saving a designspace as `.ufo` drops its instances and extra files; saving a package as `.ufo` drops `assets/` and `ai/`. Nothing says so. A designspace load returns no notes at all (`repository.rs:146`).
- **Bug 10.** Glyph names such as `com0`, `lpt0` or `conin$` save as files that our own load then refuses.
- **Bug 11.** On Linux, `Bold.ufo` and `bold.ufo` are merged into one master (`designspace.rs:98`, `:225`).

**Design**
- **Result object with a Notification.** `FontRepository::save` returns `Vec<String>` and `save_as` returns `Saved { session, warnings }`. The actor turns each into the existing `Event::Warning`, so the wire types and TypeScript bindings do not change. The port is ours and has one real implementation, so the signature changes without a compatibility layer.
- `tf-io` gets a pure function `losses(from: &Entry, to: Format) -> Vec<String>`, one line per kind of loss with names or a count. A warning does not stop the save: the source file is untouched.
- **"A save never writes what a load refuses."** The package save has this rule; the UFO save now gets it too. After the shadow font is updated and before anything is written, every new glyph file and layer folder name passes `check_name`. A failure is `E_SAVE_FAILED`, naming the glyph and asking for a rename. norad chooses these names and keeps them private (gate G10), so changing the name instead would mean patching `contents.plist` behind its back.
- **Identity.** Two master filenames are the same UFO when they resolve to the same folder (`std::fs::canonicalize`), not when their lower-case text matches. That is right on every file system. If two different masters differ only in case, the load adds a warning that the project will not open on Windows.

**Tasks**
1. Tests: each loss in the list above, for both `save` and `save_as`; no warning for a conversion that loses nothing; the six names of bug 10, as a glyph and as a layer; two masters that differ in case (Linux), and one master named in two spellings (Windows and macOS).
2. Implement; update `Fake` in `tf-engine/src/files.rs`.
3. Collect each master's `unlisted` notes in a designspace load.

**Exit.** A property test: every font that saves without an error loads again.
**Rollback.** Revert this step together with Step 8.

---

## Step 8 — `tf-cli`: a shell that never panics (bugs 9, 18)

| | |
|---|---|
| Depends on / parallel with | 7 / — |
| Branch · PR title | `fix/08-cli-shell` · `fix: report warnings and output errors in the CLI` |

**Context.** `convert` throws away the load warnings (`main.rs:155`). `print!` panics on a closed pipe or a full disk, and `std::env::args()` panics on an argument that is not UTF-8.

**Design.** `main` stays the **Composition Root** and the only place that maps results to exit codes. `run` returns `Report { text, warnings }`.
- Arguments come from `args_os`. The `FontRepository` port takes `&str`, so a path that is not UTF-8 is a usage error (exit 2) that shows the path lossily.
- Output uses `writeln!` on a locked `stdout`, and is flushed. A closed pipe ends quietly with exit 0, as `typefaced info x | head` expects. Any other write error goes to `stderr` with exit 1.
- Warnings go to `stderr`, one per line, prefixed `warning:`. The exit code stays 0, and `--json` output stays valid.

**Tasks.** Tests run the real binary: `convert` prints load and save warnings; a closed pipe; `/dev/full` (Linux); an argument that is not UTF-8 (Unix). Then implement.
**Exit.** No `print!`, `println!` or `env::args()` in the crate.
**Rollback.** Revert.

---

## Step 9 — `tf-boolean`: checked results (bugs 3, 20)

| | |
|---|---|
| Depends on / parallel with | 1 / 2, 3, 5, 10 |
| Branch · PR title | `fix/09-boolean-check` · `fix: never return a wrong boolean shape` |
| Gate | F6 |

**Context.**
- **Bug 3.** linesweeper 0.4.0 returns a wrong shape for some self-crossing cubic contours.
- **Bug 20 (found while planning).** One small path never returns: `M100,400 Q150,300,200,200 Q150,300,100,400 L200,400 Q0,400,400,0 Z M0,0 C400,400,100,0,100,400 L200,400 Z`. It was [reported publicly](https://github.com/storytold/figcraft/issues/3978) for 0.4.0 and 0.5.0, and both versions gave no result in 8 s here.
- No product code calls the engine yet.

**Measured while planning** (400 random cubic contours, errors over 2 units; `audit/repro/linesweeper-compare` and `bool2.rs`):

| Variant | Wrong shapes |
|---|---|
| 0.4.0 as used today | 32 |
| 0.4.0 with its strict mode (`contours_correct`) | 30 |
| 0.5.0, default / strict | 32 / 30 |
| 0.4.0, cubics split at their extrema | 15 |
| 0.4.0, cubics split in halves | 1 |
| **0.4.0, cubics split in quarters** | **0** |

Splitting every segment into quarters also ends the hang (0.4 ms). So an upgrade does not help, and splitting does, at the price of extra points.

**Design** (revised 2027-01-01, see the change log)
- **A changed copy of the library.** `vendor/linesweeper` is 0.4.0 with four fixes: two for wrong results, two that turn an endless loop into an error. `[patch.crates-io]` puts it in place. The user chose this on 2027-01-01.
- **Decorator.** `Checked<E: BooleanEngine>` implements `BooleanEngine` around `Linesweeper` and is the type that callers get.
- **Ordered Strategy.** (1) The input as it is. (2) x and y swapped. (3) Segments split in quarters. After each, compare the result with the input; return the first that matches, else `BooleanError::Unreliable`.
- **The comparison** is the pure function `boolean_deviation` in `tf-geometry`: 256 scanlines, the widest mismatch away from an input edge, at most 0.1 unit. The test oracle stays separate and stronger.
- **No threads and no clock**, so a result is the same on every machine and no rule about journaling outlines is needed.

**Tasks**
1. Tests: the smallest wrong shape from the audit; 2,000 seeded random cubics against the test oracle, with no wrong result returned as `Ok`; the hanging path returns within 3 s; the 581-case corpus gives byte-identical output, which proves that the check raises no false alarm.
2. Move the scanline comparison into `tf-geometry`; write `Checked`.
3. Choose the number of scanlines: the smallest that catches every failure in task 1. Record the cost with `cargo bench -p tf-boolean`.
4. Amend ADR-0008 with the table above. After F6: report both cases upstream.

**Exit.** No wrong shape is returned as `Ok` in any test, and no call takes longer than 3 s in any test.
**Rollback.** Revert; nothing calls the engine yet.

---

## Step 10 — `tf-ai-host`: egress rule by position (bug 8)

| | |
|---|---|
| Depends on / parallel with | 1 / 2, 3, 5, 9 |
| Branch · PR title | `fix/10-egress-position` · `fix: allow tools with a source parameter through the AI proxy` |

**Context.** The proxy refuses any `source` that is not a string or an inline object, wherever it appears (`body.rs:156`). The rule is meant for content blocks, where a `source` can make the provider fetch a URL. Six font commands have a `source` parameter (the font master), so requests that offer or replay those tools are refused.

**Design.** Keep the **Visitor**, keep it streaming, and keep it **fail closed**; only add what it knows about position.
- The walk reports *"a fetched source was found below here"* upwards instead of failing at once. The enclosing object decides, once it has seen all its keys. This is needed because `type` may come after `input` in the JSON.
- Exactly two places drop the report: `input_schema` of an entry in the top-level `tools`, and `input` of a block whose `type` is `tool_use` inside `messages[].content`. These are data for our own tools, and the provider fetches nothing from them.
- Everywhere else, known or unknown, still refuses, including a `source` inside `tool_result` content. Duplicate keys still fail everywhere, also inside the two exempt places.

**Tasks**
1. Tests: every command in the registry passes both as a tool schema and as a `tool_use` input. The test iterates over the registry, so a new command is covered automatically (`tf-commands` as a dev-dependency). Still refused: a URL source in an image, a document, a `tool_result`, and `system`; a block with `input` but another `type`; `input_schema` outside `tools`; `type` given twice; `type` after `input`; the exempt key names nested one level too deep.
2. Implement. Every existing egress test passes unchanged.
3. Check the request shapes against the documentation for the pinned SDK (`@anthropic-ai/sdk` 0.131.0; use the `claude-api` skill).
4. Amend ADR-0009.

**Exit.** 31 of 31 commands pass; the audit's `egress` program finds no new way through. Ask for a security review of this PR.
**Rollback.** Revert; the old rule is stricter.

---

## Step 11 — `@typefaced/ai`: every stop reason has an outcome (bug 15)

| | |
|---|---|
| Depends on / parallel with | — / 1 |
| Branch · PR title | `fix/11-stop-reasons` · `fix: report a cut-off AI answer as truncated` |

**Context.** `runAgent` checks for a cut-off answer only when the turn has a tool call (`agent.ts:129`). A text answer stopped by `max_tokens` or `model_context_window_exceeded` returns `done`.

**Design.** **State Machine.** One pure function, `nextStep(message, turn)`, returns either an `AgentOutcome` or "continue". It is a `switch` over `BetaStopReason` with a `never` check in the default case, so a stop reason added by an SDK upgrade fails `pnpm typecheck` instead of passing as `done`. The loop only streams text and obeys it.

| `stop_reason` | With a tool call | Without |
|---|---|---|
| `end_turn`, `stop_sequence` | `truncated` (as today) | `done` |
| `tool_use` | continue, or `iteration_limit` | `truncated` |
| `max_tokens`, `model_context_window_exceeded` | `truncated` | **`truncated`** |
| `refusal` | `refused` | `refused` |
| `pause_turn`, `compaction`, `null` | `truncated` | `truncated` |

`truncated` gains `text`, so the interface can show the partial answer and offer to continue. At run time, an unknown reason is `truncated`, never `done`. We enable neither server tools nor compaction; when one is added, its row changes to "continue".

**Tasks.** A table-driven test with one case per cell; implement; update the `#/ai-spike` page, which displays the outcome; check the meaning of each reason in the pinned SDK's documentation (`claude-api` skill).
**Exit.** `pnpm --filter @typefaced/ai test` and `pnpm typecheck` pass; deleting a case makes `typecheck` fail.
**Rollback.** Revert.

---

## Step 12 — Re-run the audit and close

| | |
|---|---|
| Depends on | 2–11 |
| Branch · PR title | `fix/12-audit-close` · `docs: close the 2026-12-31 audit` |

**Tasks**
1. Run every program in `audit/repro/` against `main` on Linux, and the race and lock tests on Windows. Record each bug as fixed, or open with its evidence.
2. Re-run the audit's engine fuzzer with saves added: 1,000 sessions, no crash, no replay difference.
3. Run all invariants, the corpus tests and the benchmarks, and compare with the numbers in `docs/milestones/m1-exit.md`.
4. Add the outcome to `m1-exit.md`, strike the carry-over items that Steps 2 and 4 closed, and list what M2 inherits: moving the preflight rules to `tf-qa`, and the upstream boolean fixes.
5. Set this plan's status to COMPLETE and add it to `plans/` in the repo, with its row in `plans/CONTEXT.md`.

**Exit.** Every bug in the table below is marked fixed, or the user has accepted it as open.

## Where each bug is fixed

| # | Severity | Bug | Step | Proof |
|---|---|---|---|---|
| 1 | Critical | Opening a UFO during a save destroys it | 2 | 20 saves with a reader looping |
| 2 | Critical | Recovery breaks after a save | 4 | Five cases and a property test |
| 3 | High | Wrong boolean shapes | 9 | 2,000 random cubics against the oracle |
| 4 | High | Component loops crash the compiler | 6 | Loop, chain and doubling tests |
| 5 | High | Deep nesting crashes the load | 3 | 200,000 levels on a small stack |
| 6 | High | A small package uses gigabytes | 3 | Peak memory below 50 MB |
| 7 | High | TTF export silently wrong | 6 | Each value, TTF and OTF |
| 8 | High | AI proxy refuses six commands | 10 | Registry-driven test |
| 9 | Medium | Silent data loss on convert | 7, 8 | One test per kind of loss |
| 10 | Medium | Saves that cannot be opened | 7 | "Whatever saves, loads" property |
| 11 | Medium | Masters differing in case are merged | 7 | Linux and Windows tests |
| 12 | Medium | Control characters make bad XML | 5 | Per command, plus `plistlib` |
| 13 | Medium | UFO save not flushed | 2 | Order-of-calls test |
| 14 | Medium | `include` reads any file | 6 | Absolute, `../..` and link tests |
| 15 | Medium | Cut-off AI answer reported as done | 11 | Table test |
| 16 | Low | Journal floats shift | 4 | 100,000 values, bit for bit |
| 17 | Low | Temporary file follows a planted link | 2 | Planted-link test |
| 18 | Low | CLI panics | 8 | Pipe, full disk, non-UTF-8 |
| 19 | Low | Bad `unitsPerEm` accepted | 5, 6 | Load, command and export tests |
| 20 | New | A boolean that never returns | 9 | Hanging path under 3 s |
| 21 | New | Feature code with Windows line ends cannot be saved again after a crash | 9 | `saves.rs` and `saved_files.rs` with `\r\n` |
| — | — | Clippy fails on Linux | 1 | `gates` job |

## Change log

| Date | Change | Reason | Approved by |
|---|---|---|---|
| 2026-12-31 | Plan drafted | Bug audit of `0d0a52c` | — |
| 2026-12-31 | Plan accepted; gates F1–F7 take the proposed defaults | "i accept" | user |
| 2026-12-31 | Added *Relation to M2*; Step 6 and Step 12 point to `tf-qa` instead of `tf-build` | The draft overlooked the M2 blueprint in open PR #31 | — |
| 2026-12-31 | Step 1, task 3: only `tf-cli` tests are added to CI | `cargo xtask coverage` already runs the other crates' tests on Linux | — |
| 2026-12-31 | The plan is added to the repo in Step 12, not before | The repo is public; the user chose "Add it after the fixes" | user |
| 2027-01-01 | Step 1 also updated `cookie`, `serde_json`, `tokio`, `url` and `zip` | New RUSTSEC advisories failed `cargo deny check` on `main` too | user (merge of #32) |
| 2027-01-01 | Step 2: the lock has a second `.gate` file per target | Without it, programs that keep loading could keep a save waiting for its whole 10 s | — |
| 2027-01-01 | Step 2: only `Repository` locks and restores; `load_ufo`, `save_ufo` and the other functions take no lock | `Repository` is the only way programs reach files, and it has the lock folder | — |
| 2027-01-01 | Step 2: files are synced one after the other. Full save of 1,500 glyphs: Linux 0.04 → 0.31 s, Windows CI 1.4 → 2.3 s | Under the 2 s limit of task 4; 8 threads gained 0.3 s there and lost 0.5 s with 200 glyphs | — |
| 2027-01-01 | Step 2: the normal test uses 200 more glyphs; the 1,500-glyph one is ignored by default and runs in the `corpus` CI job | Test time on Windows | — |
| 2027-01-01 | Step 3: package entry names may have 34 parts, not 32 | A UFO may be 32 levels deep, and in a package it lies in `masters/<name>.ufo/`; with 32, a UFO that loads could fail to save as a package | — |
| 2027-01-01 | Step 3: a `DOCTYPE` that holds declarations, text before the root element, and a property list whose root is not `plist`, `dict` or `array` are refused as well | quick-xml 0.38 (norad) and 0.42 end such a `DOCTYPE` at different places (28 million random inputs compared; no difference is left), and plist would go on to its old text format | — |
| 2027-01-01 | Step 3 measured: every audit file refused in under 0.1 s with 13 MB; full load of InriaSans-Regular 12.4 → 14.7 ms; the widest name tree the limits allow (99,000 names of 33 parts, a 21 MB package) peaks at 538 MB | Exit criteria met; memory is linear in the names | — |
| 2027-01-01 | Step 4: two new port methods, `JournalStore::new_base_folder` and `FontRepository::resume` | The store knows where the base may lie. A load gives new IDs, so the repository has to open the saved file again for a font that has IDs already; it compares the whole file with that font first | — |
| 2027-01-01 | Step 4: `Engine::recover` takes only the store and loads the base, source or template itself; the plan gave it the repository's `Loaded` | The engine then also closes the sessions it opened, and no caller can hand it the wrong font | — |
| 2027-01-01 | Step 4: the header of format 2 also has a fingerprint of the IDs and the read-only flag | A file that was never saved has no base. If another program renamed a glyph in it, a replay could change other glyphs; it is refused now | — |
| 2027-01-01 | Step 4: when the file changed after the crash, the document is recovered, `doc.save` is refused with `E_EXTERNAL_CHANGE`, and `doc.saveAs` works | Nothing of either version is lost without a choice by the user | — |
| 2027-01-01 | Step 4: a journal in memory has no base, so it ends at the first save of an opened document (`tf-cli`) | It cannot survive a crash anyway, and the CLI writes no copy | — |
| 2027-01-01 | Step 4 measured: 1,000 random sessions, each recovered after every call, without a difference; commit p95 0.74 ms at 5,000 points (gate 8 ms); 8.6 MB for 200 undo steps; journal append p95 0.19 ms | Exit criteria met | — |
| 2027-01-01 | For step 9: the property test of `tf-boolean` found one more input of bug 3 by chance (a union of circles). It fails on `main` too. The seed is not in the repository | Committing it would turn CI red until step 9. Until then the test can fail at random; a re-run is then enough | — |
| 2027-01-01 | Step 5: numbers in libs and designspaces must be finite too; a name with a forbidden character is refused with `E_INVALID_NAME`; commands that only look a name up still accept it; the feature code follows the XML rule; the texts of a designspace are not checked | A loaded bad name must stay removable; the rest follows from "no number in a font is NaN" | — |
| 2027-01-01 | Step 5: `font.setInfo`, `font.setVerticalMetrics` and `kerning.setPairs` also refuse whole numbers that do not fit in 32 bits | The new property test found that norad saves them as 2,147,483,647 | — |
| 2027-01-01 | For step 7: a UFO that already holds such a number in `fontinfo.plist` or `kerning.plist` is still saved with 2,147,483,647 in its place, without a word | Silent loss on save belongs to the loss report of step 7 | — |
| 2027-01-01 | Step 5 measured: 3,000 random documents read by Python without an error; no corpus font gains an error or warning; full load of InriaSans-Regular 16 ms before and after; commit p95 0.50 ms at 5,000 points | Exit criteria met | — |
| 2027-01-01 | Step 6: the user chose "Refuse unless you allow it" for includes outside the project folder: the caller can name one shared feature folder (`CompileOptions::shared_features`). The corpus run of task 4 raised it: Source Sans keeps shared files above its designspace's folder | Families that share files must be able to export; a downloaded font must not choose what is read | F3 |
| 2027-01-01 | Step 6 also refuses kerning, metrics, anchors, panose, gasp and bit numbers a font cannot hold, and outlines more than 32,767 wide or high | Task 2 found kerning and metrics clamped; a test found that a longer step between two points wraps around and breaks the TTF outline | F3 |
| 2027-01-01 | Step 6 does not check XML nesting: `tf-compile` may depend on `tf-model` only, and callers open a source through `tf-io` first. Stated in the module docs | Plan's allowed edges | — |
| 2027-01-01 | Step 6 measured: all sources of `comp.py` return findings, none aborts; 162 of 165 corpus exports are byte-identical, 1 varies from run to run with the old code too, 2 need the shared folder and are then identical; InriaSans-Regular 47 ms instead of 39 ms | Exit criteria met | — |
| 2027-01-01 | For M2/M3: the export window needs a way to pick the shared feature folder | Follows from the choice above | — |
| 2027-01-01 | Step 7: `losses` takes the font and what the target has a place for, not the old entry. `save` in place only reports files it drops, since the rest was named by the `save_as` before it | A document converted to a UFO keeps its designspace in memory; a later copy as a package loses it too | — |
| 2027-01-01 | Step 7 keeps more instead of warning: a designspace with one master saved as a UFO keeps that UFO's unknown files and glyph file names; a copy of a package keeps unknown manifest fields | Both were lost without need | — |
| 2027-01-01 | Step 7 also runs the load's checks on every folder before it replaces a UFO (16 MiB files, nesting, name collisions), not only the file names | "A save never writes what a load refuses" holds for every load rule | — |
| 2027-01-01 | Step 7 fixes two bugs its tests found: norad panics when over 99 glyphs need one file name; a glyph with a name over about 210 bytes could be saved once and then never alone again | Both are save rules of the same module | — |
| 2027-01-01 | Step 7: numbers beyond 32 bits are read as the number norad writes, with a warning at load, not at save | The document and the file then never differ | — |
| 2027-01-01 | Step 7: on Linux a second spelling of a master's name that leads to no folder is now `E_IO`; it used to open | Two names are one UFO only when they lead to one folder | — |
| 2027-01-01 | Step 7 measured: 277 conversions of the corpus byte-identical before and after, 30 to 32 s both | Exit criteria met | — |
| 2027-01-01 | For M2: a designspace that changed is written anew by norad, which drops comments, copy and mute flags and `<variable-fonts>`; no M1 command changes one. The first command that does must add this to the loss report | Found while writing step 7 | — |
| 2027-01-01 | Step 8: `Report` holds the result and the warnings, so load warnings also show when the save fails. `info` prints warnings to the error stream, no longer among its text output; `--json` has them in its answer only. An unreadable error stream never changes the exit status | One rule for both commands | — |
| 2027-01-01 | Step 9: no helper thread with a deadline. The endless loops take 90 MB/s and 1 GB/s of memory, so a thread left behind would end the app | Measured while building | — |
| 2027-01-01 | Step 9 fixes the library itself in a changed copy (`vendor/linesweeper`), and checks its results on top | The causes of bugs 3 and 20 were found: two wrong lines and two endless loops. 534 of 7,200 random shapes wrong before, 0 of 24,000 after | The user, decision card |
| 2027-01-01 | Step 9: x and y swapped comes before quarters | Of 1,200,000 random shapes 35 need a second try; swapping solves 35, quarters 32, and swapping adds no points | — |
| 2027-01-01 | Step 9: the 581 cases give 1,741 of 1,743 results number for number, not all; 2 differ by less than 0.00001 unit | The exit criterion asked for byte-identical output, which held only for an unchanged library. `Checked` changes none of the results of the copy | — |
| 2027-01-01 | F6: linesweeper's repository on GitHub is archived; it moved to Radicle, so a report there needs a Radicle identity. The text of the report is written, with three shapes and the cause of each; not posted | Found while building step 9 | open |
| 2027-01-01 | Step 7: unlisted files in a designspace's UFO were named with both separators on Windows; paths in these warnings now have `/` on every system | Found by the Windows check of PR 38 | — |
| 2027-01-01 | Step 10 measured: 31 of 31 commands and every query pass as a tool and as an earlier call. 3,000,000 made-up bodies: the new check agrees with the old rule applied after blanking the two exempt members, in every case | Exit criteria met; a security review of the change found nothing | — |
| 2027-01-01 | Step 11: `nextStep(message, lastTurn)` lives in `packages/ai/src/outcome.ts`. If the SDK's loop ever ended without an outcome, `runAgent` throws instead of reporting `done` | A pure function in its own file needs no mocks to test | — |
| 2027-01-01 | The user approved merging the PRs of steps 8 to 11 as soon as their checks pass | Asked once for all four | user |
| 2027-01-01 | Step 12 started on a local branch that holds steps 1 to 11: the audit's file, export, lock and boolean programs find none of the 20 bugs. Engine fuzzer with saves: 1,000 sessions, 60,000 calls, 5,703 saves, recovered at 10,977 points without a difference | Task 1 on Linux and task 2 | — |
| 2027-01-01 | Bug 21, found by step 5's random test in PR 40's checks and fixed there: feature code with Windows line ends is saved with line feeds, so after a crash `doc.save` was refused. Feature code now has line feeds from the load or the command on | Belongs to steps 4 and 7; the test fails on `main` too, by chance | — |
| 2027-01-01 | Step 12, task 3: 720 tests, the corpus tests and the benchmarks pass on steps 1 to 11 together | Before the fix of bug 21 | — |
| 2027-01-01 | Step 12: the outcome is in `docs/milestones/m1-exit.md`, and this plan is in the repository | All 21 bugs are fixed; the report to linesweeper's maintainer (F6) is the one open item | — |
