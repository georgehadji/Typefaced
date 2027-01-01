# crates/tf-cff/tests/

Up: [tf-cff/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `read_back.rs` | Builds small tables and reads them back: read-fonts checks the Name INDEX, charset SIDs (standard and custom), widths, FontBBox, FontMatrix and the exact charstring commands (also of 300 mixed outlines that use every operator) and the FontInfo; skrifa draws the glyphs from a minimal sfnt with identical points (units per em 1000 and 2048). Also `bounds` (including a float-noise case from Inria Sans) and every builder error |
