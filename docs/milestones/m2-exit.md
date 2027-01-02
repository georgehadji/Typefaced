# M2 exit review: build pipeline

Date: 2027-01-02 · Plan: [M2 blueprint](../../plans/typefaced-m2-build-pipeline.md), Step 13 · Exit criteria: [implementation plan](../implementation-plan.md) §14, row M2.

**Verdict.** Each of the four M2 exit criteria has evidence:
- three corpus families build to TTF, OTF and WOFF2 on every PR;
- every OTF draws its prepared outlines exactly;
- fontspector's `opentype` profile reports no FAIL, FATAL or ERROR, without exceptions;
- the export is more than ten times faster than its budget.

Steps 1–12 are merged (#44–#52, #54–#58). The gaps are under *New risks* and *Carry-over*. M3 can start once the user has reviewed this report.

Sources: the merged PRs, CI runs, and local runs made for this review: `cargo xtask coverage` and three exports with `typefaced build`. No benchmark was run again locally.

## Exit criteria and evidence

### 1. Corpus fonts build to TTF, OTF and WOFF2

The `build-corpus` job (Step 11, [#57](https://github.com/georgehadji/Typefaced/pull/57)) exports these through `tf-build`, 59 files in all:

| Source | Profiles | Files |
|---|---|---|
| Inria Sans: 6 static styles (`.ufo`) | Desktop, Web | 6 TTF, 6 OTF, 6 WOFF2 |
| Source Sans 3 upright: 7 instances of a designspace, shared feature files | Desktop, Web | 7 TTF, 7 OTF, 7 WOFF2 |
| Exo 2 Italic: 9 instances, and the variable font | Desktop, Variable | 10 TTF, 9 OTF, 1 WOFF2 |

- OpenType Sanitizer accepts all 59, and a `ttx` round trip gives every table back. `GPOS` may return with more subtables, because fontTools splits large ones.
- The same exports work from the command line (Step 10, [#56](https://github.com/georgehadji/Typefaced/pull/56)). For this review `typefaced build` made the Source Sans 3 family (14 fonts) in 6.9 s and the variable Exo 2 Italic (TTF and WOFF2) in 1.7 s.

**Not built:** Source Sans 3 as a variable font. Its masters declare different language systems, and fontc 3.0.0 cannot merge those (ADR-0006, amendment M2 Step 2).

### 2. OTF outlines verified

ADR-0007 asks for three independent checks. All three now run on every change:
1. **Outlines.** `crates/tf-build/tests/corpus.rs` reads each OTF with skrifa; every glyph equals the prepared outline exactly. TTF glyphs stay within 1.5/1000 em, and a WOFF2 draws what its TTF draws.
2. **`ttx` and OpenType Sanitizer**, as above.
3. **Comparison with fontmake** (Step 12, [#58](https://github.com/georgehadji/Typefaced/pull/58)): Inria Sans Regular and Source Sans 3 Regular as TTF and OTF, and the variable Exo 2 Italic.
   - Glyph order, `cmap`, advances, `head`, `hhea`, `OS/2` and names 1, 2, 4 and 6: no difference.
   - Every glyph at 12, 24 and 96 ppem: three differ by more than 1% of their box, all in Source Sans 3 Regular. `uniA74E.s` (11%) and `uniA765` (2.3%) are distorted in fontmake's font, not in ours. `uni026B.a` (1.05%, TTF only) has overlapping parts that we merge and fontmake keeps.

### 3. fontspector's critical checks pass

fontspector 1.9.3, profile `opentype`, on all 45 TTF and OTF files: no FAIL, FATAL or ERROR, and `tests/ci/fontspector-exceptions.toml` is empty.

The first run found a fault in our OTFs: `hmtx` left out the last, repeated advance, which the OpenType recommendations do not allow for CFF fonts. #57 fixed it.

fontspector also gives 101 WARN results. They do not fail the job (gate G6), and nobody has gone through them yet.

### 4. Export budgets met

| Budget (§10.4, gate G9), per 1,000 glyphs | CI, p95 | Laptop, p95 | Result |
|---|---|---|---|
| Static TTF < 2 s | 0.15–0.23 s | 0.17 s | **Met**; a hard CI gate |
| Static OTF < 3 s | 0.20–0.31 s | 0.21 s | **Met**; a hard CI gate |

`cargo bench -p tf-build --bench export` runs the Desktop pipeline (preflight, preparation, compile) on Inria Sans Regular (591 glyphs). The CI range is from three runs.

### Coverage

`cargo xtask coverage`, run for this review on the Step 12 branch:

| Gate | Lines | Missed | Coverage |
|---|---|---|---|
| Domain + application ≥ 90% | 17,737 | 222 | **98.75%** |
| Adapter ≥ 80% | 9,054 | 407 | **95.50%** |

| Crate | Lines | Missed | Coverage |
|---|---|---|---|
| `tf-build` (new) | 431 | 16 | 96.29% |
| `tf-interp` (new) | 976 | 1 | 99.90% |
| `tf-ops` (new) | 1,100 | 28 | 97.45% |
| `tf-qa` (new) | 1,222 | 18 | 98.53% |
| `tf-cff` | 772 | 3 | 99.61% |
| `tf-commands` | 1,264 | 10 | 99.21% |
| `tf-engine` | 8,547 | 126 | 98.53% |
| `tf-geometry` | 594 | 3 | 99.49% |
| `tf-model` | 2,796 | 17 | 99.39% |
| `tf-ports` | 35 | 0 | 100.00% |
| `tf-compile` | 1,590 | 66 | 95.85% |
| `tf-io` | 5,356 | 314 | 94.14% |
| `tf-boolean` | 379 | 3 | 99.21% |
| `tf-ai-host` | 1,729 | 24 | 98.61% |

### CI

- All four jobs (`windows`, `corpus`, `build-corpus`, `gates`) succeeded on `main` after #57, run [53272907348](https://github.com/georgehadji/Typefaced/actions/runs/53272907348) (`833d535`), and on #58, run [53272963773](https://github.com/georgehadji/Typefaced/actions/runs/53272963773), whose files are those of `main` after its merge (`dc52866`).
- The `windows` job also runs the M1 budgets: the model benchmarks and the commit and memory gates.
- `build-corpus` takes 5 min 32 s to 6 min 44 s without a Rust cache and 4 min 1 s with one; `gates` takes about 4 minutes.

## Carry-over from M0 and M1: status

| Item | Status |
|---|---|
| `FontCompiler` port over the engine's `Font`, with panic capture | **Done** (#51) |
| A worker process if the release profile moves to `panic = "abort"` | **Not needed**: the profile keeps `unwind` |
| Time the static TTF on an idle machine | **Done** (#45), now a CI gate (#57) |
| `lto = "thin"` for local release builds | **Rejected**: it saves 3 s of 92 s (#45) |
| A variable family with one shared feature file | **Done**: Exo 2 Italic (#45) |
| `tf-cff`: FontInfo and operator merging; duplicate names; static instances; comparison with fontmake | **Done** (#50, #51, #46 and #48, #58) |
| `ttx` and OpenType Sanitizer in CI | **Done** (#57) |
| norad 0.19 without the quick-xml ignores | **Done** (#44) |
| The export checks move into `tf-qa` | **Done** (#49); the include rule stays in the adapter, which reads the files |
| `Checked<Linesweeper>` and `BooleanError::Unreliable` | **Done** (#54): the build stops and names the glyph |
| A shared feature folder reaches the build | **Done** (#56): `--shared-features`; the export window needs a picker (M4) |
| fontc PR 2070 (overlap removal) | **Open upstream**, last changed 2026-09-02. Not needed: we remove overlaps before the compile |
| Report fontc's faults | **Drafted** below, not posted |
| Remove `vendor/linesweeper` | **Stays**: 0.5.0, the newest release, has the same faults |
| Report F6 to linesweeper | **Not posted**: the project moved to Radicle, so a report needs an identity there |
| What a designspace loses when a command changes it | **Open**: no such command yet (M7) |

## Decisions that changed

- **fontc 3.0.0 instead of 1.x** (gate G1). It merges the feature files of the masters, so a variable font no longer needs one shared file.
- **Builds are synchronous** and run on the document's actor, with progress events and a cancel handle. There is no stage cache.
- **The plan of an export has two states** (`Draft`, `Validated`), without a builder.
- **fontspector runs in CI only.** The app itself parses each font again and checks OTF outlines.
- **Nothing is shaped yet**, in the app or in CI.
- **The build report is JSON**, and comes back as an event.
- **The comparison with fontmake runs on every change**, not only for the build crates as gate G7 allowed: it adds seconds.

## New risks

- **Layout tables are not compared with fontmake.** `GSUB`, `GPOS` and `GDEF` come from fontc, and `ttx` and OpenType Sanitizer only show that they are well formed. Wrong kerning or a missing feature would pass CI.
- **The comparison is small:** three sources, one static style each. Its limit of 1% of a glyph's box can hide a small fault in a large glyph.
- **Hinting has never run on Windows with the real ttfautohint**, nor through a whole export. Linux CI runs the hinting step alone with Ubuntu's version.
- **A build blocks its document**, for about 7 s with a family like Source Sans 3. Cancelling waits for the compile of the current style.
- **The instancer leaves things out:** blue values and stem widths are not interpolated, and localised instance names are ignored without a warning.
- **Other corpus tests do not run in CI:** the ignored tests of `tf-interp`, `tf-qa` and `tf-boolean`, and most of those in `tf-compile`. The `build-corpus` job covers part of the same code.

## Carry-over items

**M3 or M4:**
- Run `cargo xtask tools fetch` once on Windows, then the hinting test and one export with `--hint`.
- Background jobs and the stage cache (`tf-jobs`).
- Bundle ttfautohint with the app; a picker for the shared feature folder; the HTML report.

**With the shaping work (`tf-shape`):** shape sample strings in the verify stage, and compare the result with fontmake's fonts. That closes the first risk.

**Later:**
- go through fontspector's WARN results;
- fontspector in the app (`BinaryQa`), `qa.fix`;
- CFF subroutines and hints, `vmtx` and `VORG`;
- the designspace features fontc ignores or refuses.

## Upstream reports for fontc (drafts, not posted)

Two known faults need no report: discrete axes panic ([fontc 836](https://github.com/googlefonts/fontc/issues/836), [837](https://github.com/googlefonts/fontc/issues/837)), and avar2 mappings ([2008](https://github.com/googlefonts/fontc/issues/2008)). A search on 2027-01-02 found no issue for the three below. Our preflight refuses all of these sources, so none of them blocks us.

**1. Deeply nested or doubling components end the process or give wrong `maxp` counts**

> fontc 3.0.0, UFO source. A chain of 6,000 glyphs, each with one component that points to the next, overflows the stack and ends the process. A chain of 24 glyphs, each with two components that point to the next, compiles, but the composite counts in `maxp` are wrong, because the sums wrap around. An error that names the glyph would help in both cases.

**2. Values out of range are changed without a message**

> fontc 3.0.0, UFO source. Coordinates, metrics, advance widths and kerning that do not fit their field are written as the nearest value that fits, as their low 16 bits, or as 0 (NaN), without a warning. An outline wider than 32,767 units gets other coordinates, because the step between two points wraps around. Bits that do not exist in `openTypeOS2Type` or `openTypeOS2UnicodeRanges` panic in a debug build and give a wrong font in a release build. An error or a warning that names the glyph or the field would help.

**3. A component without a base glyph is left out without a message**

> fontc 3.0.0, UFO source. A glyph with a component whose base glyph does not exist compiles without that component and without a warning.

## Agent instructions (applied 2027-01-02)

The user approved these changes to `AGENTS.md` on 2027-01-02. Rows added to the commands table:

| Task | Command |
|---|---|
| Build the corpus fonts into `target/tmp/corpus-fonts` and check their outlines (after `corpus fetch`) | `cargo test -p tf-build --profile bench --test corpus -- --ignored` |
| Check the built corpus fonts (OTS, `ttx`; fontspector in CI) | `python tests/ci/check_fonts.py target/tmp/corpus-fonts` |
| Compare them with fontmake's (setup in `tests/differential/CONTEXT.md`) | `python tests/differential/build_reference.py target/fontmake` · `python tests/differential/compare_tables.py target/tmp/corpus-fonts target/fontmake` · `cargo xtask differential target/tmp/corpus-fonts target/fontmake` |
| Export budget (TTF < 2 s, OTF < 3 s per 1,000 glyphs) | `cargo bench -p tf-build --bench export` |
| Compiler timing (no budget) | `cargo bench -p tf-compile --bench export` |
| ttfautohint for Windows: download and check; test with the real program | `cargo xtask tools fetch` · `cargo xtask tools verify` · `cargo test -p tf-compile --test hint -- --ignored` |

*CI* section:
- `corpus`: add "then the hinting test of `tf-compile` with Ubuntu's ttfautohint".
- A new bullet: `build-corpus` (ubuntu-latest): builds the corpus fonts, then the export budget, OTS, `ttx` and fontspector on every font, and the comparison with fontmake.

## Next blueprint (proposal)

Once the user has reviewed this report and its PR is merged: `/ecc:blueprint typefaced "M3 AI platform"` in a fresh session. Nothing has been started.
