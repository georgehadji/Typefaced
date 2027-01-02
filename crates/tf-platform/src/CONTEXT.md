# crates/tf-platform/src/

Up: [tf-platform/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `lib.rs` | Crate docs and the public API (re-exports from the modules below) |
| `app_dirs.rs` | `AppDirs`: the per-user data folder (`for_user`, the one Tauri gives the app; `at` for tests and evals) and the names of the files and folders in it |
| `ai_settings.rs` | `AiSettings` (switch, projects, `Budgets`) and `AiSettingsFile`: `read`, `update` (under a lock file, through a temporary file) and `revoked`, which says why AI may not run on a project now. Missing, broken or unreadable means off; a broken file is never overwritten |
| `audit.rs` | `AuditFile`, the `AuditLog` adapter: one JSON line per tool call, texts over 64 KB cut with a mark |
| `json_lines.rs` | `JsonLines`: appends one JSON value per line, one writer at a time across processes; also under `tf-ai-host`'s usage ledger |
| `lock.rs` | `lock`: a file lock that gives up after a few seconds |
| `prompt.rs` | `prompt_secret` (the Windows credential dialog) and `confirm` (an OK-or-cancel question), one at a time; `Secret`, which cannot be printed and is overwritten when dropped. Holds the only `unsafe` code of the product. Nothing tests the dialogs themselves, only what goes in and comes out |
| `test_folder.rs` | `TestFolder`, a temp folder removed at the end of a test (tests only) |
