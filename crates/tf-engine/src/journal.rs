//! The command journal of a document (ADR-0003, implementation plan §5.12): an append-only
//! log for crash recovery, one JSON line per entry, kept in a [`JournalStore`].
//!
//! - The first line is a [`Header`]: the format version, the source the document was
//!   opened from (`null` for a new document) and the revision at open.
//! - Every further line is a [`Record`] of one successful call: the revision after it, its
//!   time, and the [`Op`]: a command (`doc.undo` and `doc.redo` included) with its origin,
//!   transaction, sandbox and base, a transaction `begin`/`commit`/`rollback`, or a sandbox
//!   `fork`/`merge`/`discard`. Failed calls change nothing and are not recorded.
//!
//! [`replay`] applies the records in order through [`apply`], the same function the actor
//! uses, so a replay makes the same calls with the same times: the same states, history and
//! sandbox IDs. Each record's revision is checked. A transaction that is still open at the
//! end (its `commit` never reached the journal) is rolled back.

use std::io;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tf_commands::query::SandboxId;
use tf_commands::sandbox::{ChangeSelection, MergeReport};
use tf_commands::{Command, CommandError};
use tf_model::Font;
use tf_ports::JournalStore;

use crate::ctx::{ExecCtx, Origin, Revision, TxnId};
use crate::document::{Document, Outcome};

/// The journal format this engine writes and reads.
pub const FORMAT: u32 = 1;

/// The first line of a journal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Header {
    pub format: u32,
    /// The path the document was opened from; `None` for a new document.
    pub source: Option<String>,
    /// The revision of the document when the journal started.
    pub revision: Revision,
}

/// One successful call.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Record {
    /// The document's revision after the call.
    pub revision: Revision,
    /// The time the actor gave the call ([`ExecCtx::at_ms`]).
    pub at_ms: u64,
    pub op: Op,
}

/// The call of a [`Record`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Op {
    /// [`Document::execute`]; the context's time is the record's.
    Command {
        origin: Origin,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        txn: Option<TxnId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sandbox: Option<SandboxId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base: Option<Revision>,
        command: Command,
    },
    /// [`Document::begin`].
    Begin { label: String },
    /// [`Document::commit`].
    Commit { txn: TxnId },
    /// [`Document::rollback`].
    Rollback { txn: TxnId },
    /// [`Document::fork`].
    Fork { label: String },
    /// [`Document::merge`].
    Merge {
        sandbox: SandboxId,
        selection: ChangeSelection,
    },
    /// [`Document::discard`].
    Discard { sandbox: SandboxId },
}

/// What a call returned.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Reply {
    Outcome(Outcome),
    Txn(TxnId),
    Sandbox(SandboxId),
    Merged(Outcome, MergeReport),
    Discarded,
}

/// Runs `op` on `doc` at time `at_ms`: the one place both the actor and [`replay`] call.
pub(crate) fn apply(doc: &mut Document, op: &Op, at_ms: u64) -> Result<Reply, CommandError> {
    Ok(match op {
        Op::Command {
            origin,
            txn,
            sandbox,
            base,
            command,
        } => {
            let ctx = ExecCtx {
                origin: origin.clone(),
                txn: *txn,
                sandbox: *sandbox,
                base: *base,
                at_ms,
            };
            Reply::Outcome(doc.execute(&ctx, command)?)
        }
        Op::Begin { label } => Reply::Txn(doc.begin(label)?),
        Op::Commit { txn } => Reply::Outcome(doc.commit(*txn)?),
        Op::Rollback { txn } => Reply::Outcome(doc.rollback(*txn)?),
        Op::Fork { label } => Reply::Sandbox(doc.fork(label)?),
        Op::Merge { sandbox, selection } => {
            let (outcome, report) = doc.merge(*sandbox, selection)?;
            Reply::Merged(outcome, report)
        }
        Op::Discard { sandbox } => {
            doc.discard(*sandbox)?;
            Reply::Discarded
        }
    })
}

