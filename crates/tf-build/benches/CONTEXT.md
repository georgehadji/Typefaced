# crates/tf-build/benches/

The export budget. Up: [tf-build/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `export.rs` | The Desktop pipeline (preflight, preparation, compiling) on InriaSans-Regular, loaded: 10 runs after one warm-up; exits 1 when p95 per 1,000 glyphs reaches 2 s for the TTF or 3 s for the OTF (M2 gate G9). Without the corpus it prints a skip message and succeeds. Run: `cargo bench -p tf-build --bench export` |
