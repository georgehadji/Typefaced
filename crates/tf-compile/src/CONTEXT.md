# crates/tf-compile/src/

Up: [tf-compile/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `lib.rs` | `compile_to_ttf(path)`: checks a `.ufo` or `.designspace` (`preflight/`), then compiles it to TTF bytes (static or variable) with fontc's default options. `compile_to_otf(path)`: a `.ufo` to OTF (`compile_to_ttf`, then `ttf_to_otf` with the UFO's outlines). `compile_to_ttf_with` and `compile_to_otf_with` take `CompileOptions`: a shared folder that feature code may include files from. `CompileError` covers an unsupported source, the findings of the checks, a fontc error (for feature code with the line and column of each problem) or panic (caught and turned into an error), and the OTF errors: UFO reading, bad source outlines, a glyph without a source outline, an unreadable or unconvertible TTF, CFF writer and table errors, and a temporary project that cannot be written |
| `compiler.rs` | `Compiler`, the `FontCompiler` adapter: checks a model font with the rules of `preflight/`, copies the feature files it includes into a temporary folder, writes the font there with `tf_io::write_scratch`, compiles that as `lib.rs` does, and removes the folder, whose name no error has. `CompileError::code`: the stable code of every error |
| `otf.rs` | `ttf_to_otf(ttf, outlines)`: builds the `CFF ` table in the TTF's glyph order (names from `post`, PostScript name from `name`; FontInfo texts from `name`, weight from `OS/2`, angle and underline from `post`), takes a `.notdef` fontc made up from `glyf` (contours reversed), drops `glyf`, `loca`, `cvt `, `fpgm`, `prep`, `hdmx`, `LTSH`, `VDMX`, `gasp`, `DSIG`, writes `maxp` 0.5 and `post` 3.0, recomputes the `head` box, `hmtx` left side bearings and `hhea` extents from the cubic bounds, gives every glyph a full metric, and copies every other table byte for byte; `FontBuilder` sets `OTTO` and the checksums. Rejects variable fonts, `vmtx`, fonts that already have CFF and a bad `numberOfHMetrics` |
| `source.rs` | `SourceOutlines`: cubic outlines by glyph name. `from_ufo` reads the default layer with norad, decomposes components through their transforms once per glyph (reversing mirrored ones; cycles, deep nesting and outlines over 65,536 elements are errors), leaves out `public.skipExportGlyphs` and names glyphs as fontc does (`public.postscriptNames`, cleaned; a name that is taken gets `.N`, in glyph order). Also built from (name, path) pairs |
| `hint.rs` | `Ttfautohint`, the `Hinter`: runs the ttfautohint program at a configured path once per font, without a shell, in its own temporary folder with fixed file names, and stops it after a timeout. Refuses variable fonts and fonts without `glyf`, and checks the output. `E_TOOL_MISSING` when the program is not there, `E_HINTING_FAILED` with the exit status and the start of stderr otherwise |
| `woff2.rs` | `Woff2`, the `Woff2Codec`: packs a TTF or OTF with woofwoof at the highest Brotli quality; `E_WOFF2_FAILED` for data that is not a font |

| Subfolder | Context |
|---|---|
| `preflight/` | [CONTEXT.md](preflight/CONTEXT.md): the checks before a compile; the component and number rules are in `tf-qa` |
