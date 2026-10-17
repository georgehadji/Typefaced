# crates/tf-io/tests/

Integration tests of `tf-io`. They write only into the system temp dir. Up:
[tf-io/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `ufo.rs` | Fixture tests: G1 (a)–(d) on `tests/fixtures/min.ufo` and on a rich UFO built with norad in a temp dir (layers, object libs, guidelines, kerning with an empty first side, data, images, unknown files); G10 file names; a model edit reaches the `.glif`; saving without a session; refused input (G3 comment, size limit, every path-escape form, junction and file symlink, binary-plist `Uid`); orphan `public.objectLibs`; `.tf-old` recovery |
| `corpus.rs` | Ignored corpus tests (`cargo xtask corpus fetch` first): G1 on every corpus UFO norad loads, printing kept files and every G1(d) difference; the full-load timing of one Inria Sans style |

| Subfolder | Context |
|---|---|
| `common/` | [CONTEXT.md](common/CONTEXT.md): temp dirs and the G1 checks |
