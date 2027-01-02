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
//!
//! File commands (M1 Step 13): [`Engine::create`] runs `doc.new` and `doc.open`; the actor
//! runs `doc.save`, `doc.saveAs` and `doc.close` itself ([`crate::files`]), through the
//! engine's [`FontRepository`]. The journal goes on across saves ([`crate::journal`]), and
//! [`Engine::recover`] opens the document it describes.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use arc_swap::ArcSwap;
use tf_commands::build::Progress;
use tf_commands::command::{DocTemplate, ExportBuild};
use tf_commands::query::{QueryResponse, SandboxId};
use tf_commands::sandbox::{ChangeSelection, ChangeSet, MergeReport};
use tf_commands::{Command, CommandError, ErrorCode, Patch, Query};
use tf_model::Font;
use tf_ports::{FontRepository, JournalStore, PortError, SessionId};

use crate::agent::Agents;
use crate::build::{self, BuildJob, BuildService};
use crate::ctx::{ExecCtx, Origin, Revision, TxnId};
use crate::document::{DocState, Document, Outcome};
use crate::files::{self, Files};
use crate::journal::{self, Header, Initial, JournalError, Op, Record, Replayed, Reply};
use crate::patch;
use crate::query;
use crate::reduce::Event;
use crate::shape::{self, ShapeJob, ShapeService};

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
    /// Appending to the journal failed, or keeping a copy of the font before its first save.
    /// The change or the save stands and the document goes on, but without a journal: a later
    /// record would leave a gap that replay cannot cross.
    JournalFailed { message: String },
    /// An `export.build` is about to start a stage.
    BuildProgress(Progress),
}

/// Opens documents, each on its own actor thread.
pub struct Engine {
    clock: Clock,
    repository: Option<Arc<dyn FontRepository>>,
    builder: Option<Arc<dyn BuildService>>,
    shaper: Option<Arc<dyn ShapeService>>,
}

