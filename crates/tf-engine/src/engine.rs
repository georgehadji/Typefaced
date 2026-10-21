//! The document actor (ADR-0003; M1 deviation 1: synchronous, no async runtime).
//!
//! [`Engine::open`] moves a [`Document`] into a thread of its own, the only writer, fed by
//! a `std::sync::mpsc` mailbox. A [`DocHandle`] sends each call there and blocks until the
//! actor replies. For every successful call the actor:
//! 1. appends a [`Record`] to the journal and flushes it ([`crate::journal`]);
//! 2. if the document's state changed, publishes it through [`ArcSwap`] and sends an
//!    [`EngineEvent::Changed`] to every subscriber, in revision order.
//!
//! Readers call [`DocHandle::snapshot`]: one `ArcSwap::load`, no lock and no message.
//! The actor fills [`ExecCtx::at_ms`] from its clock, so coalescing and the journal see
//! the time the call ran. The thread ends when the last handle is dropped.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use arc_swap::ArcSwap;
use tf_commands::query::SandboxId;
use tf_commands::sandbox::{ChangeSelection, ChangeSet, MergeReport};
use tf_commands::{Command, CommandError, ErrorCode, Patch};
use tf_model::Font;
use tf_ports::JournalStore;

use crate::ctx::{ExecCtx, Revision, TxnId};
use crate::document::{DocState, Document, Outcome};
use crate::journal::{self, FORMAT, Header, JournalError, Op, Record, Reply};
use crate::patch;
use crate::reduce::Event;

/// Milliseconds for [`ExecCtx::at_ms`].
pub type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

/// What a subscriber receives.
#[derive(Clone, Debug, PartialEq)]
pub enum EngineEvent {
    /// The document changed: its new revision, the events of the call and the patch for
    /// the UI replica. Changes inside a sandbox are not document changes; a merge is.
    Changed {
        revision: Revision,
        events: Vec<Event>,
        patch: Patch,
    },
    /// Appending to the journal failed. The change stands and the document goes on, but
    /// without a journal: a later record would leave a gap that replay cannot cross.
    JournalFailed { message: String },
}

/// Opens documents, each on its own actor thread.
pub struct Engine {
    clock: Clock,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    /// An engine on the system clock (milliseconds since the Unix epoch).
    pub fn new() -> Self {
        Self::with_clock(system_ms)
    }

    /// An engine on `clock`, so tests control time.
    pub fn with_clock(clock: impl Fn() -> u64 + Send + Sync + 'static) -> Self {
        Self {
            clock: Arc::new(clock),
        }
    }

    /// Opens `font` at revision 0 and starts a journal in `store` whose header names
    /// `source` (`None` for a new document). The store must be empty
    /// ([`JournalError::NotEmpty`]): a second header would break replay.
    pub fn open(
        &self,
        font: Font,
        source: Option<String>,
        mut store: Box<dyn JournalStore>,
    ) -> Result<DocHandle, JournalError> {
        if !store.read_all()?.is_empty() {
            return Err(JournalError::NotEmpty);
        }
        let document = Document::new(font);
        let header = Header {
            format: FORMAT,
            source,
            revision: document.state().revision,
        };
        journal::write(store.as_mut(), &header)?;
        self.spawn(document, store)
    }

    /// Replays the journal in `store` on `initial` (the font as loaded from the header's
    /// source) and opens the result; new calls go on in the same journal. A transaction
    /// left open at the end is rolled back, and the rollback is recorded.
    pub fn recover(
        &self,
        initial: Font,
        mut store: Box<dyn JournalStore>,
    ) -> Result<DocHandle, JournalError> {
        let lines = store.read_all()?;
        let replayed = journal::replay(initial, &lines)?;
        if let Some((txn, _)) = replayed.rolled_back {
            let record = Record {
                revision: replayed.document.state().revision,
                at_ms: (self.clock)(),
                op: Op::Rollback { txn },
            };
            journal::write(store.as_mut(), &record)?;
        }
        self.spawn(replayed.document, store)
    }

