# ADR-0006: Compiler: fontc in-process; fontmake as oracle and contingency
Status: Accepted · Date: 2026-10-03

Source: [implementation plan](../implementation-plan.md) §0, §1 (D4), §3.3, §3.4, §5.10, §5.13, §10.4, §15 (R1); [research](../research.md) §5, §6.1; [M0 plan](../../plans/typefaced-m0-foundations-and-spikes.md) Conventions, Step 6.

## Context

- Typefaced exports static TTF, variable TTF, CFF-based OTF and WOFF2 (§0), with no Python at runtime (§3.3).
- fontc 1.0 (Rust; Apache-2.0/MIT) compiles UFO and designspace sources to static and variable TTF. It can be linked in-process as a library (research §6.1).
- fontc 1.x has no CFF output, no overlap removal, no hinting and no WOFF2, and supports designspace only at the v4 level (Step 6).
- The fontations crates are pre-1.0 and make breaking changes about monthly (R1, research §5).

## Decision

- **fontc, linked in-process, compiles TTF and variable TTF** (D4), behind the `FontCompiler` port (§5.10), in the adapter crate `tf-compile`. In M0 a small function wraps fontc; the formal port comes in M2 (Step 6).
- **Start with temporary files** (§5.13). Write a temporary UFO + designspace with norad and call fontc's library entry point (`fontc::generate_font`, confirmed in Spike 1). Later, implement fontc's `Source` trait on the snapshot, for builds without temporary files.
- **Stay within designspace v4 features** until fontc supports v5 (§5.13).
- **Fill fontc's gaps elsewhere:** CFF through the transplant ([ADR-0007](0007-cff-otf-via-ttf-transplant.md)), overlap removal through the boolean engine ([ADR-0008](0008-boolean-engine.md)), hinting through ttfautohint ([ADR-0018](0018-hinting-ttfautohint-sidecar.md)), and WOFF2 through `woofwoof` (§5.13).
- **fontmake is the test oracle and the contingency** (D4):
  - differential tests against fontmake run in CI, with Python installed in CI only (§5.13);
  - a fontmake sidecar behind the same port is the contingency adapter (§5.10).
- **Pin fontc and the fontations crates** with `=` versions (M0 plan Conventions). Upgrade them monthly, as one unit, with contract tests (R1).

## Consequences

- No ~60 MB Python runtime to ship, and no Python start-up cost on every export (§3.4).
- API churn is contained by pinning and by the port (R1).
- Designspace 5 features that fontc cannot compile yet are not available for export. Step 6 lists them.
- fontc 1.0 is not yet Google Fonts' default compiler; about 89% of about 3,450 Google Fonts builds come out identical to fontmake's after normalisation (research §6.1). The differential tests catch divergences.
- Export budget: a static TTF of 1,000 glyphs in under 2 s (§10.4).

## Alternatives considered

- **Bundled Python fontmake.** Rejected: it means shipping a ~60 MB Python runtime and paying its start-up cost on every export. fontmake stays as the test oracle and a fallback adapter (§3.4).

## Validation

Validated by Step 6 — Spike 1 ([report](../spikes/spike-1-fontc.md)), with `tf-compile` calling fontc 1.0.0 in-process on Windows.

- **Compiles.** The fixture and all 6 Inria Sans styles (static) compile, and every output passes OTS. The Source Sans 3 variable family does not compile as-is: its three masters have different `features.fea` files and fontc stops with `NonIdenticalFea`. With the feature files left out it compiles, with `wght` axis, `gvar`, `HVAR`, `MVAR`, `avar` and `STAT`.
- **Measured** (machine saturated by other builds, so times are upper bounds): cold release build 42 min 54 s; binary size delta 14.4 MB; static compile median 0.99 s at 591 glyphs, about 1.7 s per 1,000 glyphs (budget: under 2 s).
- **Unsupported designspace features:** discrete axes and instance locations in user coordinates panic; `<variable-fonts>`, avar2 mappings and axis labels are ignored; masters with different feature files fail. The report lists them with the error text.

Conditions that come with the decision:
- The temporary designspace Typefaced writes for fontc uses designspace 4 features only, with one shared `features.fea` for all masters and no XML comments inside glyphs.
- Every compile goes through `compile_to_ttf` (or the M2 port), which turns fontc panics into errors. This needs `panic = "unwind"` in the release profile.
- Re-time the static family on an idle machine before M2 sets the export budget in CI: the margin under 2 s is about 15%.
- `deny.toml` ignores RUSTSEC-2026-0194 and RUSTSEC-2026-0195 (quick-xml, through norad). Remove the ignores when norad moves to quick-xml 0.41 or later.

## Amendment (2027-01-01): a source is checked before fontc compiles it

fontc 1.0.0 trusts its input. It ends the process on a component loop, writes the nearest number that fits (or drops the high bits) where a value is too large, and follows an `include` to any file. So `tf-compile` checks every source first, for TTF and OTF, and refuses it with `CompileError::Preflight`: all problems at once, each with the file, the glyph and a fix. Nothing is clamped with a warning.

