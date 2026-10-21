# crates/tf-ports/src/

Up: [tf-ports/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `lib.rs` | Crate docs, `JournalStore` (append one opaque line, flush, read every complete line, clear; a torn last line is dropped) and `complete_lines`, the line split that drops a torn tail |
| `repository.rs` | `FontRepository` (`load` by path, `save` in place with `force`, `save_as` to a format and path with `overwrite`, `close`), `SessionId`, `Format`, `Loaded` (font, warnings, read-only, session), `PortError` (a stable code as text) |
