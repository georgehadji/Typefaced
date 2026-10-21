# crates/tf-engine/proptest-regressions/

Seeds that proptest wrote when a property of this crate failed; proptest replays each seed
before it generates new cases. Commit new seeds with the fix they found. Up:
[tf-engine/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `sandbox.txt` | Seeds of `src/sandbox.rs`: a sandbox delete that leaves kerning naming the deleted glyph, and the same left by the document (Step 7, M1 deviation 17) |
