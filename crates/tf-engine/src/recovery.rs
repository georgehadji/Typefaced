//! Tests of [`Engine::recover`] on real files: `tf-io`'s repository and journal under the
//! actor. A crash is a copy of the journal at that moment, or a [`Power`] cut before a given
//! write. The recovered document must equal the live one in everything that can be observed
//! or called: font, revision, undo steps, open sandboxes and the next IDs.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use proptest::prelude::*;
use tf_commands::command::{
    DocClose, DocFormat, DocNew, DocOpen, DocSave, DocSaveAs, DocTemplate, DocUndo, GlyphCreate,
    GlyphDelete, GlyphId, GlyphRename, GlyphSetWidth, LayerId,
};
use tf_commands::query::SandboxId;
use tf_commands::{Command, CommandError, ErrorCode};
use tf_io::{FileJournal, Repository};
use tf_model::Font;
use tf_ports::{FontRepository, Format, JournalStore, Loaded, PortError, Saved, SessionId};

use crate::journal::properties::{Step, op, step};
use crate::journal::{JournalError, Op, Reply};
use crate::reduce::fixture;
use crate::{Created, DocHandle, Engine, ExecCtx, Origin, TxnId};

/// What a document is opened from.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    New,
    Ufo,
    Designspace,
    Package,
}

impl Kind {
    const ALL: [Self; 4] = [Self::New, Self::Ufo, Self::Designspace, Self::Package];
}

fn open_command(source: Option<&str>) -> Command {
    source.map_or(
        Command::DocNew(DocNew {
            template: DocTemplate::Blank,
        }),
        |path| Command::DocOpen(DocOpen { path: path.into() }),
    )
}

/// A folder under the system temp dir, removed on drop, and an engine that works in it.
struct Desk {
    dir: PathBuf,
    repository: Arc<Repository>,
    clock: Arc<AtomicU64>,
}

const DESIGNSPACE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<designspace format="5.0">
  <axes>
    <axis tag="wght" name="Weight" minimum="100" maximum="900" default="400"/>
  </axes>
  <sources>
    <source filename="masters/Light.ufo" name="Light">
      <location><dimension name="Weight" xvalue="400"/></location>
    </source>
    <source filename="masters/Bold.ufo" name="Bold">
      <location><dimension name="Weight" xvalue="900"/></location>
    </source>
  </sources>
</designspace>
"#;

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

impl Desk {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("tf-recovery-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let locks = Some(dir.join("locks"));
        let repository = Arc::new(Repository::new(dir.join("work"), locks, "0.1.0"));
        Self {
            dir,
            repository,
            clock: Arc::default(),
        }
    }

    fn path(&self, name: &str) -> String {
        self.dir.join(name).to_str().unwrap().to_owned()
    }

    fn engine(&self) -> Engine {
        let clock = Arc::clone(&self.clock);
        Engine::with_clock(move || clock.load(Ordering::SeqCst))
            .with_repository(Arc::clone(&self.repository) as _)
    }

    /// Opens `source` (`None`: a new document) with a journal in the file `journal`.
    fn open(&self, source: Option<&str>) -> Created {
        let store = FileJournal::create(&self.dir.join("journal")).unwrap();
        self.engine()
            .create(&open_command(source), Box::new(store))
            .unwrap()
    }

    fn source(&self, kind: Kind) -> Option<String> {
        match kind {
            Kind::New => None,
            Kind::Ufo => Some(self.ufo("source.ufo")),
            Kind::Designspace => Some(self.designspace()),
            Kind::Package => Some(self.package()),
        }
    }

    /// Puts the fixture UFO at `name`.
    fn ufo(&self, name: &str) -> String {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/min.ufo");
        copy_dir(&fixture, &self.dir.join(name));
        self.path(name)
    }