    fn spawn(
        &self,
        document: Document,
        store: Box<dyn JournalStore>,
    ) -> Result<DocHandle, JournalError> {
        let current = Arc::new(ArcSwap::new(Arc::clone(document.state())));
        let journaled = Arc::new(AtomicBool::new(true));
        // Unbounded: callers block on their reply, so at most one call per caller waits.
        let (mailbox, inbox) = mpsc::channel();
        let actor = Actor {
            document,
            journal: Some(store),
            journaled: Arc::clone(&journaled),
            clock: Arc::clone(&self.clock),
            current: Arc::clone(&current),
            subscribers: Vec::new(),
        };
        thread::Builder::new()
            .name("tf-document".to_owned())
            .spawn(move || actor.run(inbox))?;
        Ok(DocHandle {
            mailbox,
            current,
            journaled,
        })
    }
}

fn system_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// One open document, as its clients see it. Clones talk to the same actor.
#[derive(Clone, Debug)]
pub struct DocHandle {
    mailbox: Sender<Message>,
    current: Arc<ArcSwap<DocState>>,
    journaled: Arc<AtomicBool>,
}

impl DocHandle {
    /// The latest published state: one `ArcSwap::load`, never a lock or a message.
    /// Queries other than `query.diff` read it ([`crate::query`]).
    pub fn snapshot(&self) -> Arc<DocState> {
        self.current.load_full()
    }

    /// Whether every successful call so far is in the journal. After a failed append it
    /// stays `false` ([`EngineEvent::JournalFailed`]): later calls still succeed, but a
    /// crash loses them.
    pub fn is_journaled(&self) -> bool {
        self.journaled.load(Ordering::Acquire)
    }

    /// A receiver of every [`EngineEvent`] after the current revision. The actor drops it
    /// once the receiver is gone.
    pub fn subscribe(&self) -> Result<Receiver<EngineEvent>, CommandError> {
        self.ask(|reply| Message::Subscribe { reply })
    }

    /// [`Document::execute`], `doc.undo` and `doc.redo` included. The actor replaces
    /// `ctx.at_ms` with its clock's time.
    pub fn execute(&self, ctx: &ExecCtx, command: &Command) -> Result<Outcome, CommandError> {
        let op = Op::Command {
            origin: ctx.origin.clone(),
            txn: ctx.txn,
            sandbox: ctx.sandbox,
            base: ctx.base,
            command: command.clone(),
        };
        match self.call(op)? {
            Reply::Outcome(outcome) => Ok(outcome),
            _ => Err(unexpected()),
        }
    }

    /// [`Document::begin`].
    pub fn begin(&self, label: &str) -> Result<TxnId, CommandError> {
        match self.call(Op::Begin {
            label: label.to_owned(),
        })? {
            Reply::Txn(txn) => Ok(txn),
            _ => Err(unexpected()),
        }
    }

    /// [`Document::commit`].
    pub fn commit(&self, txn: TxnId) -> Result<Outcome, CommandError> {
        match self.call(Op::Commit { txn })? {
            Reply::Outcome(outcome) => Ok(outcome),
            _ => Err(unexpected()),
        }
    }

    /// [`Document::rollback`].
    pub fn rollback(&self, txn: TxnId) -> Result<Outcome, CommandError> {
        match self.call(Op::Rollback { txn })? {
            Reply::Outcome(outcome) => Ok(outcome),
            _ => Err(unexpected()),
        }
    }

    /// [`Document::fork`].
    pub fn fork(&self, label: &str) -> Result<SandboxId, CommandError> {
        match self.call(Op::Fork {
            label: label.to_owned(),
        })? {
            Reply::Sandbox(sandbox) => Ok(sandbox),
            _ => Err(unexpected()),
        }
    }

    /// `query.diff` ([`Document::diff`]); not recorded, it changes nothing.
    pub fn diff(&self, sandbox: SandboxId) -> Result<ChangeSet, CommandError> {
        self.ask(|reply| Message::Diff { sandbox, reply })?
    }

