# crates/tf-engine/src/

Up: [tf-engine/CONTEXT.md](../CONTEXT.md).

| File | What it does |
|---|---|
| `lib.rs` | Crate docs, module list and re-exports |
| `build.rs` | `export.build`: the `BuildService` trait that the composition root implements, the `BuildJob` it gets, and `run`, which turns a panic into an error so that the actor and its document live on. Holds the tests over a fake service (report, progress, cancel, refusals) |
| `ctx.rs` | `ExecCtx` (origin, transaction, sandbox, base revision, `at_ms`), `Origin`, `Revision`, `TxnId` (the last three serialize into the journal) |
| `document.rs` | `Document`: runs commands (context checks, reducer, history), `doc.undo`/`doc.redo`, transactions (`begin`, `commit`, `rollback`) and sandboxes (`fork`, commands routed by `ctx.sandbox`, `diff`, `merge` as one undo step, `discard`); `DocState` and `Outcome`. Holds the history property tests over generated command sequences |
| `engine.rs` | The document actor: `Engine` (`open` starts a journal, `recover` loads what a journal starts from, replays it and opens the last saved file again; the clock; `with_repository`, `create` runs `doc.new`/`doc.open`), the actor's file commands (`doc.save`, `doc.saveAs`, `doc.close`: outside transactions and sandboxes, not replayed; what a saved file does not hold comes back as `Event::Warning`s; the first save puts the base, a copy of the font as it was opened, next to the journal, and every save is noted in it; a save without a base ends the journal; a closed document refuses every call), `DocHandle` (blocking calls through an `mpsc` mailbox, `snapshot` through `ArcSwap::load`, `subscribe`, `is_journaled`), `EngineEvent` (document changes with their patch; the end of the journal). Holds the concurrency, lock-free snapshot, event-order, journal-failure and recovery tests |
| `files.rs` | File-command support: `Files` (repository, session, path, read-only, the font last saved, whether the journal has a base, why `doc.save` is refused after a recovery, closed), the `blank` template (one source, 1000 units per em, `.notdef` and `space`), `DocFormat` → `Format` ↔ extension, port errors to stable codes. Holds the file-command tests over an in-memory repository fake (every command and error code) |
| `journal.rs` | The command journal: `Header` (with a fingerprint of what each ID stands for), `Record` and `Op` as JSON lines (calls, and notes on the base and on saves), `initial` (what a journal starts from), `apply` (the one call path of the actor and the replay), `replay` (revision check per record; an unfinished transaction is rolled back), `JournalError`, `MemoryJournal`. Holds the cut-journal replay property test, its step generator (shared with `recovery.rs`), a case-coverage test and the bit-for-bit test of numbers |
| `recovery.rs` | Tests only: `Engine::recover` on real files (`tf-io`). Edits that depend on something from before a save, a power cut before each write of a save, a file another program changed, other glyph IDs, and random sessions recovered after every call |
| `sandbox.rs` | The three-way merge of a sandbox (take theirs, `bothChanged`, `nameInUse`, `danglingReference` until no reference breaks; new glyphs by name, fresh IDs in creation order) and the mapping of sandbox entities and change sets to their DTOs. Holds the four sandbox property tests, a whole-font oracle for broken references and a case-coverage test |
| `history.rs` | `History`: undo/redo stacks of `Arc<DocState>` with labels and touched entities, the cap (200 by default) and coalescing (`CoalesceKey`, 500 ms window, `User` commits only) |
| `map.rs` | DTO ↔ model conversions (IDs, names a command writes and names it only looks up, texts, code points, finite units, glyph, glyph-layer and source lookup, packed outlines and point flags both ways, the open bit included, transforms both ways, wire counts) and `ModelError` → stable error code |
| `patch.rs` | `patch`: the `tf_commands::Patch` for the UI replica, from the state and what a change touched: moved points only, whole outlines of changed layers, JSON ops for glyphs, layers, font data and the designspace |
| `query.rs` | The catalog's queries: on a `DocState`, `query.fontSummary`, `listGlyphs` (glyph order: `public.glyphOrder`, then by ID), `getGlyph`, `kerning`, `features`, and `qa.run`; on a `Document`, `query.diff` (a sandbox's changes). The glyph summary and glyph-layer DTOs that patches reuse |

| Subfolder | Context |
|---|---|
| `reduce/` | [CONTEXT.md](reduce/CONTEXT.md): the dispatch and one reducer file per command family |
