# crates/tf-io/

Crate `tf-io`, layer `adapter`: the anti-corruption layer between norad 0.19.2 and
`tf-model` for UFO folders (implementation plan §5.17, ADR-0005). norad types never leave
it. It checks untrusted UFOs before norad parses them, maps them to the model following the
inventory table in `tf-model`'s crate docs, keeps the loaded `norad::Font` as a shadow so
saves keep glyph file names (gate G10), and saves through a synced temporary sibling. A save writes nothing that a load refuses, and says what the file does not hold. It loads and saves designspace projects (one model font, a source per UFO, the
designspace file kept byte for byte unless it changed), and reads and writes the `.typefaced`
package (a zip checked as untrusted input, extracted into a caller's work folder, written
deterministically). `Repository` implements the `tf-ports` `FontRepository` over all
three formats, and holds a lock against other programs while it loads or saves. It also
keeps a document's command journal in a file (`FileJournal`, the `tf-ports` port). Up:
[crates/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `Cargo.toml` | Crate manifest: `norad` with its `object-libs` feature (pulls `uuid`), `plist` (reads `layercontents.plist` and `contents.plist` before norad), `quick-xml` (the nesting check before norad and plist), `tf-model`, `tf-ports` (`JournalStore`), `thiserror`; `sha2` (the fingerprint of a project); `zip` with only `deflate-flate2-zlib-rs`, `serde`/`serde_json` (the package manifest) and `uuid` with `v4` (checks and makes project ids, names temporary files); the `journal` bench (no harness); `tf-commands` (a test checks every error code against `ErrorCode`) and `proptest` as dev-dependencies only |

| Subfolder | Context |
|---|---|
| `benches/` | [CONTEXT.md](benches/CONTEXT.md): journal append + sync timing |
| `src/` | [CONTEXT.md](src/CONTEXT.md): UFO, designspace and package load and save, mapping, atomic writes, the save lock, limits, errors, the journal file |
| `tests/` | [CONTEXT.md](tests/CONTEXT.md): fixture tests (G1 on `min.ufo` and a rich UFO, G10, refused input, what saves leave out or refuse, saves next to other programs, designspace projects, packages) and the ignored corpus tests |
