# crates/tf-engine/src/reduce/

Reducers: pure functions `(&DocState, &payload) -> Result<Reduced, CommandError>`. One
file per command family, so the family steps edit different files. Each family file also holds its `IMPLEMENTED` list (read by the dispatch test), its proptest
generators (`testing`) and the DTO conversions only that family needs; shared conversions
live in `../map.rs`. Up: [src/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `mod.rs` | `reduce`: the dispatch over every catalog command (`doc.*` file commands fail with `E_NOT_IMPLEMENTED` until Step 13); `Reduced`, `Touched` (with `Points` for moved points), `Event`; `write_layer`, which stores one edited glyph layer; the shared generator list and pickers (`testing`) and the unit-test font (`fixture`) |
| `structure.rs` | Glyph structure: `glyph.create`, `glyph.delete` (refuses glyphs used as components, `E_GLYPH_IN_USE`), `glyph.setWidth`, `glyph.rename` (updates components, kerning, groups, `public.glyphOrder`, `public.postscriptNames`; warns about feature code), `glyph.duplicate`, `glyph.setCodepoints` |
| `font.rs` | Font data per source: `font.setInfo` (registry keys, value types, the norad `fontinfo` rules, an em size above 0, numbers as the file will hold them), `font.setVerticalMetrics`, `kerning.*` (one kerning group per glyph and side), `features.setCode` (line ends become line feeds) |
| `outline.rs` | Outlines: `glyph.setOutline`, `movePoints` (touches only the moved points), `insertPoint`, `deletePoints` (an open contour keeps a `move` start), `toggleSmooth`, `transform` (components compose); points named by packed-outline index; UFO point rules kept (`E_INVALID_OUTLINE`); the affine `apply` and `compose` helpers |
| `parts.rs` | Components and anchors: `glyph.addComponent` (base must exist, no cycle), `removeComponent`, `decompose` (nested, with transforms; `E_COMPONENT_CYCLE`, `E_COMPONENT_DEPTH` past 32, `E_LIMIT_EXCEEDED` past a budget of 1,000,000 visited components and drawn points; a base missing from the layer is drawn from its source's default layer), `addAnchor`, `moveAnchor`, `removeAnchor` |
