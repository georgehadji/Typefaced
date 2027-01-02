# crates/tf-ports/src/

Up: [tf-ports/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `lib.rs` | Crate docs, `JournalStore` (append one opaque line, flush, read every complete line, `new_base_folder` for a copy of the document as it was opened, clear; a torn last line is dropped) and `complete_lines`, the line split that drops a torn tail |
| `audit.rs` | `AuditLog` (`record` one tool call), `AuditEntry` (time, caller, project, tool, input, result or error, duration) and `AuditCaller` (an app session or an MCP client) |
| `compiler.rs` | `FontCompiler` (`compile_ttf`, static or variable, and `compile_otf`, both from a model font; `version`) and `CompileRequest` (the file the document came from, a shared folder and, for one style of a designspace, its master: where feature code may include files from) |
| `packaging.rs` | `Woff2Codec` (`encode` a font as WOFF2), `Hinter` (`hint_ttf` a static TTF, `version` for the build report) and `HintOptions` (the sizes to hint for) |
| `output.rs` | `OutputSink`: the folder an export writes to (`check` a name before the build, `write` a whole file) |
| `proposal.rs` | `ProposalStore`: where the proposals of agents without the app wait (`add` opaque bytes for an ID, `list`, `read`, `remove`) |
| `repository.rs` | `FontRepository` (`load` by path, `fingerprint` of a project's content, `save` in place with `force`, `save_as` to a format and path with `overwrite`, both with what the file does not hold, `resume` a saved file after a crash with the document's own IDs, `close`), `SessionId`, `Format`, `Loaded` (font, warnings, read-only, session), `Saved` (session, warnings), `PortError` (`without_folder` takes a folder's name out of its message; a stable code as text) |
