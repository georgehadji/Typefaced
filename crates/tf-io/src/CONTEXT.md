# crates/tf-io/src/

Up: [tf-io/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `lib.rs` | Crate docs (the G1 round-trip contract), module list and re-exports |
| `designspace.rs` | `load_designspace` (16 MiB file limit; at most `MAX_SOURCES` (1,000) sources; every source `filename` checked as a plain relative path through no link before anything opens; each UFO loaded once even when sparse masters share it, its layer IDs after the previous source's; glyphs merged by name; the default source is the master at the mapped default location) and `save_designspace` (every master must still name the UFO it was loaded from; no link on the target paths; each UFO through its own `UfoSession`; the designspace file keeps its loaded bytes unless the designspace changed, M1 deviation 19; temp file, sync, rename; nothing written when the bytes match; a changed source set is refused); `DesignspaceSession` |
| `ufo.rs` | `load_ufo` (finishes an interrupted save, runs the checks, lets norad parse, drops `public.objectLibs` that no object owns, keeps unknown top-level files as bytes, lists layer-folder files `contents.plist` does not name) and `save_ufo` (applies the model to a copy of the shadow font, norad writes `<target>.tf-tmp`, then the retried folder swap through `<target>.tf-old` and `<target>.tf-done`; a `.tf-old` next to a target is never deleted and blocks the next save); `UfoSession`; the G3 error mapping |
| `mapping.rs` | Pure norad ↔ model conversions: the designspace and its nested types both ways; plist values (a binary-plist `Uid` is refused), font info through `plist::to_value`/`from_value`, glyph layers and their value objects, kerning (empty first sides come back from the shadow), groups, stores; `font_from_norad` and `apply_to_norad` (G10: existing glyphs and layers keep their file and folder names) |
| `limits.rs` | Checks before norad parses: no links inside the UFO, 16 MiB per file, 512 MiB per UFO, 100,000 glyphs per layer, 1,000 layers, 1,000,000 entries, depth 32; every name in `layercontents.plist` and `contents.plist` must be an exact entry of its folder, used once, and top-level names may not differ from norad's only in case; plain single-component names in `layercontents.plist` and `contents.plist` (no absolute, UNC, drive-relative, `..`, colon, trailing dot or space, or device names); `check_relative_path` for Steps 10 and 11 |
| `journal.rs` | `FileJournal`: `line
` records, `sync_data` on every flush; `open` goes on with a journal and cuts off a torn last line, `create` starts a new one; reading drops a torn tail |
| `error.rs` | `IoError` and its stable codes (`E_IO`, `E_LIMIT_EXCEEDED`, `E_PATH_OUTSIDE_PROJECT`, `E_UFO_UNSUPPORTED_XML`, `E_UFO_MALFORMED`, `E_INVALID_FIELD`, `E_SAVE_FAILED`) |
