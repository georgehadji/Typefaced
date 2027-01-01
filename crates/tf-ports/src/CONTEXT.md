# crates/tf-ports/src/

Up: [tf-ports/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `lib.rs` | Crate docs, `JournalStore` (append one opaque line, flush, read every complete line, `new_base_folder` for a copy of the document as it was opened, clear; a torn last line is dropped) and `complete_lines`, the line split that drops a torn tail |
| `compiler.rs` | `FontCompiler` (`compile_ttf`, static or variable, and `compile_otf`, both from a model font; `version`) and `CompileRequest` (the file the document came from and a shared folder: where feature code may include files from) |
| `repository.rs` | `FontRepository` (`load` by path, `save` in place with `force`, `save_as` to a format and path with `overwrite`, both with what the file does not hold, `resume` a saved file after a crash with the document's own IDs, `close`), `SessionId`, `Format`, `Loaded` (font, warnings, read-only, session), `Saved` (session, warnings), `PortError` (a stable code as text) |
