# crates/tf-compile/tests/

Integration tests. The corpus tests are marked `#[ignore]` and need the pinned corpus:
`cargo xtask corpus fetch`, then `cargo test -p tf-compile -- --ignored`.
Up: [tf-compile/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `compile_fixture.rs` | Compiles `tests/fixtures/min.ufo` and checks the TTF with skrifa: glyph count, `cmap`, the contours of `A`. Also checks the error cases: unsupported extension, a fontc panic, a missing source |
| `corpus.rs` | Corpus-backed checks: every style of the static family compiles, a variable family whose masters share one feature file compiles, Source Sans 3 needs its shared folder for its feature files and compiles with a weight axis without them, and a master that includes a file of its family compiles once the family's folder is named |
| `port.rs` | The `FontCompiler` port: the fixture, a two-master designspace with different kerning and (ignored) the corpus give the same tables from the model as from their files; includes from the font's folder, its UFO and the shared folder, and refused ones; production names that collide; the code of every kind of error; no temporary folder left after any of them |
| `preflight.rs` | The checks before a compile, on small UFOs and designspaces it writes: component loops, a chain of 6,000, doubling, missing bases, numbers at and past the limits, wide outlines, problems in one master, masters with different feature code (a kerning value that varies, code that cannot be merged), includes that are absolute, climb out, lead through links, loop or multiply, and the shared folder; one font with five problems gives five findings. Each case for TTF and, for a UFO, OTF |
| `designspace_v5.rs` | Writes small designspace 5 documents and pins what fontc makes of each feature (discrete axis, labels, mappings, variable-fonts, instances). A changed outcome after a fontc upgrade fails on purpose: update ADR-0006's table with it |
| `otf.rs` | Spike 2 round trip: converts the fixture (and, ignored, every corpus static style) to OTF and checks that skrifa draws every glyph with the rounded, decomposed source points, `Aacute` = `A` + `acute` moved by the offset, advances, `head`/`hmtx`/`hhea` bounds, `cmap`/`name`/`OS/2`/`GSUB`/`GPOS`/`GDEF`/`STAT` byte-identical, dropped tables, `maxp` 0.5, `post` 3.0, checksums, CFF names and FontInfo texts; a source without `.notdef` (fontc's box, reversed); `DSIG` dropped. Also the error cases |
| `hint.rs` | The ttfautohint adapter with a fake program: command line, exit status and stderr in the message, timeout, missing program, unusable output, refused fonts; ignored, with the real program (`TTFAUTOHINT=<path>`, or the one from `cargo xtask tools fetch`): the fixture gets `fpgm`, `prep` and `cvt `, and keeps its names, widths and characters |
| `woff2.rs` | Packs the fixture as static TTF, OTF and variable TTF, unpacks it with woofwoof and compares every table and outline (`head` apart from its checksum and the repacked flag); data that is not a font is refused |

| Subfolder | Context |
|---|---|
| `bin/` | [CONTEXT.md](bin/CONTEXT.md): the program that stands in for ttfautohint |
| `data/` | [CONTEXT.md](data/CONTEXT.md): input files for the tests |
