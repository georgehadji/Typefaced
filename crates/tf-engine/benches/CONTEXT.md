# crates/tf-engine/benches/

Plain timing and memory programs (no harness, no criterion; M1 deviation 10). Each prints
its numbers and exits with status 1 when its budget fails. CI runs both in the `windows`
job. Up: [tf-engine/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `commit.rs` | The commit gate (G6, ADR-0002): decode the binary `glyph.movePoints` bytes, `Document::execute`, build and encode the patch, for 1, 100, 1,000 and 5,000 points of a 5,000-point glyph in a 1,000-glyph font with 200 undo steps; 1,000 samples each. Budget: p95 < 8 ms. Run: `cargo bench -p tf-engine --bench commit` |
| `memory.rs` | The memory budgets (G8) with a counting global allocator (the one file allowed `unsafe_code`): 1,000 glyphs with 200 undo steps < 500 MB (§10.4); 30,000 glyphs, 200 single-glyph edits grow live bytes by ≤ 10% (ADR-0017); an agent's session of 200 edits leaves ≤ 1% when it goes away (ADR-0010). Run: `cargo bench -p tf-engine --bench memory` |

| Subfolder | Context |
|---|---|
| `common/` | [CONTEXT.md](common/CONTEXT.md): the fonts and edits both benches share |
