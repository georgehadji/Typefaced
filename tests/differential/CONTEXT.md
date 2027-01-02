# tests/differential/

Compares our fonts with fontmake's builds of the same sources (M2 gate G7), for the
`build-corpus` job of `ci.yml`. Up: [tests/CONTEXT.md](../CONTEXT.md).

To run it, build our fonts as [tests/ci/](../ci/CONTEXT.md) says, install `requirements.txt` with
`pip install --require-hashes`, then:

1. `python tests/differential/build_reference.py target/fontmake`
2. `python tests/differential/compare_tables.py target/tmp/corpus-fonts target/fontmake`
3. `cargo xtask differential target/tmp/corpus-fonts target/fontmake`

| File | What it does |
|---|---|
| `build_reference.py` | Builds Inria Sans Regular and Source Sans 3 Regular (an instance) as TTF and OTF, and the variable Exo 2 Italic, with fontmake; the files get the names of `crates/tf-build/tests/corpus.rs` |
| `compare_tables.py` | The glyph order, `cmap`, advances, `head`, `hhea`, `OS/2` and names 1, 2, 4 and 6 must be equal |
| `known-differences.toml` | The glyphs that may look different, each with its largest difference and the reason; read by `cargo xtask differential` |
| `requirements.in` | The version of fontmake |
| `requirements.txt` | fontmake and all it needs, with hashes; its first lines say how it is generated |
| `test_compare_tables.py` | Test of the comparison: `python -m unittest discover tests/differential` |
