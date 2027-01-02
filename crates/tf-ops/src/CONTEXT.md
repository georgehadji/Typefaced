# crates/tf-ops/src/

Up: [tf-ops/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `lib.rs` | Crate docs (order, direction rule, which layers are prepared), `Changed` (new font and changed glyphs), and the parallel walk over the export layers of every glyph that all operations use |
| `decompose.rs` | `decompose(font, ComponentPolicy)`: `Keep`, `DecomposeNested`, `DecomposeMixed`, `DecomposeAll`; refuses cycles, missing bases and components that multiply without end. `drawn` gives the contours of one component to `overlap.rs`; `layer_bounds` is the box around what a layer draws |
| `overlap.rs` | `remove_overlaps(font, engine)`: decomposes glyphs whose components overlap, merges contours, and keeps the contours of glyphs without overlaps exactly |
| `round.rs` | `round(font)`: points, anchors, component offsets and advances to whole units |
| `direction.rs` | `set_direction(font, Direction)`: outer contours and counters by nesting, for outlines without overlaps |
| `outline.rs` | `Contour` to and from `kurbo` paths, reversing a contour, placing it by a transform |
| `error.rs` | `OpError`; every variant about a glyph names it |
| `test_fonts.rs` | Small fonts and shapes for the unit tests |
