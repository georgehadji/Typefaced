# crates/tf-platform/

Crate `tf-platform`, layer `adapter`: OS services (implementation plan §5.18). It holds the
per-user data folder that the app and the command line share, the AI settings with their kill
switch (ADR-0009, §6.7) and the audit log. Up: [crates/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `Cargo.toml` | Crate manifest: `tf-ports` (the `AuditLog` port), `dirs` (the user's data folder, found as Tauri does) and `dunce` (readable canonical paths), both already in the tree through Tauri; `serde`, `serde_json`, `thiserror` |

| Subfolder | Context |
|---|---|
| `src/` | [CONTEXT.md](src/CONTEXT.md): data folder, AI settings, audit log, JSON-lines file |
