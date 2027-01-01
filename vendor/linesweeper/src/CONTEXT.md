# vendor/linesweeper/src/

Third-party code with local changes: [linesweeper/CONTEXT.md](../CONTEXT.md) lists them.

| File | What it does |
|---|---|
| `lib.rs` | The entry points: `binary_op` with its fill rules, operations and errors |
| `topology.rs` | Winding numbers of the pieces between crossings, and the walk that turns them into contours |
| `segments.rs` | The input segments, and the contours they come from |
| `position.rs` | Places the output curves so that they keep the order the sweep found |
| `order.rs` | Cached comparison of two curves |
| `geom.rs` | Points, segments and the cutting of curves into monotone pieces |
| `num.rs` | Numerical helpers |
| `treevec.rs` | A tree-backed vector with cheap insertion and removal in the middle |
| `typed_vec.rs` | A macro for vectors indexed with typed indices |
| `arbitrary.rs` | Random shapes for fuzz tests (feature `arbitrary`, off) |
| `generators.rs` | Example shapes (feature `generators`, off) |
| `perturbation.rs` | Small changes to paths (compiled for its own tests only) |

| Subfolder | Context |
|---|---|
| `curve/` | [CONTEXT.md](curve/CONTEXT.md): which of two curves lies left of the other |
| `sweep/` | [CONTEXT.md](sweep/CONTEXT.md): the sweep that finds the crossings |
