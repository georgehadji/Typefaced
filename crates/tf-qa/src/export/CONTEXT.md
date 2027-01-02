# crates/tf-qa/src/export/

What a font file cannot hold, and what would crash fontc or change the font without a word
(ADR-0006, amendment of 2027-01-01). Used by the checks of this crate and, on the files fontc
reads, by `tf-compile`. Up: [src/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `mod.rs` | `Project`: the numbers and components of each master as plain data (it can hold what a model refuses, such as NaN), the default master, the glyphs the font gets, the component graph over all masters. `Problem` |
| `graph.rs` | `measure`: loops, depth and expanded size of things that use each other, with its own stack, each node once; used for components and, in `tf-compile`, for includes |
| `components.rs` | Rule: no component loops, at most 64 levels, at most 1,000,000 expanded points, every base glyph exists |
| `numbers.rs` | Rule: coordinates, anchors, advances, kerning, metrics and bit numbers fit the field a font stores them in, em size 16 to 16,384; outlines with their components written out fit too, and are at most 32,767 wide and high. `reaches`: what each glyph covers |
