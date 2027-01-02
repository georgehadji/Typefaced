# tests/ci/

Checks of built fonts with tools that are not ours, for the `build-corpus` job of `ci.yml`.
Up: [tests/CONTEXT.md](../CONTEXT.md).

The fonts come from `cargo test -p tf-build --profile bench --test corpus -- --ignored`, which
writes them to `target/tmp/corpus-fonts/`.

| File | What it does |
|---|---|
| `check_fonts.py` | `python tests/ci/check_fonts.py <folder> [--fontspector <program>]`: OTS and a `ttx` round trip on every font, fontspector's `opentype` profile on every TTF and OTF; exits 1 after any problem |
| `fontspector-exceptions.toml` | The fontspector results that are accepted, each with a reason and approved by the user (M2 gate G6) |
| `requirements.txt` | The pinned Python tools with their hashes: opentype-sanitizer, fonttools, brotli |
| `test_check_fonts.py` | Tests of the rules for fontspector results: `python -m unittest discover tests/ci` |