- **Components.** No loops, over all masters together; at most 64 levels; at most 1,000,000 points and components written out; every base glyph is in the default master, which gives the font its glyph set.
- **Numbers.** Coordinates, component offsets, anchors, kerning and most metrics from -32,768 to 32,767; advance widths, `winAscent` and `winDescent` from 0 to 65,535; the em size from 16 to 16,384; bit numbers that exist. An outline with its components written out fits too, and is at most 32,767 wide and high, because a font stores the step from one point to the next. Advance heights count only in a font with vertical metrics.
- **Includes.** Feature code includes files from the folder that holds the source, with links resolved. For a family that shares files across folders, as Source Sans does, the caller names one more folder (`CompileOptions::shared_features`), which must be the user's choice. The path in the message is the one in the feature code; the file is not read.
- **Masters fontc ignores are ignored here too:** glyphs that the default master lacks, layers that the designspace does not name.

Not covered: files that change between the check and the compile; XML nested too deeply for norad, which `tf-io` refuses when a font is opened; and numbers that fontc derives from several values (the differences between masters in `gvar`, a default `winAscent`).

`fea-rs` 1.0.0, already part of fontc, is now a direct dependency: the check must read feature code as fontc does.

Cost: InriaSans-Regular (591 glyphs) compiles in 47 ms instead of 39 ms, and Source Sans 3 upright (3 masters, 2,496 glyphs, without feature code) in 347 ms instead of 276 ms (medians, release build, Linux). In the M2 pipeline these rules move to the preflight stage (implementation plan §5.13).

## Amendment (M2 Step 2, 2027-01-01): fontc 3.0.0

`fontc` and `fea-rs` move from 1.0.0 to 3.0.0 in one upgrade with write-fonts 0.56.0, read-fonts 0.47.0, skrifa 0.50.0 and norad 0.19.2. quick-xml 0.42 is the only version left, so `deny.toml` no longer ignores RUSTSEC-2026-0194 and RUSTSEC-2026-0195.

What fontc 3.0.0 makes of a designspace (`tf-compile/tests/designspace_v5.rs` and `preflight.rs` pin it):

| Feature | fontc 1.0.0 | fontc 3.0.0 |
|---|---|---|
| Discrete axis | Panics | Panics |
| Instance location in user coordinates | Panics | Compiles |
| Masters with different `features.fea` files | `NonIdenticalFea` | Each is compiled, then merged: a kerning value that differs varies along the axis. `FeaMergeError` when they differ in more than positions |
| avar2 `<mappings>` | Ignored | Ignored: no `avar` table. fontc can write one, but its designspace reader does not pass the mappings on |
| `<variable-fonts>`, location labels, axis labels, `elidedfallbackname` | Ignored | Ignored: one font from all axes, no `STAT` axis values |

So the condition "one shared `features.fea` for all masters" above no longer holds. Source Sans 3 upright still does not build as a variable font, even with the shared feature files the corpus lacks: its masters declare different language systems (`FeaMergeError(LanguageSystems)`). Its masters build one by one, and the family builds without feature code.

**The checks before a compile stay, all of them.** Each rule's source was compiled with the checks off:

| Rule | fontc 3.0.0 without it |
|---|---|
| Component loop | New: an error, `ComponentCycle`. It names one loop and stops; the check lists every problem at once |
| 6,000 nested components | The stack overflows and the process ends |
| Components that double 24 times | A font whose `maxp` counts are wrong (the sums wrap around) |
| Component without a base glyph | Left out without a word |
| Coordinates, metrics, widths, kerning out of range; NaN | The nearest number that fits, the low 16 bits, or 0, without a word |
| `openTypeOS2Type`, `openTypeOS2UnicodeRanges` with a bit that does not exist | Panics, or a wrong font in a release build |
| Em size below 16 or above 16,384 | An error, `InvalidUpem`, as before |
| Outline wider than 32,767 | The step between two points wraps around: other coordinates |
| `include` outside the folder | The file is read, and its text appears in the error |
| Includes that double | No end after 60 seconds |

**New baseline**, release build, Linux. Of the corpus's 119 UFOs and designspaces, 103 build, the same as with fontc 1.0.0. The other 16: 12 of Source Sans 3 need feature files the corpus lacks, 2 are refused by norad, 1 needs its family's folder named as the shared folder, and 1 uses a `wght` value in its feature code but has no such axis. In the 103 fonts every table is the same except the version in `name` IDs 3 and 5, and `achVendID` in `OS/2`: four spaces instead of `NONE` when the source names no vendor. `GSUB` of `CustomFeatures.designspace` is now the same on every run; fontc 1.0.0 gave 6 different ones in 12 runs. InriaSans-Regular (591 glyphs) takes 50 to 55 ms instead of 51 to 60 ms.