    fn designspace(&self) -> String {
        self.ufo("masters/Light.ufo");
        self.ufo("masters/Bold.ufo");
        std::fs::write(self.dir.join("source.designspace"), DESIGNSPACE).unwrap();
        self.path("source.designspace")
    }

    /// The designspace as a package.
    fn package(&self) -> String {
        let loaded = self.repository.load(&self.designspace()).unwrap();
        let path = self.path("source.typefaced");
        let format = Format::Typefaced;
        let saved = self
            .repository
            .save_as(Some(loaded.session), &loaded.font, format, &path, false)
            .unwrap();
        self.repository.close(saved.session);
        self.repository.close(loaded.session);
        path
    }

    /// Recovers from a copy of the journal, so that the live document keeps its own.
    fn recover_copy(&self) -> Result<Created, JournalError> {
        // A new name each time: an earlier copy may still be open in its actor.
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let copy = self.dir.join(format!("copy-{n}"));
        std::fs::copy(self.dir.join("journal"), &copy).unwrap();
        self.engine()
            .recover(Box::new(FileJournal::open(&copy).unwrap()))
    }

    fn recover(&self) -> Created {
        let store = FileJournal::open(&self.dir.join("journal")).unwrap();
        self.engine().recover(Box::new(store)).unwrap()
    }

