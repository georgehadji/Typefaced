# crates/tf-shape/src/

Up: [tf-shape/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `lib.rs` | `open` (font bytes), `Settings` (features in HarfBuzz syntax, direction, script, language), `check_text` and `shape`: glyph names, clusters, advances and offsets in font units. Limits the text, turns a panic of harfrust into a `ShapeError` and gives each error its stable code |
| `shaper.rs` | `Shaper`, the engine's `ShapeService` over the `FontCompiler` port: compiles the asked source alone with its own feature code, keeps the last font that compiled (not when the code has includes), and gives a compile error as the answer, without folder names or lines of included files |
