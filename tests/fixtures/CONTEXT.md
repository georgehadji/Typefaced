# tests/fixtures/

Small, hand-made font sources committed to the repository. Up: [tests/CONTEXT.md](../CONTEXT.md).

## min.ufo/

A minimal UFO 3 font, family "Typefaced Test" Regular, 1000 units per em. There is no
`CONTEXT.md` inside it on purpose: it is a UFO package, and extra files would change the
fixture.

| File | What it does |
|---|---|
| `min.ufo/metainfo.plist` | UFO format version 3, creator `com.typefaced.fixtures` |
| `min.ufo/fontinfo.plist` | Family and style names, units per em, ascender, descender, x-height, cap height |
| `min.ufo/layercontents.plist` | Maps the default layer to `glyphs/` |
| `min.ufo/glyphs/contents.plist` | Maps glyph names to `.glif` file names |
| `min.ufo/glyphs/_notdef.glif` | `.notdef`: two contours (box and counter), advance 500 |
| `min.ufo/glyphs/space.glif` | `space`: advance 250, no contours |
| `min.ufo/glyphs/A_.glif` | `A`: two contours, advance 600 |
| `min.ufo/glyphs/O_.glif` | `O`: two curved contours (outer and counter), advance 640 |
| `min.ufo/glyphs/acute.glif` | `acute`: accent, one contour, advance 300 |
| `min.ufo/glyphs/A_acute.glif` | `Aacute`: composite, two components (`A` + `acute`), no contours, advance 600 |

## ligatures.ufo/

The font of every ligature test and demo, family "Typefaced Ligatures" Regular, 1000 units per
em: it has the ligature glyphs and **no feature code**, which a test or an agent adds. Like
`min.ufo`, it has no `CONTEXT.md` inside.

| File | What it does |
|---|---|
| `ligatures.ufo/metainfo.plist`, `ligatures.ufo/fontinfo.plist`, `ligatures.ufo/layercontents.plist`, `ligatures.ufo/glyphs/contents.plist` | As in `min.ufo` |
| `ligatures.ufo/glyphs/_notdef.glif`, `ligatures.ufo/glyphs/space.glif` | The glyphs of `min.ufo` |
| `ligatures.ufo/glyphs/f.glif` | `f`: one contour with curves, advance 300 |
| `ligatures.ufo/glyphs/i.glif` | `i`: two contours (stem and dot), advance 240 |
| `ligatures.ufo/glyphs/l.glif` | `l`: one contour, advance 240 |
| `ligatures.ufo/glyphs/f_i.glif` | `f_i`: composite of `f` and `i`, advance 500, no code point |
| `ligatures.ufo/glyphs/f_l.glif` | `f_l`: composite of `f` and `l`, advance 500, no code point |
