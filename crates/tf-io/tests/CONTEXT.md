# crates/tf-io/tests/

Integration tests of `tf-io`. They write only into the system temp dir. Up:
[tf-io/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `ufo.rs` | Fixture tests: G1 (a)–(d) on `tests/fixtures/min.ufo` and on a rich UFO built with norad in a temp dir (layers, object libs, guidelines, kerning with an empty first side, data, images, unknown files); G10 file names; a model edit reaches the `.glif`; saving without a session; refused input (G3 comment, `E_UFO_MALFORMED`, size limit, every path-escape form, junction and file symlink, binary-plist `Uid`); orphan `public.objectLibs`; unlisted layer-folder files dropped and reported; `.tf-old` recovery (restored when the target is missing, kept and blocking the next save otherwise) |
| `edits.rs` | Review tests: edits to every part of a source save and reach a byte fixpoint; layer add, rename, swap and remove; a new font's default layer name; a kept folder never overwrites one norad writes; refused case aliases and duplicate glif names, non-PNG images, a UFO folder that is a link, swap siblings that are links (never followed) |
| `designspace.rs` | A generated project (two UFOs, Bold first, a sparse `support` layer master, a comment, copy and mute flags, an instance `<info/>`): one font with a source per UFO and the right default, G1 with the designspace bytes kept, an edit reaching only its `.glif`, a changed designspace written by norad, save-as, refused source paths (`..`, absolute, drive, UNC, backslash, device, a link), broken projects with their codes, two spellings of one UFO, the `tf-compile` discrete-axis fixture; review cases: a master moved to another UFO and a save-as through a planted link are refused, over `MAX_SOURCES` sources is `E_LIMIT_EXCEEDED` |
| `package.rs` | `.typefaced` packages written as another tool would (unsorted, folder entries absent, today's timestamps): a single-UFO and a designspace project round trip, two saves and a load-and-save give the same bytes, the output is sorted with fixed timestamps, no extra fields, PNG stored; `assets/`/`ai/` bytes and unknown manifest fields survive; an edit reaches the package; a newer `formatVersion` is read-only and not saved; kept files outside `assets/`/`ai/` are refused on save; a save never writes what its load refuses (a 1 MiB repetitive asset is stored and reloads, colliding kept names are refused). The malicious-archive cases are unit tests in `src/package.rs` |
| `corpus.rs` | Ignored corpus tests (`cargo xtask corpus fetch` first): G1 on every corpus UFO norad loads, printing kept files and every G1(d) difference; G1 on every corpus designspace whose file and UFOs norad loads (refusals listed: two by norad, three with a `../` source); the full-load timing of one Inria Sans style |

| Subfolder | Context |
|---|---|
| `common/` | [CONTEXT.md](common/CONTEXT.md): temp dirs and the G1 checks |
