# crates/tf-qa/src/

Up: [tf-qa/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `lib.rs` | `CHECKS`: every check with its id and the profiles that run it. `run(font, profile)`: the findings, blocking ones first |
| `subject.rs` | `project(font)`: the masters an export reads and their numbers as an `export::Project`. `Subject`: these and the findings so far |
| `glyphs.rs` | Checks `notdef`, `space`, `codepoints`, `contours`, `components`, `numbers`, `clipping` (`winAscent`, `winDescent`) |
| `names.rs` | Checks `fileNames` (Windows device names norad does not escape), `glyphNames` (names in the font), `characters` (not allowed in XML) |
| `designspace.rs` | Checks `designspace` and `compatibility` (what `tf-interp` refuses) and `features` (feature code of the masters that fontc cannot merge) |

| Subfolder | Context |
|---|---|
| `export/` | [CONTEXT.md](export/CONTEXT.md): the component and number rules, on plain data |