/// A journal that cannot be read or replayed.
#[derive(Debug, thiserror::Error)]
pub enum JournalError {
    /// The store failed, or the actor's thread did not start.
    #[error("input/output failed: {0}")]
    Io(#[from] io::Error),
    #[error("the journal has no header")]
    NoHeader,
    /// `Engine::open` starts a journal only in an empty store.
    #[error("the journal store is not empty")]
    NotEmpty,
    #[error("journal format {0} is not supported (this engine reads format {FORMAT})")]
    Format(u32),
    /// A line that is not an entry (line 0 is the header).
    #[error("journal line {line} is not an entry: {message}")]
    Corrupt { line: usize, message: String },
    /// A record that does not replay as it ran: the wrong initial font, or a bug.
    #[error("journal line {line} does not replay: {message}")]
    Diverged { line: usize, message: String },
}

/// A replayed journal.
#[derive(Debug)]
pub struct Replayed {
    pub header: Header,
    pub document: Document,
    /// The transaction that was open at the end and was rolled back, with the rollback's
    /// outcome: a writer that goes on with this journal records it.
    pub rolled_back: Option<(TxnId, Outcome)>,
}

/// Replays the journal `lines` on `initial` (the font as loaded from the header's source,
/// or the blank template).
pub fn replay(initial: Font, lines: &[Vec<u8>]) -> Result<Replayed, JournalError> {
    let (first, records) = lines.split_first().ok_or(JournalError::NoHeader)?;
    let header: Header = parse(0, first)?;
    if header.format != FORMAT {
        return Err(JournalError::Format(header.format));
    }
    let mut document = Document::starting_at(initial, header.revision);
    for (index, line) in records.iter().enumerate() {
        let line_no = index + 1;
        let record: Record = parse(line_no, line)?;
        let diverged = |message: String| JournalError::Diverged {
            line: line_no,
            message,
        };
        apply(&mut document, &record.op, record.at_ms).map_err(|e| diverged(e.to_string()))?;
        let revision = document.state().revision;
        if revision != record.revision {
            return Err(diverged(format!(
                "the journal says revision {}, the replay is at {}",
                record.revision.0, revision.0
            )));
        }
    }
    let rolled_back = match document.transaction() {
        Some(txn) => {
            let outcome = document.rollback(txn).map_err(|e| JournalError::Diverged {
                line: lines.len() - 1,
                message: e.to_string(),
            })?;
            Some((txn, outcome))
        }
        None => None,
    };
    Ok(Replayed {
        header,
        document,
        rolled_back,
    })
}

fn parse<T: serde::de::DeserializeOwned>(line: usize, bytes: &[u8]) -> Result<T, JournalError> {
    serde_json::from_slice(bytes).map_err(|e| JournalError::Corrupt {
        line,
        message: e.to_string(),
    })
}

/// Writes one entry as a line and makes it durable.
pub(crate) fn write(store: &mut dyn JournalStore, entry: &impl Serialize) -> io::Result<()> {
    let line = serde_json::to_vec(entry).map_err(io::Error::other)?;
    store.append(&line)?;
    store.flush()
}

/// A journal in memory, for tests and for clients that run without one (`tf-cli`). Clones
/// share the same lines, so a test can read what the actor wrote.
#[derive(Clone, Debug, Default)]
pub struct MemoryJournal {
    bytes: Arc<Mutex<Vec<u8>>>,
}

impl MemoryJournal {
    /// An empty journal.
    pub fn new() -> Self {
        Self::default()
    }

    /// A journal holding the complete `line\n` records of `bytes`. A torn tail is dropped,
    /// so the next append starts a line of its own.
    pub fn from_bytes(mut bytes: Vec<u8>) -> Self {
        bytes.truncate(bytes.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1));
        Self {
            bytes: Arc::new(Mutex::new(bytes)),
        }
    }

    /// Everything appended so far, as `line\n` records.
    pub fn bytes(&self) -> Vec<u8> {
        self.lock().map(|bytes| bytes.clone()).unwrap_or_default()
    }

    fn lock(&self) -> io::Result<std::sync::MutexGuard<'_, Vec<u8>>> {
        self.bytes
            .lock()
            .map_err(|_| io::Error::other("the memory journal is poisoned"))
    }
}

