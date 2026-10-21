# crates/tf-io/benches/

Plain timing programs (no harness, no criterion; M1 deviation 10). Not run in CI: a shared
runner's disk says little about a user's machine. Up: [tf-io/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `journal.rs` | Journal append + `sync_data` of a typical record, 1,000 samples in the system temp dir; prints p50, p95 and p99. Budget: p95 < 8 ms (M1 Step 8). Run: `cargo bench -p tf-io --bench journal` |
