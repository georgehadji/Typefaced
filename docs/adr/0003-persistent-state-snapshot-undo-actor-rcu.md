# ADR-0003: Persistent immutable state; snapshot undo; actor + read-copy-update
Status: Accepted · Date: 2026-09-29

Source: [implementation plan](../implementation-plan.md) §2 (principles 3, 5), §3.1, §3.3, §3.4, §5.1, §5.12, §9, §10.4, §10.5, §14 (M1); [research](../research.md) §5; [M0 plan](../../plans/typefaced-m0-foundations-and-spikes.md) Step 3.1.

## Context

- The engine needs undo and redo, sandboxes for AI proposals, background jobs, autosave and crash recovery (§5.12).
- Many parts read the document at once (UI patches, queries, jobs, autosave), and readers must never block (§3.3, §5.12).
- Principle 3: document state is persistent and structurally shared; one actor writes; everyone else reads snapshots without locks (§2).

## Decision

- **Persistent, structurally shared state** (§5.1). Cloning a whole `Font` copies a handful of pointers. `Arc<Glyph>` and `Arc<Layer>` are shared across snapshots, and copy-on-write happens through `Arc::make_mut` inside reducers only. The collection behind the glyph table is decided by [ADR-0017](0017-persistent-collections.md).
- **Pure reducers** (§5.12): `(DocState, Command) -> Result<(DocState, Vec<DomainEvent>, TouchedSet)>`.
- **One actor per open document** is the only writer. Its mailbox serialises writes (§3.3, §5.12).
- **Read-copy-update.** The latest snapshot is published through `ArcSwap`. Readers get it without locks and without messaging the actor (§3.3).
- **Snapshot undo** (§5.12). History is a list of `Arc<DocState>` roots with labels. Continuous gestures such as nudges merge within a 500 ms window. A transaction turns several commands into one undo step.
- **Background jobs** compute on a snapshot and commit their results as ordinary commands carrying their base revision. The engine accepts them, re-bases them, or asks for a recompute (optimistic concurrency; §3.3, §5.12).
- **A command journal** per document (append-only) serves crash recovery and auditing. It is not the primary storage (§3.1, §5.12).

## Consequences

- Undo is correct by construction. The same mechanism gives AI sandboxes, background jobs and lock-free autosave (§3.4).
- There is no shared mutable document state and no lock around it, so the engine is deadlock-free by construction (§10.5).
- Autosave writes immutable snapshots from a background task without locking (§9).
- History holds many snapshots, so memory depends on structural sharing. Budget: a 1,000-glyph project with 200 undo steps stays under 500 MB (§10.4).
- Reducers must stay pure. File access, network and OS services stay at the edges, behind ports (§2, principle 5).

## Alternatives considered

- **An inverse-operation log**, for example change objects that each carry a rollback change (Fontra's design, research §5). Rejected: snapshot history is correct by construction, and the same mechanism also serves sandboxes, jobs and autosave (§3.4).

## Validation

- **Tests** (§5.12): reducer unit tests; property tests for `undo ∘ redo = id`, "fork + discard leaves the base untouched" and "merge(all) equals applying the sandbox's commands to the base when nothing conflicts"; journal replay and concurrency tests.
- **M1 exit criteria** (§14): undo and sandbox property tests green, and coverage of at least 90%. `cargo xtask coverage` gates domain and application crates at 90% (Step 3.1).
- **Budget:** the §10.4 memory budget runs in CI as a benchmark.
- **Revisit** if the memory budget fails, or if the [ADR-0017](0017-persistent-collections.md) spike finds no collection that meets its thresholds.

## Amendment (M1 Step 8, 2026-10-21)

The actor and the journal exist in `tf-engine` (`engine.rs`, `journal.rs`), with the `JournalStore` port in `tf-ports` and the file store in `tf-io` (`journal.rs`).

- **A synchronous actor** (M1 deviation 1). §5.12 sketches an `async` `EngineApi` with tokio `broadcast` events. Instead, each open document runs on its own `std::thread`, fed by a `std::sync::mpsc` mailbox. A call sends a message and blocks until the actor replies, and subscribers get `std::sync::mpsc` receivers of `EngineEvent`s in revision order. The CLI needs no async runtime; the desktop shell (M4) calls the engine through `tokio::task::spawn_blocking`.
- **Read-copy-update as decided.** After each change the actor stores the new `Arc<DocState>` in an `ArcSwap`. `DocHandle::snapshot` is one `ArcSwap::load`: no lock and no message.
- **Time is an input.** The actor fills `ExecCtx.at_ms` from its clock (M1 deviation 2), and the journal records it, so coalescing replays the same.
- **The journal.** One JSON line per entry: a header (format, source path, revision at open), then one record per successful call (revision after it, time, and the call: a command with its origin, transaction, sandbox and base, or a transaction or sandbox call). The actor appends and syncs each record before it publishes the snapshot. Replay runs the records through the same function as the actor and checks each revision; a transaction left open at the end is rolled back. A failed append keeps the change, stops the journal and tells the subscribers.
- **Validation:** concurrent readers never see a revision go backwards and events arrive in revision order; a journal cut at any byte replays to its last complete record (property test); the file store survives a torn last line. Append + `sync_data` measured on the dev machine: p95 0.26 ms, under the 8 ms limit, so every record is synced.

## Amendment (2027-01-01): the journal goes on across saves

A save no longer clears the journal. Undo steps, transaction numbers, sandboxes and glyph IDs from before a save stay valid after it, so only a journal of the document's whole life can bring them back.

- **The base.** A save may replace the file the journal starts from. Before the first save of a document that was opened from a file, the actor saves the font as it was opened into a folder next to the journal (`JournalStore::new_base_folder`, `<journal>.base/`) and records it (`Op::Base`). A new document starts from its template and needs none.
- **The order of writes.** The base, its record, the file, and a record that names the file (`Op::Saved`). Each is on disk before the next one starts. After a crash between any two, `journal::initial` names a font the journal replays on.
- **A base that cannot be written never blocks a save.** The journal then ends with that save and the subscribers get `JournalFailed`. The same holds for a journal in memory, which has no folder for a base.
- **Format 2.** The header also records whether the document is read-only and a fingerprint of what each source, layer and glyph ID stands for. A replay on a font with another fingerprint is refused, because the edits could land on other glyphs. A journal in format 1 is refused.
- **Recovery opens the file again.** `Engine::recover` loads what the journal starts from, replays, and calls `FontRepository::resume` for the file of the last save, which takes over the document's IDs. `doc.save` then works as before the crash. If the file holds anything else than the document left there, `doc.save` fails with `E_EXTERNAL_CHANGE` until a `doc.saveAs`.
- **Numbers survive exactly.** `serde_json` reads with `float_roundtrip`, so every finite `f64` comes back bit for bit.
- **`doc.close` deletes the journal and the base.** Until then the journal grows; compaction comes with the recovery folder (M4).
- **Validation:** random sessions with saves, save-as, undo, transactions, sandboxes and crashes, recovered after every call on real files and compared in full; a power cut before each write of a save, for new documents, UFOs, designspaces and packages (`crates/tf-engine/src/recovery.rs`).
