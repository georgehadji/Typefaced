# crates/tf-io/tests/

Integration tests of `tf-io`. They write only into the system temp dir. Up:
[tf-io/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `ufo.rs` | Fixture tests: G1 (a)–(d) on `tests/fixtures/min.ufo` and on a rich UFO built with norad in a temp dir (layers, object libs, guidelines, kerning with an empty first side, data, images, unknown files); G10 file names; a model edit reaches the `.glif`; saving without a session; refused input (G3 comment, `E_UFO_MALFORMED`, size limit, every path-escape form, junction and file symlink, binary-plist `Uid`); orphan `public.objectLibs`; unlisted layer-folder files dropped and reported; `.tf-old` recovery (restored when the target is missing, kept and blocking the next save otherwise) |
| `edits.rs` | Review tests: edits to every part of a source save and reach a byte fixpoint; layer add, rename, swap and remove; a new font's default layer name; a kept folder never overwrites one norad writes; refused case aliases and duplicate glif names, non-PNG images, a UFO folder that is a link, swap siblings that are links (never followed) |
| `corpus.rs` | Ignored corpus tests (`cargo xtask corpus fetch` first): G1 on every corpus UFO norad loads, printing kept files and every G1(d) difference; the full-load timing of one Inria Sans style |

| Subfolder | Context |
|---|---|
| `common/` | [CONTEXT.md](common/CONTEXT.md): temp dirs and the G1 checks |