/// A document [`Engine::create`] or [`Engine::recover`] opened.
#[derive(Debug)]
pub struct Created {
    pub handle: DocHandle,
    /// What the load accepted but the user should know, one line each.
    pub warnings: Vec<String>,
    /// Opened from a newer format: `doc.save` refuses it.
    pub read_only: bool,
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
            repository: None,
            builder: None,
            shaper: None,
        }
    }

    /// This engine with `repository` for the file commands (`doc.open`, `doc.save`, …).
    #[must_use]
    pub fn with_repository(mut self, repository: Arc<dyn FontRepository>) -> Self {
        self.repository = Some(repository);
        self
    }

    /// This engine with `builder` for `export.build`.
    #[must_use]
    pub fn with_builder(mut self, builder: Arc<dyn BuildService>) -> Self {
        self.builder = Some(builder);
        self
    }

    /// This engine with `shaper` for `shape.test`.
    #[must_use]
    pub fn with_shaper(mut self, shaper: Arc<dyn ShapeService>) -> Self {
        self.shaper = Some(shaper);
        self
    }

    /// The repository, or the error of a command that needs one.
    pub(crate) fn repository(&self) -> Result<&dyn FontRepository, CommandError> {
        self.repository.as_deref().ok_or_else(files::no_repository)
    }

    /// Runs `doc.new` or `doc.open` and opens the document with a new journal in `store`
    /// (which must be empty). Any other command is refused (`E_INVALID_FIELD`): it needs a
    /// document, so it goes to [`DocHandle::execute`].
    pub fn create(
        &self,
        command: &Command,
        store: Box<dyn JournalStore>,
    ) -> Result<Created, CommandError> {
        let (font, source, warnings, read_only, session) = match command {
            Command::DocNew(p) => (files::template(p.template)?, None, Vec::new(), false, None),
            Command::DocOpen(p) => {
                let repository = self.repository.as_ref().ok_or_else(files::no_repository)?;
                let loaded = repository.load(&p.path).map_err(files::port_error)?;
                (
                    loaded.font,
                    Some(p.path.clone()),
                    loaded.warnings,
                    loaded.read_only,
                    Some(loaded.session),
                )
            }
            other => {
                return Err(CommandError::new(
                    ErrorCode::InvalidField,
                    format!(
                        "{} needs an open document; only doc.new and doc.open create one",
                        other.id().as_str()
                    ),
                ));
            }
        };
        let journal_error = |e: JournalError| CommandError::new(ErrorCode::Io, e.to_string());
        let opened = self.open_with(font, source, store, session, read_only);
        if opened.is_err()
            && let (Some(repository), Some(session)) = (&self.repository, session)
        {
            repository.close(session);
        }
        Ok(Created {
            handle: opened.map_err(journal_error)?,
            warnings,
            read_only,
        })
    }

    /// Opens `font` at revision 0 and starts a journal in `store` whose header names
    /// `source`, the file it came from (`None`: the template of a new document):
    /// [`recover`](Self::recover) loads it from there. The store must be empty
    /// ([`JournalError::NotEmpty`]): a second header would break replay.
    pub fn open(
        &self,
        font: Font,
        source: Option<String>,
        store: Box<dyn JournalStore>,
    ) -> Result<DocHandle, JournalError> {
        self.open_with(font, source, store, None, false)
    }

    fn open_with(
        &self,
        font: Font,
        source: Option<String>,
        mut store: Box<dyn JournalStore>,
        session: Option<SessionId>,
        read_only: bool,
    ) -> Result<DocHandle, JournalError> {
        if !store.read_all()?.is_empty() {
            return Err(JournalError::NotEmpty);
        }
        let document = Document::new(font);
        let state = document.state();
        let header = Header::new(&state.font, state.revision, source.clone(), read_only);
        journal::write(store.as_mut(), &header)?;
        let files = Files {
            repository: self.repository.clone(),
            builder: self.builder.clone(),
            shaper: self.shaper.clone(),
            session,
            detached: None,
            based: source.is_none(),
            path: source,
            read_only,
            saved: state.font.clone(),
            closed: false,
        };
        self.spawn(document, store, files)
    }

    /// Opens the document whose journal is in `store`, as it was after the last record: with
    /// its revision, undo steps, sandboxes and IDs. New calls go on in the same journal. A
    /// transaction left open at the end is rolled back, and the rollback is recorded. So are
    /// the discards of the agents' sandboxes: no session owns them any more.
    ///
    /// `doc.save` then writes to the file the document was last saved to or opened from. When
    /// that file no longer holds what the document left there, it is refused
    /// (`E_EXTERNAL_CHANGE`) until a `doc.saveAs`.
    pub fn recover(&self, store: Box<dyn JournalStore>) -> Result<Created, JournalError> {
        let lines = store.read_all()?;
        let refused =
            |e: CommandError| JournalError::Load(PortError::new(e.code.as_str(), e.message));
        let (font, session, warnings) = match journal::initial(&lines)? {
            Initial::Template => {
                let font = files::template(DocTemplate::Blank).map_err(refused)?;
                (font, None, Vec::new())
            }
            Initial::File(path) => {
                let repository = self
                    .repository
                    .as_ref()
                    .ok_or_else(|| refused(files::no_repository()))?;
                let loaded = repository.load(&path).map_err(JournalError::Load)?;
                (loaded.font, Some(loaded.session), loaded.warnings)
            }
        };
        let recovered = self.recover_on(font, session, &lines, store);
        if recovered.is_err()
            && let (Some(repository), Some(session)) = (&self.repository, session)
        {
            repository.close(session);
        }
        let (handle, read_only) = recovered?;
        Ok(Created {
            handle,
            warnings,
            read_only,
        })
    }

    /// Replays `lines`, the content of `store`, on `initial`, which `session` loaded. Also
    /// returns whether the document is read-only.
    fn recover_on(
        &self,
        initial: Font,
        session: Option<SessionId>,
        lines: &[Vec<u8>],
        mut store: Box<dyn JournalStore>,
    ) -> Result<(DocHandle, bool), JournalError> {
        let Replayed {
            header,
            document,
            saved,
            based,
            rolled_back,
            abandoned,
        } = journal::replay(initial.clone(), lines)?;
        let state = Arc::clone(document.state());
        let mut note = |op: Op| {
            let record = Record {
                revision: state.revision,
                at_ms: (self.clock)(),
                op,
            };
            journal::write(store.as_mut(), &record)
        };
        if let Some((txn, _)) = rolled_back {
            note(Op::Rollback { txn })?;
        }
        for sandbox in abandoned {
            note(Op::Discard { sandbox })?;
        }
        let mut files = Files {
            repository: self.repository.clone(),
            builder: self.builder.clone(),
            shaper: self.shaper.clone(),
            session,
            detached: None,
            // A save elsewhere ends it.
            read_only: header.read_only && saved.is_none(),
            based: based || header.source.is_none(),
            path: header.source,
            saved: initial,
            closed: false,
        };
        // Without a base or a save, `session` already is the one of `path`.
        let moved = based || saved.is_some();
        if let Some((path, font)) = saved {
            files.path = Some(path);
            files.saved = font;
        }
        if let (true, Some(repository), Some(path)) = (moved, &self.repository, files.path.clone())
        {
            let mut resumed = repository.resume(&path, &files.saved);
            if resumed.is_err()
                && state.font != files.saved
                && let Ok(session) = repository.resume(&path, &state.font)
            {
                // The crash came right after a save, before its record.
                if let Err(error) = note(Op::Saved { path }) {
                    repository.close(session);
                    return Err(error.into());
                }
                files.saved = state.font.clone();
                resumed = Ok(session);
            }
            match resumed {
                Ok(session) => {
                    if let Some(old) = files.session.replace(session) {
                        repository.close(old);
                    }
                }
                Err(error) => files.detached = Some(files::port_error(error)),
            }
        }
        let read_only = files.read_only;
        Ok((self.spawn(document, store, files)?, read_only))
    }

    fn spawn(
        &self,
        document: Document,
        store: Box<dyn JournalStore>,
        files: Files,
    ) -> Result<DocHandle, JournalError> {
        let current = Arc::new(ArcSwap::new(Arc::clone(document.state())));
        let journaled = Arc::new(AtomicBool::new(true));
        let cancel = Arc::new(AtomicBool::new(false));
        // Unbounded: callers block on their reply, so at most one call per caller waits.
        let (mailbox, inbox) = mpsc::channel();
        let actor = Actor {
            document,
            journal: store,
            journaled: Arc::clone(&journaled),
            clock: Arc::clone(&self.clock),
            current: Arc::clone(&current),
            subscribers: Vec::new(),
            cancel: Arc::clone(&cancel),
            files,
        };
        thread::Builder::new()
            .name("tf-document".to_owned())
            .spawn(move || actor.run(inbox))?;
        Ok(DocHandle {
            mailbox,
            current,
            journaled,
            cancel,
            agents: Agents::new(Arc::clone(&self.clock)),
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
    cancel: Arc<AtomicBool>,
    agents: Agents,
}

impl DocHandle {
    /// The latest published state: one `ArcSwap::load`, never a lock or a message.
    /// [`DocHandle::query`] reads it.
    pub fn snapshot(&self) -> Arc<DocState> {
        self.current.load_full()
    }

    /// Answers a query, on the caller's thread. Without a sandbox it reads the [`snapshot`]
    /// and sends no message. With one it asks the actor for the sandbox's state, so it sees
    /// what was changed there. `query.diff` names its own sandbox ([`DocHandle::diff`]), and
    /// `shape.test` always asks the actor, which knows where the document's file is.
    ///
    /// [`snapshot`]: DocHandle::snapshot
    pub fn query(
        &self,
        query: &Query,
        sandbox: Option<SandboxId>,
    ) -> Result<QueryResponse, CommandError> {
        if let Query::Diff(p) = query {
            return self.diff(p.sandbox).map(QueryResponse::Diff);
        }
        if let Query::ShapeTest(query) = query {
            let (state, source, service) =
                self.ask(|reply| Message::ShapeInput { sandbox, reply })??;
            let job = ShapeJob {
                state: &state,
                source: source.as_deref().map(Path::new),
                query,
            };
            return shape::run(service.as_deref(), job).map(QueryResponse::Shaped);
        }
        let state = match sandbox {
            None => self.snapshot(),
            Some(sandbox) => self.sandbox_state(sandbox)?,
        };
        query::run(&state, query)
    }

    /// Whether every successful call so far is in the journal. After a failed append, or a
    /// save without a base, it stays `false` ([`EngineEvent::JournalFailed`]): later calls
    /// still succeed, but a crash loses them.
    pub fn is_journaled(&self) -> bool {
        self.journaled.load(Ordering::Acquire)
    }

    /// A receiver of every [`EngineEvent`] after the current revision. The actor drops it
    /// once the receiver is gone.
    pub fn subscribe(&self) -> Result<Receiver<EngineEvent>, CommandError> {
        self.ask(|reply| Message::Subscribe { reply })
    }

    /// Stops the `export.build` that another thread is waiting for; it ends with
    /// `E_EXPORT_CANCELLED`, unless it already writes its files. Not a message: the mailbox is
    /// read only after the build.
    pub fn cancel_build(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// [`Document::execute`], `doc.undo` and `doc.redo` included. The actor replaces
    /// `ctx.at_ms` with its clock's time.
    pub fn execute(&self, ctx: &ExecCtx, command: &Command) -> Result<Outcome, CommandError> {
        if let Command::ExportBuild(_) = command {
            // Here and not when the build starts: a cancel may come while it waits its turn.
            self.cancel.store(false, Ordering::Relaxed);
        }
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
            origin: None,
        })? {
            Reply::Sandbox(sandbox) => Ok(sandbox),
            _ => Err(unexpected()),
        }
    }

    /// [`fork`](Self::fork) for an agent's session, and the state it starts from. The journal
    /// names the owner, so that a recovery can discard it.
    pub(crate) fn fork_agent(
        &self,
        label: &str,
        origin: Origin,
    ) -> Result<(SandboxId, Arc<DocState>), CommandError> {
        match self.call(Op::Fork {
            label: label.to_owned(),
            origin: Some(origin),
        })? {
            Reply::Sandbox(sandbox) => Ok((sandbox, self.sandbox_state(sandbox)?)),
            _ => Err(unexpected()),
        }
    }

    pub(crate) fn sandbox_state(&self, sandbox: SandboxId) -> Result<Arc<DocState>, CommandError> {
        self.ask(|reply| Message::SandboxState { sandbox, reply })?
    }

    pub(crate) fn agents(&self) -> &Agents {
        &self.agents
    }

    /// Hands `op` to the actor without waiting for its reply.
    pub(crate) fn send(&self, op: Op) {
        let (reply, _) = mpsc::channel();
        // A stopped actor has nothing left to change.
        let _ = self.mailbox.send(Message::Call { op, reply });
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
            Reply::Done => Ok(()),
            _ => Err(unexpected()),
        }
    }

    pub(crate) fn call(&self, op: Op) -> Result<Reply, CommandError> {
        self.ask(|reply| Message::Call { op, reply })?
    }

    /// What `read` finds in the actor: undo steps and sandboxes have no call of their own.
    #[cfg(test)]
    pub(crate) fn inspect<T: Send + 'static>(
        &self,
        read: impl FnOnce(&Document, &Files) -> T + Send + 'static,
    ) -> T {
        let (reply, answer) = mpsc::channel();
        let read = Box::new(move |document: &Document, files: &Files| {
            let _ = reply.send(read(document, files));
        });
        self.mailbox.send(Message::Inspect(read)).unwrap();
        answer.recv().unwrap()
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

/// The state to shape, the document's file and the service.
type ShapeInput = (Arc<DocState>, Option<String>, Option<Arc<dyn ShapeService>>);

enum Message {
    Call {
        op: Op,
        reply: Sender<Result<Reply, CommandError>>,
    },
    Diff {
        sandbox: SandboxId,
        reply: Sender<Result<ChangeSet, CommandError>>,
    },
    SandboxState {
        sandbox: SandboxId,
        reply: Sender<Result<Arc<DocState>, CommandError>>,
    },
    ShapeInput {
        sandbox: Option<SandboxId>,
        reply: Sender<Result<ShapeInput, CommandError>>,
    },
    Subscribe {
        reply: Sender<Receiver<EngineEvent>>,
    },
    #[cfg(test)]
    Inspect(Inspect),
}

#[cfg(test)]
type Inspect = Box<dyn FnOnce(&Document, &Files) + Send>;

struct Actor {
    document: Document,
    journal: Box<dyn JournalStore>,
    /// Shared with the handles. Once `false`, nothing more is appended.
    journaled: Arc<AtomicBool>,
    clock: Clock,
    current: Arc<ArcSwap<DocState>>,
    subscribers: Vec<Sender<EngineEvent>>,
    /// Shared with the handles: stops the running build.
    cancel: Arc<AtomicBool>,
    files: Files,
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
                    let diff = if self.files.closed {
                        Err(files::closed())
                    } else {
                        self.document.diff(sandbox)
                    };
                    let _ = reply.send(diff);
                }
                Message::SandboxState { sandbox, reply } => {
                    let _ = reply.send(self.state_of(Some(sandbox)));
                }
                Message::ShapeInput { sandbox, reply } => {
                    let input = self.state_of(sandbox).map(|state| {
                        let files = &self.files;
                        (state, files.path.clone(), files.shaper.clone())
                    });
                    let _ = reply.send(input);
                }
                Message::Subscribe { reply } => {
                    // Unbounded: a subscriber that stops reading grows its queue, but the
                    // actor never blocks on it. The UI and the CLI drain theirs.
                    let (events, receiver) = mpsc::channel();
                    self.subscribers.push(events);
                    let _ = reply.send(receiver);
                }
                #[cfg(test)]
                Message::Inspect(read) => read(&self.document, &self.files),
            }
        }
        // Every handle is gone without `doc.close`: free the session (a package's work
        // folder) all the same.
        if let (Some(repository), Some(session)) =
            (&self.files.repository, self.files.session.take())
        {
            repository.close(session);
        }
    }

    fn state_of(&self, sandbox: Option<SandboxId>) -> Result<Arc<DocState>, CommandError> {
        if self.files.closed {
            return Err(files::closed());
        }
        match sandbox {
            None => Ok(Arc::clone(self.document.state())),
            Some(sandbox) => self.document.sandbox_state(sandbox).cloned(),
        }
    }

    fn call(&mut self, op: Op) -> Result<Reply, CommandError> {
        if self.files.closed {
            return Err(files::closed());
        }
        if let Op::Command {
            txn,
            sandbox,
            command,
            ..
        } = &op
            && files::is_file_command(command)
        {
            if txn.is_some() || sandbox.is_some() || self.document.transaction().is_some() {
                return Err(CommandError::new(
                    ErrorCode::TransactionOpen,
                    "file commands run outside transactions and sandboxes",
                ));
            }
            return self.file_command(command).map(Reply::Outcome);
        }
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

    /// `doc.save`, `doc.saveAs` and `doc.close` ([`crate::files`]), and `export.build`. What the saved file does not
    /// hold comes back as [`Event::Warning`]s.
    fn file_command(&mut self, command: &Command) -> Result<Outcome, CommandError> {
        let state = Arc::clone(self.document.state());
        let repository = self
            .files
            .repository
            .clone()
            .ok_or_else(files::no_repository);
        let mut warnings = Vec::new();
        match command {
            Command::ExportBuild(p) => return self.export(&state, p),
            Command::DocSave(_) => {
                if self.files.read_only {
                    return Err(CommandError::new(
                        ErrorCode::ReadOnly,
                        "the document was opened from a newer format; use doc.saveAs",
                    ));
                }
                let session = self.files.session.ok_or_else(|| {
                    let message = if self.files.path.is_some() {
                        // Opened with `Engine::open`, from a font the caller loaded.
                        "the document's file is not open in the repository; use doc.saveAs"
                    } else {
                        "the document has no file yet; use doc.saveAs"
                    };
                    CommandError::new(ErrorCode::InvalidField, message)
                })?;
                if let Some(error) = &self.files.detached {
                    return Err(error.clone());
                }
                let repository = repository?;
                let base = self.keep_base(repository.as_ref());
                warnings = repository
                    .save(session, &state.font, false)
                    .map_err(files::port_error)?;
                self.saved(&state, base);
            }
            Command::DocSaveAs(p) => {
                // A newer format's file is never rewritten in this build's format.
                if self.files.read_only
                    && self
                        .files
                        .path
                        .as_deref()
                        .is_some_and(|path| files::same_path(path, &p.path))
                {
                    return Err(CommandError::new(
                        ErrorCode::ReadOnly,
                        "the document was opened from a newer format; save it elsewhere",
                    ));
                }
                let repository = repository?;
                let base = self.keep_base(repository.as_ref());
                let saved = repository
                    .save_as(
                        self.files.session,
                        &state.font,
                        files::format(p.format),
                        &p.path,
                        p.overwrite,
                    )
                    .map_err(files::port_error)?;
                if let Some(old) = self.files.session.replace(saved.session)
                    && old != saved.session
                {
                    repository.close(old);
                }
                warnings = saved.warnings;
                self.files.path = Some(p.path.clone());
                self.files.read_only = false;
                self.files.detached = None;
                self.saved(&state, base);
            }
            Command::DocClose(p) => {
                if !p.discard && state.font != self.files.saved {
                    return Err(CommandError::new(
                        ErrorCode::UnsavedChanges,
                        "the document has unsaved changes; save it or close with discard",
                    ));
                }
                if let (Ok(repository), Some(session)) = (repository, self.files.session.take()) {
                    repository.close(session);
                }
                // Nothing in the journal is worth recovering any more: the document is
                // saved, or its changes were discarded.
                let _ = self.journal.clear();
                self.files.closed = true;
            }
            other => {
                return Err(CommandError::new(
                    ErrorCode::InvalidField,
                    format!(
                        "{} creates a document; call Engine::create",
                        other.id().as_str()
                    ),
                ));
            }
        }
        Ok(Outcome {
            revision: state.revision,
            events: warnings
                .into_iter()
                .map(|message| Event::Warning { message })
                .collect(),
            touched: BTreeSet::new(),
        })
    }

    /// `export.build` ([`crate::build`]).
    fn export(&mut self, state: &DocState, command: &ExportBuild) -> Result<Outcome, CommandError> {
        let (builder, cancel) = (self.files.builder.clone(), Arc::clone(&self.cancel));
        let source = self.files.path.clone();
        let job = BuildJob {
            font: &state.font,
            revision: state.revision,
            source: source.as_deref().map(Path::new),
            command,
        };
        let mut progress = |progress| self.broadcast(EngineEvent::BuildProgress(progress));
        let report = build::run(builder.as_deref(), job, &cancel, &mut progress)?;
        Ok(Outcome {
            revision: state.revision,
            events: vec![Event::Exported {
                report: Box::new(report),
            }],
            touched: BTreeSet::new(),
        })
    }

    /// Before the first save, which may replace the file the journal starts from: puts a copy
    /// of the font as it was opened next to the journal and records it. An error says why the
    /// journal cannot be replayed once the save is done; the save goes on all the same.
    fn keep_base(&mut self, repository: &dyn FontRepository) -> Result<(), String> {
        if self.files.based {
            return Ok(());
        }
        if !self.journaled.load(Ordering::Acquire) {
            return Err("the journal has stopped".to_owned());
        }
        let source = self.files.path.as_deref().unwrap_or_default();
        let format = files::format_of(source).ok_or("the source has no known format")?;
        let mut path = self.journal.new_base_folder().map_err(|e| e.to_string())?;
        path.push("font");
        path.set_extension(files::extension(format));
        let path = path
            .to_str()
            .ok_or("the path of the journal is not Unicode")?
            .to_owned();
        // Its warnings are not the user's: they are about the copy.
        let copy = repository
            .save_as(self.files.session, &self.files.saved, format, &path, false)
            .map_err(|e| e.to_string())?;
        repository.close(copy.session);
        self.note(Op::Base { path });
        self.files.based = true;
        Ok(())
    }

    /// After a successful save of `state`. `base` is what [`keep_base`] returned before it.
    ///
    /// [`keep_base`]: Self::keep_base
    fn saved(&mut self, state: &Arc<DocState>, base: Result<(), String>) {
        self.files.saved = state.font.clone();
        if let Err(message) = base {
            self.stop_journal(message);
        }
        if self.journaled.load(Ordering::Acquire) {
            let path = self.files.path.clone().unwrap_or_default();
            self.note(Op::Saved { path });
        } else {
            // The file now holds every edit. The journal has a gap, or starts from a file
            // that already holds its edits: a replay would be older, or make them twice.
            let _ = self.journal.clear();
        }
    }

    /// Records something about the document's files, at the current revision.
    fn note(&mut self, op: Op) {
        self.record(&Record {
            revision: self.document.state().revision,
            at_ms: (self.clock)(),
            op,
        });
    }

    fn record(&mut self, record: &Record) {
        if !self.journaled.load(Ordering::Acquire) {
            return;
        }
        if let Err(error) = journal::write(self.journal.as_mut(), record) {
            self.stop_journal(error.to_string());
        }
    }

    /// Stops the journal and tells the subscribers, once.
    fn stop_journal(&mut self, message: String) {
        if self.journaled.swap(false, Ordering::AcqRel) {
            self.broadcast(EngineEvent::JournalFailed { message });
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
    use std::path::PathBuf;
    use std::sync::atomic::AtomicU64;

    use tf_commands::command::{DocUndo, GlyphId, GlyphSetWidth, LayerId};
    use tf_commands::query::{QueryDiff, QueryFontSummary, QueryGetGlyph};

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
        let source = Some("a.ufo".to_owned());
        assert_eq!(
            header,
            Header::new(&fixture::font(), Revision(0), source, false)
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
    fn a_query_sees_the_sandbox_it_names_and_else_the_document() {
        let (doc, journal) = open(&ticking());
        let sandbox = doc.fork("AI").unwrap();
        let in_sandbox = ExecCtx {
            sandbox: Some(sandbox),
            ..cli()
        };
        doc.execute(&in_sandbox, &width(1, 333.0)).unwrap();
        let before = records(&journal).len();
        let glyph = Query::GetGlyph(QueryGetGlyph {
            id: GlyphId(1),
            fields: None,
        });
        let width_of = |sandbox| match doc.query(&glyph, sandbox).unwrap() {
            QueryResponse::Glyph(glyph) => glyph.layers[0].width,
            other => panic!("{other:?}"),
        };

        assert_eq!(width_of(Some(sandbox)), 333.0);
        assert_ne!(width_of(None), 333.0);
        let diff = doc.query(&Query::Diff(QueryDiff { sandbox }), None);
        assert_eq!(
            diff.unwrap(),
            QueryResponse::Diff(doc.diff(sandbox).unwrap())
        );
        assert_eq!(records(&journal).len(), before);

        doc.discard(sandbox).unwrap();
        let gone = doc.query(&glyph, Some(sandbox)).unwrap_err();
        assert_eq!(gone.code, ErrorCode::SandboxNotFound);
    }

    #[test]
    fn a_query_of_the_document_sends_no_message() {
        let (doc, _) = open(&ticking());
        // Nobody reads this mailbox.
        let (mailbox, _) = mpsc::channel();
        let deaf = DocHandle { mailbox, ..doc };
        let summary = Query::FontSummary(QueryFontSummary {});

        assert!(deaf.query(&summary, None).is_ok());
        assert!(deaf.query(&summary, Some(SandboxId(0))).is_err());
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
                EngineEvent::JournalFailed { .. } | EngineEvent::BuildProgress(_) => {
                    panic!("the journal works and nothing is built")
                }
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
                EngineEvent::JournalFailed { .. } | EngineEvent::BuildProgress(_) => 0,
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

        fn new_base_folder(&mut self) -> io::Result<PathBuf> {
            Err(io::ErrorKind::Unsupported.into())
        }

        fn clear(&mut self) -> io::Result<()> {
            Ok(())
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

        fn new_base_folder(&mut self) -> io::Result<PathBuf> {
            Err(io::ErrorKind::Unsupported.into())
        }

        fn clear(&mut self) -> io::Result<()> {
            Ok(())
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
            engine.recover(Box::new(Failing { ok: 0 })),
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

        // The fixture is not a file, so the font is given instead of loaded.
        let recover = |journal: &MemoryJournal| {
            let lines = journal.read_all().unwrap();
            engine
                .recover_on(fixture::font(), None, &lines, Box::new(journal.clone()))
                .unwrap()
                .0
        };
        let doc = recover(&journal);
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
        let again = recover(&journal);
        assert_eq!(again.snapshot().as_ref(), expected.as_ref());
    }

    #[test]
    fn the_system_clock_is_after_2020() {
        assert!(system_ms() > 1_577_836_800_000);
    }
}