    /// [`Document::merge`].
    pub fn merge(
        &self,
        sandbox: SandboxId,
        selection: &ChangeSelection,
    ) -> Result<(Outcome, MergeReport), CommandError> {
        match self.call(Op::Merge {
            sandbox,
            selection: selection.clone(),
        })? {
            Reply::Merged(outcome, report) => Ok((outcome, report)),
            _ => Err(unexpected()),
        }
    }

    /// [`Document::discard`].
    pub fn discard(&self, sandbox: SandboxId) -> Result<(), CommandError> {
        match self.call(Op::Discard { sandbox })? {
            Reply::Discarded => Ok(()),
            _ => Err(unexpected()),
        }
    }

    fn call(&self, op: Op) -> Result<Reply, CommandError> {
        self.ask(|reply| Message::Call { op, reply })?
    }

    fn ask<T>(&self, message: impl FnOnce(Sender<T>) -> Message) -> Result<T, CommandError> {
        let (reply, answer) = mpsc::channel();
        self.mailbox.send(message(reply)).map_err(|_| stopped())?;
        answer.recv().map_err(|_| stopped())
    }
}

/// The actor only stops when every handle is gone, or when it panics.
fn stopped() -> CommandError {
    CommandError::new(ErrorCode::Io, "the document's actor has stopped")
}

fn unexpected() -> CommandError {
    CommandError::new(
        ErrorCode::Io,
        "the document's actor sent an unexpected reply",
    )
}

enum Message {
    Call {
        op: Op,
        reply: Sender<Result<Reply, CommandError>>,
    },
    Diff {
        sandbox: SandboxId,
        reply: Sender<Result<ChangeSet, CommandError>>,
    },
    Subscribe {
        reply: Sender<Receiver<EngineEvent>>,
    },
}

struct Actor {
    document: Document,
    /// `None` after an append failed.
    journal: Option<Box<dyn JournalStore>>,
    /// Shared with the handles: `false` after an append failed.
    journaled: Arc<AtomicBool>,
    clock: Clock,
    current: Arc<ArcSwap<DocState>>,
    subscribers: Vec<Sender<EngineEvent>>,
}

impl Actor {
    fn run(mut self, inbox: Receiver<Message>) {
        // A send fails only when the caller stopped waiting; there is no one to tell.
        for message in inbox {
            match message {
                Message::Call { op, reply } => {
                    let _ = reply.send(self.call(op));
                }
                Message::Diff { sandbox, reply } => {
                    let _ = reply.send(self.document.diff(sandbox));
                }
                Message::Subscribe { reply } => {
                    // Unbounded: a subscriber that stops reading grows its queue, but the
                    // actor never blocks on it. The UI and the CLI drain theirs.
                    let (events, receiver) = mpsc::channel();
                    self.subscribers.push(events);
                    let _ = reply.send(receiver);
                }
            }
        }
    }

    fn call(&mut self, op: Op) -> Result<Reply, CommandError> {
        let at_ms = (self.clock)();
        let before = Arc::clone(self.document.state());
        let reply = journal::apply(&mut self.document, &op, at_ms)?;
        let state = Arc::clone(self.document.state());
        self.record(&Record {
            revision: state.revision,
            at_ms,
            op,
        });
        if before.revision != state.revision {
            self.current.store(Arc::clone(&state));
            if self.subscribers.is_empty() {
                return Ok(reply);
            }
            if let Reply::Outcome(outcome) | Reply::Merged(outcome, _) = &reply {
                self.broadcast(EngineEvent::Changed {
                    revision: state.revision,
                    events: outcome.events.clone(),
                    patch: patch::patch(&state, &outcome.touched),
                });
            }
        }
        Ok(reply)
    }

