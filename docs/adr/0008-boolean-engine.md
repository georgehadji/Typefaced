# ADR-0008: Boolean engine: skia-safe vs. linesweeper (from the spike)
Status: Accepted · Date: 2026-10-03

Source: [implementation plan](../implementation-plan.md) §5.2, §5.3, §5.7, §5.10, §5.13, §15 (R10), Appendix B; [research](../research.md) §6.1, §6.2; [M0 plan](../../plans/typefaced-m0-foundations-and-spikes.md) deviations 3 and 8, Steps 10 and 12; [Spike 5 report](../spikes/spike-5-boolean.md).

## Context

- Static exports need overlap removal, and fontc 1.0 lacks it (§5.13, Step 10). The parametric engine needs a boolean union too (§5.7), and `tf-ops` offers "remove overlap" (§5.3).
- Two Rust candidates (Step 10, research §6.2):
  - **skia-safe:** MIT bindings over Skia (BSD-3-Clause), using PathOps union/simplify. Builds are heavy; prebuilt Windows binaries exist.
  - **linesweeper:** MIT/Apache-2.0, early beta, published on crates.io.
- A linesweeper-based overlap-removal pull request to fontc was open in September 2026 (research §6.1). It is still open (fontc #2070, last updated 2026-09-02).
- `tf-geometry` compiles to WASM, so it must not depend on either engine (§5.2).

## Decision

- **Boolean operations go through the `BooleanEngine` port** (a Strategy; §5.2, §5.10). The engine adapters live outside `tf-geometry`, in an adapter crate, so the kernel stays WASM-friendly.
- **Chosen (Spike 5): linesweeper, pinned `=0.4.0`.** Remove-overlap is `linesweeper::binary_op(path, empty, FillRule::NonZero, BinaryOp::Union)`, the same call as fontc #2070. The adapter drops debris contours below a small area.
- **Fallback: skia-safe PathOps `simplify` plus an in-house contour-direction pass** (orient each contour by its nesting depth). Skia's own `as_winding` is not used. Adopting the fallback first needs libpng-2.0 and IJG added to Appendix B (they are bundled in the prebuilt Skia binaries), or a from-source Skia build without the PDF and JPEG code.

## Consequences

- On the spike's 581 cases (548 overlapping Source Sans master glyphs, 4 fixtures, 29 synthetic edge cases), linesweeper had 0 crashes, 0 errors, consistent contour directions and a worst area error of 0.0017%.
- Overlap removal costs about 1.6 ms per glyph (criterion mean on Source Sans), about 3× Skia; a 2,500-glyph master takes at most about 4 s on one core. Glyphs are independent, so export parallelises them.
- No native code, no prebuilt binaries and no license additions: linesweeper is pure Rust under MIT OR Apache-2.0, on every target. It adds 0.35 MiB to a release executable (Skia: 3.16 MiB).
- linesweeper is beta software (R10). The adapter keeps the spike's cases as a regression corpus, rerun on every upgrade, and the version is pinned.
- Two coincident-curve cases produced a debris contour of under 10⁻⁷ unit²; the adapter filters such contours.
- The 0.1% area criterion is relative to the whole case, so it does not prove that thin features (slivers under 0.01 units) survive. The M1 regression test adds a local check for them.

## Alternatives considered

- **skia-safe PathOps through its public API (`simplify` then `as_winding`).** The geometry was right on every case it returned (even-odd area error at most 0.0013%), and it is about 3× faster. Rejected because, read under the non-zero rule fonts use, it failed 27 of 581 cases: `simplify` returned no path for 200 tiny overlapping circles, `as_winding` returned no path for 5 glyphs, 14 glyphs came back with filled counters (area errors up to 346%, e.g. Source Sans ExtraLight `Q`), and 7 more mixed contour directions. It also stores coordinates as f32 and needs prebuilt native binaries whose bundled libpng and libjpeg-turbo licenses are not on the allow-list.
- **Skia `simplify` alone, or `op` union with an empty path.** Their output is meant for the even-odd rule: 245 of 548 Source Sans glyphs fail under non-zero, with either call.
- **fontc's own overlap removal.** fontc #2070 is not merged; when it is, it uses the same engine.

## Validation

Validated by Step 10 — Spike 5 ([report](../spikes/spike-5-boolean.md)), which ran both engines on 581 cases chosen by rule (every overlapping glyph of the Source Sans 3 masters, every fixture glyph with contours, and synthetic coincident, tangent, sliver, self-intersecting, many-contour and nested cases), measuring crashes, errors, validity and area error against an engine-independent scanline reference. Exit criteria: both engines ran on at least 50 cases; the winner has 0 crashes and an area error under 0.1% on every case.

Enforcement and triggers to revisit:
- The M1 adapter crate runs the spike's case set as a regression test, with the scanline reference as the oracle, and `cargo-deny` checks linesweeper and its dependencies.
- Revisit if linesweeper fails a regression case that upstream does not fix, if remove-overlap time blocks an interactive feature, or when fontc #2070 merges.

## Amendment (M1 Step 2, 2026-10-15): the adapter and its regression corpus

- **The port and the adapter exist.** The `BooleanEngine` trait (remove overlap, union, intersection, difference; `BooleanError`) is in `crates/tf-geometry/src/boolean.rs`, so `tf-geometry` gains no dependency and its WASM build is unchanged. The linesweeper adapter is the crate `crates/tf-boolean` (adapter layer), linesweeper pinned `=0.4.0`; every operation is one `binary_op` call with the automatic accuracy under the non-zero rule.
- **Input checks.** The adapter refuses NaN or infinite points itself (`BooleanError::NonFinite`) before calling linesweeper: linesweeper 0.4.0 checks only the bounding box, and a NaN control point then trips a debug assertion inside it (release behaviour is not specified). It also refuses coordinates beyond `MAX_COORDINATE` = 1e7 units (`BooleanError::OutOfRange`), far above font coordinates, so that linesweeper's arithmetic cannot overflow to infinity. Open contours map to `BooleanError::OpenContour`. `BooleanError` is `#[non_exhaustive]`.
- **Debris filter.** Output contours under `DEBRIS_AREA` = 1e-6 unit² are dropped. Measured: the coincident-curve debris is 2.4e-9 unit²; the smallest real hole in the case set is 4.4e-5 unit² (`tiny-squares-200`).
- **Regression corpus** in `crates/tf-boolean/tests/` (cases and oracle ported from Spike 5 into `tests/common/`): 29 synthetic and 4 fixture cases run in every `cargo test`; the 548 Source Sans cases are an ignored test. Thin features are now checked locally: each sliver is measured inside its own bounding box at a 1e-6 flattening tolerance (it must be covered, or for the gap stay empty). Result on 2026-10-15: 581 cases, 0 crashes, 0 errors, 0 failing; worst area error 0.00165% (`tiny-circles-200`), 0.00126% on Source Sans (ExtraLight `Phi`); all four slivers survive. Every output must also have no clockwise-filled area, so a global direction flip fails. The debris filter is also checked at ten times the case size. Property tests compare union, intersection and difference with exact references built from the inputs (integer coordinates, counters, clockwise input), all areas measured on one scanline frame; a debris threshold of 150 unit² or reversed output makes them fail.
- **Upgrade check** (rerun on every linesweeper upgrade): `cargo xtask corpus fetch`, then `cargo test -p tf-boolean --locked` and `cargo test -p tf-boolean --locked -- --ignored --nocapture`. Timings: `cargo bench -p tf-boolean`.
- **linesweeper 0.5.0 exists and is not adopted.** Adopting it means changing the pin and passing the upgrade check above.

## Amendment (2027-01-01): a changed copy of linesweeper, and every result is checked

linesweeper 0.4.0 returns a wrong outline for some outlines that cross themselves, and never ends on a few. The 581 regression cases have none of them. Of 7,200 small random shapes, 534 came back wrong and 1 never ended. 0.5.0 has the same faults.

- **A changed copy.** `vendor/linesweeper` is 0.4.0 with four fixes of about 60 lines: two for wrong results, two that turn an endless loop into an error. Its `CONTEXT.md` lists them. `[patch.crates-io]` puts it in place of the published crate. Of 24,000 random shapes, none comes back wrong now, and linesweeper's own 59 tests pass. Of 1,743 results on the 581 cases (remove overlap, intersection and difference), 1,741 are the same number for number, and 2 (`dzcurl`) differ by less than 0.00001 unit. The copy goes when a release has the fixes.
- **Every result is checked.** Callers use `Checked<Linesweeper>`. `boolean_deviation` in `tf-geometry` cuts the input and the result with 256 scanlines and measures how far from an input edge they disagree. It needs no engine, so a fault of the engine cannot hide from it. Up to 0.1 unit is accepted.
- **Two more tries.** When a result does not match, the same input is tried with x and y swapped, then with every segment cut into quarters. If nothing matches, the caller gets `BooleanError::Unreliable`, never a wrong outline. Of 1,200,000 random shapes, 35 needed a second try, 2 of them because linesweeper panicked; swapping x and y solved all 35.
- **The same result everywhere.** No threads and no clock decide which try wins, so a command that uses a boolean stays deterministic (ADR-0003).

Number of scanlines, on 10,000 results of the unchanged library of which 1,612 were wrong by more than half a unit:

| Scanlines | Found | Found, of the 985 wrong by more than 5 units |
|---|---|---|
| 16 | 1,523 | 960 |
| 32 | 1,589 | 979 |
| 64 | 1,602 | 985 |
| 128 | 1,609 | 985 |
| **256** | **1,612** | **985** |

Cost: on the 581 cases, remove overlap takes 0.15 ms per outline on average and its check another 0.09 ms (release build, Linux).

Not seen by the check: differences thinner than 0.2 unit, and those that fall between two scanlines.