impl JournalStore for MemoryJournal {
    fn append(&mut self, line: &[u8]) -> io::Result<()> {
        let mut bytes = self.lock()?;
        bytes.extend_from_slice(line);
        bytes.push(b'\n');
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn read_all(&self) -> io::Result<Vec<Vec<u8>>> {
        let bytes = self.lock()?;
        Ok(tf_ports::complete_lines(&bytes)
            .into_iter()
            .map(<[u8]>::to_vec)
            .collect())
    }

    fn clear(&mut self) -> io::Result<()> {
        self.lock()?.clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use tf_commands::command::{GlyphId, GlyphSetWidth, LayerId};

    use super::*;
    use crate::reduce::fixture;

    fn header() -> Vec<u8> {
        serde_json::to_vec(&Header {
            format: FORMAT,
            source: None,
            revision: Revision(7),
        })
        .unwrap()
    }

    fn set_width(width: f64) -> Op {
        Op::Command {
            origin: Origin::User,
            txn: None,
            sandbox: None,
            base: None,
            command: Command::GlyphSetWidth(GlyphSetWidth {
                id: GlyphId(0),
                layer: LayerId(0),
                width,
            }),
        }
    }

    fn record(revision: u32, op: Op) -> Vec<u8> {
        serde_json::to_vec(&Record {
            revision: Revision(revision),
            at_ms: 0,
            op,
        })
        .unwrap()
    }

    fn error(lines: &[Vec<u8>]) -> JournalError {
        replay(fixture::font(), lines).unwrap_err()
    }

    #[test]
    fn replay_starts_at_the_header_revision() {
        let replayed = replay(fixture::font(), &[header(), record(8, set_width(700.0))]).unwrap();
        assert_eq!(replayed.document.state().revision, Revision(8));
        assert_eq!(replayed.header.revision, Revision(7));
    }

    #[test]
    fn replay_refuses_a_journal_it_cannot_trust() {
        assert!(matches!(error(&[]), JournalError::NoHeader));
        let future = br#"{"format":2,"source":"a.ufo","revision":0}"#.to_vec();
        assert!(matches!(error(&[future]), JournalError::Format(2)));
        assert!(matches!(
            error(&[b"{}".to_vec()]),
            JournalError::Corrupt { line: 0, .. }
        ));
        assert!(matches!(
            error(&[header(), b"not json".to_vec()]),
            JournalError::Corrupt { line: 1, .. }
        ));
        // A command that fails, and a revision that does not match.
        assert!(matches!(
            error(&[header(), record(8, Op::Commit { txn: TxnId(0) })]),
            JournalError::Diverged { line: 1, .. }
        ));
        let wrong = error(&[header(), record(9, set_width(700.0))]);
        assert!(matches!(wrong, JournalError::Diverged { line: 1, .. }));
        assert!(wrong.to_string().contains("revision 9"));
    }

    #[test]
    fn the_memory_journal_drops_a_torn_tail() {
        let mut journal = MemoryJournal::from_bytes(b"a\nto".to_vec());
        assert_eq!(journal.bytes(), b"a\n");
        journal.append(b"b").unwrap();
        journal.flush().unwrap();
        assert_eq!(journal.read_all().unwrap(), [b"a".to_vec(), b"b".to_vec()]);
    }
}

#[cfg(test)]
mod properties {
    use proptest::prelude::*;
    use tf_commands::command::{DocRedo, DocUndo};

    use super::*;
    use crate::reduce::fixture;
    use crate::reduce::testing::{CommandGen, command};

    /// One step of a generated session; `sandbox` runs it in the newest open sandbox.
    #[derive(Clone, Debug)]
    enum Step {
        Run {
            command: CommandGen,
            user: bool,
            sandbox: bool,
        },
        Undo {
            sandbox: bool,
        },
        Redo,
        Begin,
        Commit,
        Rollback,
        Fork,
        Merge,
        Discard,
    }

    fn step() -> impl Strategy<Value = (Step, u16)> {
        let step = prop_oneof![
            8 => (command(), any::<bool>(), any::<bool>())
                .prop_map(|(command, user, sandbox)| Step::Run { command, user, sandbox }),
            2 => any::<bool>().prop_map(|sandbox| Step::Undo { sandbox }),
            1 => Just(Step::Redo),
            1 => Just(Step::Begin),
            1 => Just(Step::Commit),
            1 => Just(Step::Rollback),
            1 => Just(Step::Fork),
            1 => Just(Step::Merge),
            1 => Just(Step::Discard),
        ];
        (step, 0u16..1000)
    }

    /// What a replay of the first `k` records must give: the font (an open transaction
    /// rolled back) and the history's lengths.
    #[derive(Debug, PartialEq)]
    struct Expected {
        font: Font,
        undo: usize,
        redo: usize,
    }

    struct Session {
        doc: Document,
        journal: MemoryJournal,
        at_ms: u64,
        sandboxes: Vec<SandboxId>,
        txn: Option<(TxnId, Font)>,
        /// `expected[k]`: after `k` records.
        expected: Vec<Expected>,
    }

    impl Session {
        fn new() -> Self {
            let mut journal = MemoryJournal::new();
            let doc = Document::new(fixture::font());
            write(
                &mut journal,
                &Header {
                    format: FORMAT,
                    source: None,
                    revision: doc.state().revision,
                },
            )
            .unwrap();
            let mut session = Self {
                doc,
                journal,
                at_ms: 0,
                sandboxes: Vec::new(),
                txn: None,
                expected: Vec::new(),
            };
            session.expect();
            session
        }

        fn expect(&mut self) {
            let font = match &self.txn {
                Some((_, before)) => before.clone(),
                None => self.doc.state().font.clone(),
            };
            let history = self.doc.history();
            self.expected.push(Expected {
                font,
                undo: history.undo_len(),
                redo: history.redo_len(),
            });
        }

        fn op(&self, step: &Step) -> Option<Op> {
            let sandbox = |wanted: bool| wanted.then(|| self.sandboxes.last().copied()).flatten();
            let txn = self.txn.as_ref().map(|(id, _)| *id);
            Some(match step {
                Step::Run {
                    command,
                    user,
                    sandbox: wanted,
                } => {
                    let sandbox = sandbox(*wanted);
                    let font = match sandbox {
                        Some(id) => &self.doc.sandbox_state(id).ok()?.font,
                        None => &self.doc.state().font,
                    };
                    Op::Command {
                        origin: if *user { Origin::User } else { Origin::Cli },
                        txn: if sandbox.is_some() { None } else { txn },
                        sandbox,
                        base: None,
                        command: command.build(font),
                    }
                }
                Step::Undo { sandbox: wanted } => Op::Command {
                    origin: Origin::User,
                    txn: None,
                    sandbox: sandbox(*wanted),
                    base: None,
                    command: Command::DocUndo(DocUndo {}),
                },
                Step::Redo => Op::Command {
                    origin: Origin::User,
                    txn: None,
                    sandbox: None,
                    base: None,
                    command: Command::DocRedo(DocRedo {}),
                },
                Step::Begin => Op::Begin {
                    label: "Txn".to_owned(),
                },
                Step::Commit => Op::Commit { txn: txn? },
                Step::Rollback => Op::Rollback { txn: txn? },
                Step::Fork => Op::Fork {
                    label: "Sandbox".to_owned(),
                },
                Step::Merge => Op::Merge {
                    sandbox: *self.sandboxes.last()?,
                    selection: ChangeSelection::default(),
                },
                Step::Discard => Op::Discard {
                    sandbox: *self.sandboxes.last()?,
                },
            })
        }

        /// Runs a step as the actor does: apply, then record only what succeeded.
        fn run(&mut self, step: &Step, dt: u16) {
            self.at_ms += u64::from(dt);
            let Some(op) = self.op(step) else { return };
            let before = self.doc.state().font.clone();
            let Ok(reply) = apply(&mut self.doc, &op, self.at_ms) else {
                return;
            };
            match (&op, &reply) {
                (Op::Begin { .. }, Reply::Txn(id)) => self.txn = Some((*id, before)),
                (Op::Commit { .. } | Op::Rollback { .. }, _) => self.txn = None,
                (_, Reply::Sandbox(id)) => self.sandboxes.push(*id),
                (Op::Merge { .. } | Op::Discard { .. }, _) => {
                    self.sandboxes.pop();
                }
                _ => {}
            }
            let record = Record {
                revision: self.doc.state().revision,
                at_ms: self.at_ms,
                op,
            };
            write(&mut self.journal, &record).unwrap();
            self.expect();
        }
    }

    /// The generated sessions exercise every kind of record. Seeded, so the counts are
    /// fixed; the thresholds sit well below them.
    #[test]
    fn sessions_record_every_kind_of_call() {
        use proptest::strategy::ValueTree;
        use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

        let mut runner = TestRunner::new_with_rng(
            Config::default(),
            TestRng::from_seed(RngAlgorithm::ChaCha, &[7; 32]),
        );
        let steps = prop::collection::vec(step(), 0..40);
        let mut counts = std::collections::BTreeMap::<&str, usize>::new();
        let mut open_at_end = 0;
        for _ in 0..300 {
            let mut session = Session::new();
            for (step, dt) in steps.new_tree(&mut runner).unwrap().current() {
                session.run(&step, dt);
            }
            open_at_end += usize::from(session.txn.is_some());
            for line in session.journal.read_all().unwrap().iter().skip(1) {
                let record: Record = serde_json::from_slice(line).unwrap();
                let kind = match record.op {
                    Op::Command {
                        sandbox: Some(_), ..
                    } => "sandbox command",
                    Op::Command { txn: Some(_), .. } => "transaction command",
                    Op::Command { .. } => "command",
                    Op::Begin { .. } => "begin",
                    Op::Commit { .. } => "commit",
                    Op::Rollback { .. } => "rollback",
                    Op::Fork { .. } => "fork",
                    Op::Merge { .. } => "merge",
                    Op::Discard { .. } => "discard",
                };
                *counts.entry(kind).or_default() += 1;
            }
        }
        println!("{counts:?}; sessions ending in a transaction: {open_at_end}");
        for (kind, min) in [
            ("command", 500),
            ("transaction command", 100),
            ("sandbox command", 100),
            ("begin", 100),
            ("commit", 30),
            ("rollback", 30),
            ("fork", 100),
            ("merge", 30),
            ("discard", 30),
        ] {
            let count = counts.get(kind).copied().unwrap_or(0);
            assert!(count >= min, "{kind}: {count} < {min}");
        }
        assert!(
            open_at_end >= 30,
            "{open_at_end} sessions end in a transaction"
        );
    }

    proptest! {
        /// Cut the journal at any byte: the replay gives the state at the last complete
        /// record, with an unfinished transaction rolled back. A cut inside the header
        /// leaves no journal.
        #[test]
        fn a_cut_journal_replays_to_its_last_complete_record(
            steps in prop::collection::vec(step(), 0..40),
            cut in any::<prop::sample::Index>(),
        ) {
            let mut session = Session::new();
            for (step, dt) in &steps {
                session.run(step, *dt);
            }
            let bytes = session.journal.bytes();
            let cut = cut.index(bytes.len() + 1);
            let lines: Vec<Vec<u8>> = tf_ports::complete_lines(&bytes[..cut])
                .into_iter()
                .map(<[u8]>::to_vec)
                .collect();
            if lines.is_empty() {
                prop_assert!(matches!(replay(fixture::font(), &lines), Err(JournalError::NoHeader)));
                return Ok(());
            }
            let replayed = match replay(fixture::font(), &lines) {
                Ok(replayed) => replayed,
                Err(error) => return Err(TestCaseError::fail(error.to_string())),
            };
            let doc = &replayed.document;
            prop_assert!(doc.transaction().is_none());
            let history = doc.history();
            let got = Expected {
                font: doc.state().font.clone(),
                undo: history.undo_len(),
                redo: history.redo_len(),
            };
            prop_assert_eq!(&got, &session.expected[lines.len() - 1]);
            // The whole journal replays to the session's own state.
            if cut == bytes.len() && session.txn.is_none() {
                prop_assert_eq!(doc.state(), session.doc.state());
            }
        }
    }
}