    /// Whether the file at `path` holds the font of `doc`, in every detail.
    fn holds(&self, path: &str, doc: &DocHandle) -> bool {
        let session = self.repository.resume(path, &doc.snapshot().font);
        session
            .map(|session| self.repository.close(session))
            .is_ok()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A document as text: its state, undo steps, transaction, sandboxes and next IDs.
fn text(doc: &DocHandle) -> String {
    doc.inspect(|document, _| format!("{document:?}"))
}

/// [`text`], and where the document was saved with which font.
fn all(doc: &DocHandle) -> String {
    let files =
        doc.inspect(|_, files| format!("{:?} {} {:?}", files.path, files.read_only, files.saved));
    text(doc) + &files
}

fn run(doc: &DocHandle, command: Command) -> Result<(), CommandError> {
    doc.execute(&ExecCtx::new(Origin::User, 0), &command)
        .map(|_| ())
}

fn save(doc: &DocHandle) -> Result<(), CommandError> {
    run(doc, Command::DocSave(DocSave {}))
}

fn save_as(path: &str, overwrite: bool) -> Command {
    let format = match Path::new(path).extension().unwrap().to_str().unwrap() {
        "ufo" => DocFormat::Ufo,
        "designspace" => DocFormat::Designspace,
        _ => DocFormat::Typefaced,
    };
    Command::DocSaveAs(DocSaveAs {
        format,
        path: path.to_owned(),
        overwrite,
    })
}

fn set_width(id: GlyphId, width: f64) -> Command {
    let layer = LayerId(0);
    Command::GlyphSetWidth(GlyphSetWidth { id, layer, width })
}

fn glyph(doc: &DocHandle, name: &str) -> GlyphId {
    GlyphId(doc.snapshot().font.glyphs().id_of(name).unwrap().0)
}

/// Calls around a save, such that the last one depends on something from before it.
type Edits = fn(&DocHandle, &dyn Fn());

#[test]
fn edits_after_a_save_come_back_whatever_they_depend_on() {
    let cases: [(&str, Edits); 6] = [
        ("an undo step", |doc, save| {
            run(doc, set_width(glyph(doc, "A"), 700.0)).unwrap();
            save();
            run(doc, Command::DocUndo(DocUndo {})).unwrap();
        }),
        ("the number of a transaction", |doc, save| {
            for width in [710.0, 720.0] {
                let txn = doc.begin("Edit").unwrap();
                let ctx = ExecCtx {
                    txn: Some(txn),
                    ..ExecCtx::new(Origin::User, 0)
                };
                let command = set_width(glyph(doc, "A"), width);
                doc.execute(&ctx, &command).unwrap();
                doc.commit(txn).unwrap();
                save();
            }
        }),
        ("an open sandbox", |doc, save| {
            let ctx = ExecCtx {
                sandbox: Some(doc.fork("AI").unwrap()),
                ..ExecCtx::new(Origin::User, 0)
            };
            save();
            let command = set_width(glyph(doc, "A"), 730.0);
            doc.execute(&ctx, &command).unwrap();
        }),
        ("the ID of a new glyph", |doc, save| {
            let create = GlyphCreate {
                name: "aaa".to_owned(),
                codepoints: Vec::new(),
                width: 500.0,
            };
            run(doc, Command::GlyphCreate(create)).unwrap();
            save();
            run(doc, set_width(glyph(doc, "aaa"), 740.0)).unwrap();
        }),
        ("the ID of a renamed glyph", |doc, save| {
            let id = glyph(doc, "A");
            let name = "zzz".to_owned();
            run(doc, Command::GlyphRename(GlyphRename { id, name })).unwrap();
            save();
            run(doc, set_width(id, 750.0)).unwrap();
        }),
        ("an ID after that of a deleted glyph", |doc, save| {
            let ids = vec![glyph(doc, "O")];
            run(doc, Command::GlyphDelete(GlyphDelete { ids })).unwrap();
            save();
            run(doc, set_width(glyph(doc, "space"), 760.0)).unwrap();
        }),
    ];
    for (case, edits) in cases {
        let desk = Desk::new();
        let source = desk.ufo("source.ufo");
        let doc = desk.open(Some(&source)).handle;
        edits(&doc, &|| save(&doc).unwrap());
        assert!(doc.is_journaled(), "{case}");
        let recovered = desk.recover_copy().unwrap().handle;
        assert!(recovered.snapshot() == doc.snapshot(), "{case}");
        assert!(all(&recovered) == all(&doc), "{case}");
        // The recovered document saves to its file again, as the live one would have.
        drop(doc);
        save(&recovered).unwrap_or_else(|e| panic!("{case}: {e}"));
        assert!(desk.holds(&source, &recovered), "{case}");
    }
}

#[test]
fn a_recovered_document_does_not_replace_a_file_another_program_changed() {
    let desk = Desk::new();
    let source = desk.ufo("source.ufo");
    let doc = desk.open(Some(&source)).handle;
    run(&doc, set_width(glyph(&doc, "A"), 700.0)).unwrap();
    save(&doc).unwrap();
    run(&doc, set_width(glyph(&doc, "A"), 710.0)).unwrap();
    let live = all(&doc);
    drop(doc);
    let glif = Path::new(&source).join("glyphs/O_.glif");
    let text = std::fs::read_to_string(&glif).unwrap();
    let changed = text.replacen("width=\"", "width=\"1", 1);
    assert_ne!(changed, text);
    std::fs::write(&glif, &changed).unwrap();

    let doc = desk.recover().handle;
    assert!(all(&doc) == live);
    assert_eq!(save(&doc).unwrap_err().code, ErrorCode::ExternalChange);
    assert_eq!(std::fs::read_to_string(&glif).unwrap(), changed);
    // The user decides: to replace it, or to save elsewhere. Then saves work again.
    run(&doc, save_as(&source, true)).unwrap();
    assert!(desk.holds(&source, &doc));
    run(&doc, set_width(glyph(&doc, "A"), 720.0)).unwrap();
    save(&doc).unwrap();
    assert!(desk.holds(&source, &doc));
}

#[test]
fn edits_are_not_replayed_on_other_glyphs() {
    let desk = Desk::new();
    let source = desk.ufo("source.ufo");
    let doc = desk.open(Some(&source)).handle;
    run(&doc, set_width(glyph(&doc, "A"), 700.0)).unwrap();
    drop(doc);
    // Never saved, so there is no base; another program renames a glyph.
    let other = desk.repository.load(&source).unwrap();
    let mut font = other.font;
    let id = font.glyphs().id_of("A").unwrap();
    let mut glyph = (**font.glyph(id).unwrap()).clone();
    glyph.name = fixture::name("zzz");
    font.replace_glyph(id, Arc::new(glyph)).unwrap();
    desk.repository.save(other.session, &font, false).unwrap();
    assert!(matches!(
        desk.recover_copy(),
        Err(JournalError::SourceChanged)
    ));
    std::fs::remove_dir_all(&source).unwrap();
    assert!(matches!(
        desk.recover_copy(),
        Err(JournalError::Load(error)) if error.code == "E_IO"
    ));
}

#[test]
fn closing_deletes_the_journal_and_its_base() {
    let desk = Desk::new();
    let source = desk.ufo("source.ufo");
    let doc = desk.open(Some(&source)).handle;
    assert!(!desk.dir.join("journal.base").exists());
    save(&doc).unwrap();
    assert!(desk.dir.join("journal.base/font.ufo").is_dir());
    run(&doc, Command::DocClose(DocClose { discard: false })).unwrap();
    assert!(!desk.dir.join("journal.base").exists());
    assert!(matches!(desk.recover_copy(), Err(JournalError::NoHeader)));
}

/// Cuts the power before a given write: the writes after it fail and change nothing.
#[derive(Clone)]
struct Power(Arc<AtomicUsize>);

impl Power {
    fn spend(&self) -> bool {
        self.0
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok()
    }

    fn is_on(&self) -> bool {
        self.0.load(Ordering::SeqCst) > 0
    }
}

struct PoweredStore(FileJournal, Power);

impl JournalStore for PoweredStore {
    fn append(&mut self, line: &[u8]) -> io::Result<()> {
        if !self.1.spend() {
            return Err(io::Error::other("no power"));
        }
        self.0.append(line)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }

    fn read_all(&self) -> io::Result<Vec<Vec<u8>>> {
        self.0.read_all()
    }

    fn new_base_folder(&mut self) -> io::Result<PathBuf> {
        if !self.1.is_on() {
            return Err(io::Error::other("no power"));
        }
        self.0.new_base_folder()
    }

    fn clear(&mut self) -> io::Result<()> {
        if !self.1.is_on() {
            return Err(io::Error::other("no power"));
        }
        self.0.clear()
    }
}

struct PoweredRepository(Arc<Repository>, Power);

impl FontRepository for PoweredRepository {
    fn load(&self, path: &str) -> Result<Loaded, PortError> {
        self.0.load(path)
    }

    fn fingerprint(&self, path: &str) -> Result<String, PortError> {
        self.0.fingerprint(path)
    }

    fn save(&self, session: SessionId, font: &Font, force: bool) -> Result<Vec<String>, PortError> {
        if !self.1.spend() {
            return Err(PortError::new("E_IO", "no power"));
        }
        self.0.save(session, font, force)
    }

    fn save_as(
        &self,
        session: Option<SessionId>,
        font: &Font,
        format: Format,
        path: &str,
        overwrite: bool,
    ) -> Result<Saved, PortError> {
        if !self.1.spend() {
            return Err(PortError::new("E_IO", "no power"));
        }
        self.0.save_as(session, font, format, path, overwrite)
    }

    fn resume(&self, path: &str, saved: &Font) -> Result<SessionId, PortError> {
        self.0.resume(path, saved)
    }

    fn close(&self, session: SessionId) {
        self.0.close(session);
    }
}

#[test]
fn a_crash_between_any_two_writes_of_a_save_loses_nothing() {
    for kind in Kind::ALL {
        for target in ["", "elsewhere"] {
            // The first save writes the base, its record, the file and the last record. A
            // new document has no base, and neither has the second save.
            for (second, writes) in [(false, if kind == Kind::New { 2 } else { 4 }), (true, 2)] {
                for cut in 0..=writes {
                    let case = format!("{kind:?}, to {target:?}, second {second}, cut {cut}");
                    crash(kind, target, second, cut, writes).unwrap_or_else(|e| {
                        panic!("{case}: {e}");
                    });
                }
            }
        }
    }
}

fn crash(
    kind: Kind,
    target: &str,
    second: bool,
    cut: usize,
    writes: usize,
) -> Result<(), CommandError> {
    let desk = Desk::new();
    let source = desk.source(kind);
    let extension = source.as_deref().map_or("ufo", |source| {
        Path::new(source).extension().unwrap().to_str().unwrap()
    });
    let elsewhere = desk.path(&format!("elsewhere.{extension}"));
    let power = Power(Arc::new(AtomicUsize::new(usize::MAX)));
    let repository = PoweredRepository(Arc::clone(&desk.repository), power.clone());
    let store = PoweredStore(
        FileJournal::create(&desk.dir.join("journal")).unwrap(),
        power.clone(),
    );
    let engine = Engine::with_clock(|| 7).with_repository(Arc::new(repository));
    let doc = engine
        .create(&open_command(source.as_deref()), Box::new(store))?
        .handle;
    let space = glyph(&doc, "space");
    let save_it = || match (target, source.is_none() && !second) {
        ("", false) => save(&doc),
        // A designspace's UFOs lie next to it, so another name overwrites the same ones.
        _ => run(&doc, save_as(&elsewhere, true)),
    };
    run(&doc, set_width(space, 300.0))?;
    if second {
        if source.is_none() {
            run(&doc, save_as(&elsewhere, true))?;
        } else {
            save(&doc)?;
        }
        run(&doc, set_width(space, 310.0))?;
    }
    power.0.store(cut, Ordering::SeqCst);
    let result = save_it();
    assert_eq!(result.is_ok(), cut >= writes - 1, "{result:?}");
    assert_eq!(
        power.0.load(Ordering::SeqCst),
        0,
        "more writes than expected"
    );
    let live = text(&doc);
    drop(doc);

    let doc = desk.recover().handle;
    assert!(text(&doc) == live);
    run(&doc, set_width(space, 320.0))?;
    let path = doc.inspect(|_, files| files.path.clone());
    match &path {
        Some(_) => save(&doc)?,
        None => run(&doc, save_as(&elsewhere, true))?,
    }
    assert!(desk.holds(path.as_deref().unwrap_or(&elsewhere), &doc));
    run(&doc, Command::DocUndo(DocUndo {}))?;
    let live = all(&doc);
    drop(doc);
    assert!(all(&desk.recover().handle) == live);
    Ok(())
}

/// One thing that happens to a document in a random session.
#[derive(Clone, Debug)]
enum Action {
    Call(Step, u16),
    Save,
    /// To its own path (0) or to one of three others.
    SaveAs(usize),
    /// The program dies, and the document is recovered.
    Crash,
}

fn action() -> impl Strategy<Value = Action> {
    prop_oneof![
        12 => step().prop_map(|(step, dt)| Action::Call(step, dt)),
        3 => Just(Action::Save),
        2 => (0usize..4).prop_map(Action::SaveAs),
        1 => Just(Action::Crash),
    ]
}

/// What a session did, to check that the sessions are not all trivial.
#[derive(Debug, Default)]
struct Seen {
    calls: usize,
    saves: usize,
    refused_saves: usize,
    crashes: usize,
}

/// Runs a session, and after every action recovers a copy of it and compares.
fn session(kind: Kind, actions: &[Action]) -> Seen {
    let mut seen = Seen::default();
    let desk = Desk::new();
    let source = desk.source(kind);
    std::fs::create_dir(desk.dir.join("other")).unwrap();
    let mut doc = desk.open(source.as_deref()).handle;
    let mut sandboxes: Vec<SandboxId> = Vec::new();
    let mut txn: Option<(TxnId, Font)> = None;
    for action in actions {
        match action {
            Action::Call(step, dt) => {
                desk.clock.fetch_add(u64::from(*dt), Ordering::SeqCst);
                let (step, open) = (step.clone(), sandboxes.clone());
                let id = txn.as_ref().map(|(id, _)| *id);
                let Some(op) = doc.inspect(move |doc, _| op(&step, doc, &open, id)) else {
                    continue;
                };
                let before = doc.snapshot();
                let Ok(reply) = doc.call(op.clone()) else {
                    continue;
                };
                seen.calls += 1;
                match (op, reply) {
                    (_, Reply::Txn(id)) => txn = Some((id, before.font.clone())),
                    (Op::Commit { .. } | Op::Rollback { .. }, _) => txn = None,
                    (_, Reply::Sandbox(id)) => sandboxes.push(id),
                    (Op::Merge { .. } | Op::Discard { .. }, _) => {
                        sandboxes.pop();
                    }
                    _ => {}
                }
            }
            Action::Save | Action::SaveAs(_) => {
                let own = doc.inspect(|_, files| files.path.clone());
                let others = ["other/a.ufo", "other/b.typefaced", "other/c.designspace"];
                let result = match action {
                    Action::SaveAs(n) => {
                        let path = match (n.checked_sub(1), own) {
                            (Some(n), _) => desk.path(others[n]),
                            (None, Some(own)) => own,
                            (None, None) => desk.path(others[0]),
                        };
                        run(&doc, save_as(&path, true))
                    }
                    _ => save(&doc),
                };
                match result {
                    Ok(()) => {
                        seen.saves += 1;
                        let path = doc.inspect(|_, files| files.path.clone()).unwrap();
                        assert!(desk.holds(&path, &doc));
                    }
                    Err(_) => seen.refused_saves += 1,
                }
            }
            Action::Crash => {
                seen.crashes += 1;
                drop(doc);
                doc = desk.recover().handle;
                txn = None;
            }
        }
        assert!(doc.is_journaled());
        let recovered = desk.recover_copy().unwrap().handle;
        assert!(recovered.inspect(|_, files| files.detached.is_none()));
        match &txn {
            // The recovery rolled it back.
            Some((_, before)) => assert!(recovered.snapshot().font == *before),
            None => {
                assert!(recovered.snapshot() == doc.snapshot());
                assert!(all(&recovered) == all(&doc));
            }
        }
    }
    seen
}

proptest! {
    // Each action loads and writes whole files; PROPTEST_CASES asks for more sessions.
    #![proptest_config(ProptestConfig::with_cases(
        std::env::var("PROPTEST_CASES")
            .ok()
            .and_then(|cases| cases.parse().ok())
            .unwrap_or(16)
    ))]

    #[test]
    fn a_session_with_saves_is_recovered_after_every_call(
        kind in prop::sample::select(Kind::ALL.to_vec()),
        actions in prop::collection::vec(action(), 1..30),
    ) {
        session(kind, &actions);
    }
}

/// The generated sessions save, are refused and crash often enough to mean something.
/// Seeded, so the counts are fixed.
#[test]
fn sessions_do_everything() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::{Config, RngAlgorithm, TestRng, TestRunner};

    let rng = TestRng::from_seed(RngAlgorithm::ChaCha, &[7; 32]);
    let mut runner = TestRunner::new_with_rng(Config::default(), rng);
    for kind in Kind::ALL {
        let actions = prop::collection::vec(action(), 60..61)
            .new_tree(&mut runner)
            .unwrap()
            .current();
        let seen = session(kind, &actions);
        println!("{kind:?}: {seen:?}");
        assert!(seen.calls >= 15, "{kind:?}: {seen:?}");
        assert!(seen.saves >= 3, "{kind:?}: {seen:?}");
        assert!(seen.crashes >= 1, "{kind:?}: {seen:?}");
    }
}
