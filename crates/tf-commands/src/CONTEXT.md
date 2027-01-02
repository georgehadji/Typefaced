# crates/tf-commands/src/

Up: [tf-commands/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `lib.rs` | Crate root: the `catalog!` macro that declares a catalog enum and its id enum from one list; `AppInfo { name, version }`, the type exported to TypeScript today |
| `build.rs` | What `export.build` tells a client: `Stage` and `Progress` while it runs, the `BuildReport` at the end |
| `command.rs` | The 33 commands (`Command`, `CommandId`) and their payload DTOs: `u32` id newtypes, transforms, kerning pairs, `fontinfo` values. `Command::kind` makes `doc.saveAs` and `export.build` with `overwrite` destructive |
| `query.rs` | The 8 queries (`Query`, `QueryId`), their payloads and their response DTOs (`FontSummary`, `GlyphPage`, `GlyphDetail`, `Kerning`, `Features`, `Findings`, `ShapedText`), and `QueryResponse`, any of them |
| `registry.rs` | One `Descriptor` per command and query (title, description, example, kind, workspaces, AI exposure, parallel safety); the `fontinfo.plist` keys `font.setInfo` accepts; the strict JSON Schema of each payload (every field required, optional fields nullable, no keyword that Claude's strict tool schemas refuse); the schema snapshot test |
| `error.rs` | `CommandError` and `ErrorCode`: every stable `E_*` code |
| `packed.rs` | `PackedOutline` and the binary codecs of packed outlines and `glyph.movePoints`: little-endian, validated, never panic; the shared point-flag check (also `Point::validate`), the open bit only on a line point that starts a contour |
| `patch.rs` | `Patch`, what the engine sends the UI replica: moved points (`glyph.movePoints` layout), whole layer outlines, JSON `PatchOp`s (glyph, layer, font data, designspace); its binary codec. `FontEntity` names one item of a source's font data |
| `sandbox.rs` | Sandbox DTOs: `Entity` (fork glyph, new glyph by name, font data, designspace), the `ChangeSet` of `query.diff`, the `ChangeSelection` a merge takes and its `MergeReport` (conflicts with their reasons, merged new glyphs with their IDs), and an agent's `Proposal` (changes, changed lines of feature code, commands) |
| `tools.rs` | The tools of an agent: one `ToolDef` per AI-exposed entry except `export.build` (`glyph.create` is `glyph_create`), `call_from` (a tool call to a `Command` or `Query`, with errors a model can act on), `offers` (whether agents get a command), the `Playbook` table (tools, models, `max_tokens`, cost limit). Holds the contract test against Claude's limits for strict tools |

| Subfolder | Context |
|---|---|
| `snapshots/` | [CONTEXT.md](snapshots/CONTEXT.md): insta snapshots of the payload schemas |
