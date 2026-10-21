# crates/tf-ports/

Crate `tf-ports`, layer `application`: the ports the engine calls and adapters implement
(implementation plan §5.10). M1 holds only `JournalStore` (Step 8) and, from Step 13,
`FontRepository` (M1 deviation 7). It depends on no other crate, and no engine type
appears in it. Up: [crates/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `Cargo.toml` | Crate manifest: no dependencies |

| Subfolder | Context |
|---|---|
| `src/` | [CONTEXT.md](src/CONTEXT.md): the port traits |
