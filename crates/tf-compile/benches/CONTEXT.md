# crates/tf-compile/benches/

Timing of the compiler, from a UFO path and from the model through the port. A diagnostic: it has no gate.
Up: [tf-compile/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `export.rs` | Compiles the corpus style InriaSans-Regular to TTF and to OTF, from its files and from the model, 10 runs each after one warm-up; prints p50, p95 and the time per 1,000 glyphs. Without the corpus it prints a skip message and succeeds. Run: `cargo bench -p tf-compile --bench export` |
