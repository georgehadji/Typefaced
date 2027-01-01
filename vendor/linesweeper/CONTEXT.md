# vendor/linesweeper/

linesweeper 0.4.0 (Joe Neeman, MIT OR Apache-2.0) with four fixes (ADR-0008). No release has
them; the newest, 0.5.0, has the same faults. Up: [vendor/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `Cargo.toml` | The published manifest without benches, examples, tests and dev-dependencies |
| `LICENSE-APACHE` | Licence, one of two to choose from |
| `LICENSE-MIT` | Licence, one of two to choose from |
| `README.md` | The published README, which `src/lib.rs` includes |

| Subfolder | Context |
|---|---|
| `src/` | [CONTEXT.md](src/CONTEXT.md): the code, without its test snapshots |

## Changes to the published code

| Where | Fault | Change |
|---|---|---|
| `src/curve/mod.rs`, `from_monotone_cubic` | Control points were moved inside the height of their curve. That bends a curve that is monotone without it, so two curves could be taken to lie in the wrong order | Each control point is kept on the right side of its own end point only |
| `src/sweep/sweep_line.rs`, `scan_for_removal` | After a segment ended, its neighbours were not compared when one of them ends at the same height too, so a crossing was missed | The comparison takes the nearest neighbour that goes on |
| `src/sweep/sweep_line.rs`, `next_line` | Segments could change places at one height for ever | At most 16 events for each pair of segments on a line (the most seen otherwise is 0.25); then `Error::Endless` |
| `src/topology.rs`, `try_contours` | The walk along the boundary of the result could go round for ever, taking more and more memory | A segment met twice gives `Error::Endless` |

`Error::Endless` in `src/lib.rs` is new, and `Topology::from_paths`, `from_path` and
`from_paths_binary` return a `Result` for it. Files without a `//!` comment got one. To see every change:
`diff -ru ~/.cargo/registry/src/*/linesweeper-0.4.0/src vendor/linesweeper/src`.

linesweeper's own tests are not run here. To run them, unpack the published crate, copy the `.rs` files
of `src/` over its own, and run `cargo test --lib` there. All 59 passed on 2027-01-01.
