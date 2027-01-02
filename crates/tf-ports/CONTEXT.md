# crates/tf-ports/

Crate `tf-ports`, layer `application`: the ports the engine calls and adapters implement
(implementation plan §5.10). M1 holds only `JournalStore` (Step 8) and `FontRepository`
(Step 13; M1 deviation 7); M2 adds `FontCompiler`, M3 `AuditLog` and
`ProposalStore`. It depends only on `tf-model` (the
repository loads and saves model fonts); no engine type appears in it. Up: [crates/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `Cargo.toml` | Crate manifest: `tf-model` only |

| Subfolder | Context |
|---|---|
| `src/` | [CONTEXT.md](src/CONTEXT.md): the port traits |