    fn record(&mut self, record: &Record) {
        let Some(store) = self.journal.as_mut() else {
            return;
        };
        if let Err(error) = journal::write(store.as_mut(), record) {
            self.journal = None;
            self.journaled.store(false, Ordering::Release);
            self.broadcast(EngineEvent::JournalFailed {
                message: error.to_string(),
            });
        }
    }

    fn broadcast(&mut self, event: EngineEvent) {
        self.subscribers
            .retain(|subscriber| subscriber.send(event.clone()).is_ok());
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::atomic::AtomicU64;

    use tf_commands::command::{DocUndo, GlyphId, GlyphSetWidth, LayerId};

    use super::*;
    use crate::MemoryJournal;
    use crate::ctx::Origin;
    use crate::journal::replay;
    use crate::reduce::fixture;

    fn width(glyph: u32, width: f64) -> Command {
        Command::GlyphSetWidth(GlyphSetWidth {
            id: GlyphId(glyph),
            layer: LayerId(0),
            width,
        })
    }

    fn cli() -> ExecCtx {
        ExecCtx::new(Origin::Cli, 0)
    }

    fn in_txn(txn: TxnId) -> ExecCtx {
        ExecCtx {
            txn: Some(txn),
            ..cli()
        }
    }

    /// An engine whose clock counts 10, 20, 30, …
    fn ticking() -> Engine {
        let now = AtomicU64::new(0);
        Engine::with_clock(move || now.fetch_add(10, Ordering::Relaxed) + 10)
    }

    fn open(engine: &Engine) -> (DocHandle, MemoryJournal) {
        let journal = MemoryJournal::new();
        let doc = engine
            .open(
                fixture::font(),
                Some("a.ufo".to_owned()),
                Box::new(journal.clone()),
            )
            .unwrap();
        (doc, journal)
    }

    fn records(journal: &MemoryJournal) -> Vec<Record> {
        let lines = journal.read_all().unwrap();
        lines[1..]
            .iter()
            .map(|line| serde_json::from_slice(line).unwrap())
            .collect()
    }

    #[test]
    fn calls_are_journaled_published_and_replay_to_the_same_state() {
        let engine = ticking();
        let (doc, journal) = open(&engine);
        let header: Header = serde_json::from_slice(&journal.read_all().unwrap()[0]).unwrap();
        assert_eq!(
            header,
            Header {
                format: FORMAT,
                source: Some("a.ufo".to_owned()),
                revision: Revision(0),
            }
        );

        let outcome = doc.execute(&cli(), &width(0, 700.0)).unwrap();
        assert_eq!(outcome.revision, Revision(1));
        assert_eq!(doc.snapshot().revision, Revision(1));
        let txn = doc.begin("Two").unwrap();
        doc.execute(&in_txn(txn), &width(1, 10.0)).unwrap();
        doc.commit(txn).unwrap();
        let txn = doc.begin("Dropped").unwrap();
        doc.execute(&in_txn(txn), &width(1, 11.0)).unwrap();
        doc.rollback(txn).unwrap();
        doc.execute(&cli(), &Command::DocUndo(DocUndo {})).unwrap();

        // Failed calls are not journaled.
        assert!(doc.commit(txn).is_err());
        assert!(doc.execute(&cli(), &width(99, 1.0)).is_err());

        let records = records(&journal);
        assert_eq!(records.len(), 8);
        // The actor's clock, not the caller's `at_ms`.
        assert_eq!(
            records.iter().map(|r| r.at_ms).collect::<Vec<_>>(),
            [10, 20, 30, 40, 50, 60, 70, 80]
        );
        assert_eq!(records[7].revision, doc.snapshot().revision);

        let replayed = replay(fixture::font(), &journal.read_all().unwrap()).unwrap();
        assert_eq!(replayed.header, header);
        assert_eq!(replayed.document.state().as_ref(), doc.snapshot().as_ref());
        assert!(replayed.rolled_back.is_none());
    }

    #[test]
    fn subscribers_get_document_changes_in_order_and_sandbox_work_stays_private() {
        let engine = ticking();
        let (doc, journal) = open(&engine);
        let events = doc.subscribe().unwrap();
        let dropped = doc.subscribe().unwrap();
        drop(dropped);

        doc.execute(&cli(), &width(0, 700.0)).unwrap();
        let sandbox = doc.fork("AI").unwrap();
        let in_sandbox = ExecCtx {
            sandbox: Some(sandbox),
            ..cli()
        };
        doc.execute(&in_sandbox, &width(1, 333.0)).unwrap();
        assert_eq!(doc.snapshot().revision, Revision(1));
        assert_eq!(doc.diff(sandbox).unwrap().changes.len(), 1);
        let (outcome, report) = doc.merge(sandbox, &ChangeSelection::default()).unwrap();
        assert!(report.conflicts.is_empty());
        assert_eq!(outcome.revision, Revision(2));
        let other = doc.fork("Other").unwrap();
        doc.discard(other).unwrap();
        assert!(doc.diff(other).is_err());
        drop(doc);

        let received: Vec<EngineEvent> = events.iter().collect();
        let revisions: Vec<Revision> = received
            .iter()
            .map(|event| match event {
                EngineEvent::Changed {
                    revision, patch, ..
                } => {
                    assert_eq!(patch.revision, revision.0);
                    *revision
                }
                EngineEvent::JournalFailed { .. } => panic!("the journal works"),
            })
            .collect();
        assert_eq!(revisions, [Revision(1), Revision(2)]);
        // The command, then fork, sandbox command, merge, fork and discard.
        assert_eq!(records(&journal).len(), 6);
    }

    #[test]
    fn readers_never_see_revisions_go_backwards() {
        let (doc, _journal) = open(&Engine::new());
        let events = doc.subscribe().unwrap();
        let done = Arc::new(AtomicBool::new(false));
        let readers: Vec<_> = (0..4)
            .map(|_| {
                let doc = doc.clone();
                let done = Arc::clone(&done);
                thread::spawn(move || {
                    let mut last = Revision(0);
                    let mut reads = 0u64;
                    // At least one read, even if the writer is done before this starts.
                    loop {
                        let seen = doc.snapshot().revision;
                        assert!(seen >= last, "{seen:?} after {last:?}");
                        last = seen;
                        reads += 1;
                        if done.load(Ordering::Acquire) {
                            break;
                        }
                    }
                    (last, reads)
                })
            })
            .collect();
        for step in 0..200u32 {
            doc.execute(&cli(), &width(step % 2, f64::from(step)))
                .unwrap();
        }
        done.store(true, Ordering::Release);
        for reader in readers {
            let (_, reads) = reader.join().unwrap();
            assert!(reads > 0);
        }
        assert_eq!(doc.snapshot().revision, Revision(200));
        drop(doc);
        let revisions: Vec<u32> = events
            .iter()
            .map(|event| match event {
                EngineEvent::Changed { revision, .. } => revision.0,
                EngineEvent::JournalFailed { .. } => 0,
            })
            .collect();
        assert_eq!(revisions, (1..=200).collect::<Vec<_>>());
    }

    /// A store whose appends fail after `ok` lines.
    struct Failing {
        ok: usize,
    }

    impl JournalStore for Failing {
        fn append(&mut self, _: &[u8]) -> io::Result<()> {
            match self.ok.checked_sub(1) {
                Some(left) => {
                    self.ok = left;
                    Ok(())
                }
                None => Err(io::Error::other("disk full")),
            }
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }

        fn read_all(&self) -> io::Result<Vec<Vec<u8>>> {
            Ok(Vec::new())
        }
    }

    /// A store whose second flush waits for `release`, after telling `entered`.
    struct Gated {
        flushes: usize,
        entered: Sender<()>,
        release: Receiver<()>,
    }

    impl JournalStore for Gated {
        fn append(&mut self, _: &[u8]) -> io::Result<()> {
            Ok(())
        }

        fn flush(&mut self) -> io::Result<()> {
            self.flushes += 1;
            if self.flushes == 2 {
                let _ = self.entered.send(());
                self.release.recv().map_err(io::Error::other)?;
            }
            Ok(())
        }

        fn read_all(&self) -> io::Result<Vec<Vec<u8>>> {
            Ok(Vec::new())
        }
    }

    #[test]
    fn snapshot_answers_while_the_actor_is_busy() {
        let (entered, inside) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let store = Gated {
            flushes: 0,
            entered,
            release: released,
        };
        let doc = Engine::default()
            .open(fixture::font(), None, Box::new(store))
            .unwrap();
        let writer = {
            let doc = doc.clone();
            thread::spawn(move || doc.execute(&cli(), &width(0, 700.0)))
        };
        inside.recv().unwrap();
        // The actor is stuck in the journal flush; the snapshot still answers, with the
        // revision before the call (it is published after the flush).
        assert_eq!(doc.snapshot().revision, Revision(0));
        release.send(()).unwrap();
        assert_eq!(writer.join().unwrap().unwrap().revision, Revision(1));
        assert_eq!(doc.snapshot().revision, Revision(1));
    }

    #[test]
    fn open_needs_an_empty_store() {
        let used = MemoryJournal::from_bytes(b"{}\n".to_vec());
        assert!(matches!(
            Engine::default().open(fixture::font(), None, Box::new(used)),
            Err(JournalError::NotEmpty)
        ));
    }

    #[test]
    fn a_failed_append_keeps_the_change_and_stops_the_journal() {
        let engine = Engine::default();
        assert!(matches!(
            engine.open(fixture::font(), None, Box::new(Failing { ok: 0 })),
            Err(JournalError::Io(_))
        ));
        assert!(matches!(
            engine.recover(fixture::font(), Box::new(Failing { ok: 0 })),
            Err(JournalError::NoHeader)
        ));

        let doc = engine
            .open(fixture::font(), None, Box::new(Failing { ok: 1 }))
            .unwrap();
        let events = doc.subscribe().unwrap();
        assert!(doc.is_journaled());
        doc.execute(&cli(), &width(0, 700.0)).unwrap();
        assert!(!doc.is_journaled());
        doc.execute(&cli(), &width(0, 710.0)).unwrap();
        drop(doc);
        let received: Vec<EngineEvent> = events.iter().collect();
        assert_eq!(received.len(), 3);
        assert!(matches!(
            &received[0],
            EngineEvent::JournalFailed { message } if message.contains("disk full")
        ));
        assert!(matches!(
            received[2],
            EngineEvent::Changed {
                revision: Revision(2),
                ..
            }
        ));
    }

    #[test]
    fn recover_rolls_back_an_open_transaction_and_goes_on_in_the_journal() {
        let engine = ticking();
        let (doc, journal) = open(&engine);
        doc.execute(&cli(), &width(0, 700.0)).unwrap();
        let committed = doc.snapshot();
        let txn = doc.begin("Crashed").unwrap();
        doc.execute(&in_txn(txn), &width(1, 5.0)).unwrap();
        let before_crash = doc.snapshot();
        drop(doc);

        let doc = engine
            .recover(fixture::font(), Box::new(journal.clone()))
            .unwrap();
        let state = doc.snapshot();
        assert_eq!(state.revision, before_crash.revision.next());
        assert_eq!(state.font, committed.font);
        assert!(matches!(
            records(&journal).last().unwrap().op,
            Op::Rollback { txn: t } if t == txn
        ));
        // The journal goes on: a second recovery replays the rollback and the new call.
        doc.execute(&cli(), &width(0, 720.0)).unwrap();
        let expected = doc.snapshot();
        drop(doc);
        let again = engine.recover(fixture::font(), Box::new(journal)).unwrap();
        assert_eq!(again.snapshot().as_ref(), expected.as_ref());
    }

    #[test]
    fn the_system_clock_is_after_2020() {
        assert!(system_ms() > 1_577_836_800_000);
    }
}
