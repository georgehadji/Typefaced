//! The document commands that reach files (M1 Step 13, Appendix A kind E/D): `doc.new` and
//! `doc.open` create a document ([`crate::Engine::create`]); `doc.save`, `doc.saveAs` and
//! `doc.close` run on its actor, and so does `export.build` ([`crate::build`]). All of them go through the injected
//! [`FontRepository`]. None is a reducer or is replayed: the journal only notes where the
//! document was saved ([`crate::journal`]).

use std::sync::Arc;

use tf_commands::command::{DocFormat, DocTemplate};
use tf_commands::{Command, CommandError, ErrorCode};
use tf_model::{
    Font, Glyph, GlyphLayer, LayerId, LibValue, Name, Source, SourceId, SourceLayer, keys,
};
use tf_ports::{FontRepository, Format, PortError, SessionId};

use crate::build::BuildService;
use crate::map::model_error;
use crate::shape::ShapeService;

/// What the actor knows about the document's files.
pub(crate) struct Files {
    pub repository: Option<Arc<dyn FontRepository>>,
    /// Runs `export.build`.
    pub builder: Option<Arc<dyn BuildService>>,
    /// Runs `shape.test`.
    pub shaper: Option<Arc<dyn ShapeService>>,
    /// The repository's session for the document's file; `None` for a new document. While
    /// `detached` is set it is the session of the file the journal started from: it still
    /// gives `doc.saveAs` the file names and the files the model does not know.
    pub session: Option<SessionId>,
    /// Why `doc.save` cannot write to `path` after a recovery, until the next `doc.saveAs`.
    pub detached: Option<CommandError>,
    /// Where the document was opened from or last saved to.
    pub path: Option<String>,
    /// Opened from a newer format: `doc.save` refuses (`E_READ_ONLY`).
    pub read_only: bool,
    /// The font as last opened or saved; `doc.close` compares the document with it.
    pub saved: Font,
    /// The journal no longer needs the file at `path`: it starts from a template or has a
    /// base.
    pub based: bool,
    /// After `doc.close` every call fails.
    pub closed: bool,
}

/// Whether `command` is one of the file commands the actor runs itself.
pub(crate) fn is_file_command(command: &Command) -> bool {
    matches!(
        command,
        Command::DocNew(_)
            | Command::DocOpen(_)
            | Command::DocSave(_)
            | Command::DocSaveAs(_)
            | Command::DocClose(_)
            | Command::ExportBuild(_)
    )
}

/// The font of `doc.new(template)`.
pub(crate) fn template(template: DocTemplate) -> Result<Font, CommandError> {
    match template {
        DocTemplate::Blank => blank(),
    }
}

/// One source, 1000 units per em, glyphs `.notdef` (500 wide) and `space` (250, U+0020).
fn blank() -> Result<Font, CommandError> {
    let layer = LayerId(0);
    let mut source = Source::new(SourceLayer::new(
        layer,
        Name::new("public.default").map_err(model_error)?,
    ));
    let mut info = (*source.font_info).clone();
    info.fields
        .insert(keys::UNITS_PER_EM.into(), LibValue::Integer(1000));
    source.font_info = Arc::new(info);
    let mut font = Font::new(SourceId(0), source).map_err(model_error)?;
    for (name, width, codepoint) in [(".notdef", 500.0, None), ("space", 250.0, Some(' '))] {
        let mut glyph = Glyph::new(Name::new(name).map_err(model_error)?);
        let mut data = GlyphLayer {
            width,
            ..GlyphLayer::default()
        };
        data.codepoints.extend(codepoint);
        glyph.layers.insert(layer, Arc::new(data));
        font.insert_glyph(Arc::new(glyph)).map_err(model_error)?;
    }
    Ok(font)
}

pub(crate) fn format(format: DocFormat) -> Format {
    match format {
        DocFormat::Ufo => Format::Ufo,
        DocFormat::Designspace => Format::Designspace,
        DocFormat::Typefaced => Format::Typefaced,
    }
}

/// The extension of files in `format`.
pub(crate) fn extension(format: Format) -> &'static str {
    match format {
        Format::Ufo => "ufo",
        Format::Designspace => "designspace",
        Format::Typefaced => "typefaced",
    }
}

/// The format of the file at `path`, by its extension.
pub(crate) fn format_of(path: &str) -> Option<Format> {
    let found = std::path::Path::new(path).extension()?.to_str()?;
    [Format::Ufo, Format::Designspace, Format::Typefaced]
        .into_iter()
        .find(|format| found.eq_ignore_ascii_case(extension(*format)))
}

/// A repository error as a command error with the same stable code (`E_IO` for a code the
/// catalog does not know).
pub(crate) fn port_error(error: PortError) -> CommandError {
    CommandError::from_wire(error.code, error.message)
}

/// Whether two paths name the same file (resolved when both exist).
pub(crate) fn same_path(a: &str, b: &str) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

pub(crate) fn no_repository() -> CommandError {
    CommandError::new(
        ErrorCode::NotImplemented,
        "this engine has no font repository, so it cannot open or save files",
    )
}

pub(crate) fn closed() -> CommandError {
    CommandError::new(ErrorCode::Io, "the document is closed")
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Mutex;

    use tf_commands::command::{
        DocClose, DocNew, DocOpen, DocSave, DocSaveAs, GlyphId, GlyphSetWidth,
    };
    use tf_ports::{JournalStore, Loaded, Saved};

    use super::*;
    use crate::journal::{Op, Record};
    use crate::{Engine, EngineEvent, Event, ExecCtx, MemoryJournal, Origin};

    /// A repository in memory: path → font.
    #[derive(Default)]
    struct Fake {
        files: Mutex<BTreeMap<String, Font>>,
        sessions: Mutex<BTreeMap<SessionId, String>>,
        read_only: BTreeSet<String>,
        closed: Mutex<Vec<SessionId>>,
    }

    impl Fake {
        fn session(&self, path: &str) -> SessionId {
            let mut sessions = self.sessions.lock().unwrap();
            let id = SessionId(u32::try_from(sessions.len()).unwrap() + 1);
            sessions.insert(id, path.to_owned());
            id
        }

        fn font(&self, path: &str) -> Option<Font> {
            self.files.lock().unwrap().get(path).cloned()
        }
    }

    impl FontRepository for Fake {
        fn load(&self, path: &str) -> Result<Loaded, PortError> {
            let font = self
                .font(path)
                .ok_or_else(|| PortError::new("E_IO", format!("{path}: not found")))?;
            Ok(Loaded {
                font,
                warnings: vec![format!("{path}: a warning")],
                read_only: self.read_only.contains(path),
                session: self.session(path),
            })
        }

        fn fingerprint(&self, path: &str) -> Result<String, PortError> {
            Ok(path.to_owned())
        }

        fn save(
            &self,
            session: SessionId,
            font: &Font,
            _force: bool,
        ) -> Result<Vec<String>, PortError> {
            let path = self.sessions.lock().unwrap()[&session].clone();
            let warnings = vec![format!("{path}: saved with a loss")];
            self.files.lock().unwrap().insert(path, font.clone());
            Ok(warnings)
        }

        fn save_as(
            &self,
            _session: Option<SessionId>,
            font: &Font,
            _format: Format,
            path: &str,
            overwrite: bool,
        ) -> Result<Saved, PortError> {
            if self.font(path).is_some() && !overwrite {
                return Err(PortError::new("E_TARGET_EXISTS", format!("{path} exists")));
            }
            self.files
                .lock()
                .unwrap()
                .insert(path.to_owned(), font.clone());
            Ok(Saved {
                session: self.session(path),
                warnings: vec![format!("{path}: saved as with a loss")],
            })
        }

        fn resume(&self, path: &str, saved: &Font) -> Result<SessionId, PortError> {
            if self.font(path).as_ref() != Some(saved) {
                return Err(PortError::new("E_EXTERNAL_CHANGE", path));
            }
            Ok(self.session(path))
        }

        fn close(&self, session: SessionId) {
            self.closed.lock().unwrap().push(session);
        }
    }

    fn cli() -> ExecCtx {
        ExecCtx::new(Origin::Cli, 0)
    }

    fn widen(handle: &crate::DocHandle) {
        let command = Command::GlyphSetWidth(GlyphSetWidth {
            id: GlyphId(1),
            layer: tf_commands::command::LayerId(0),
            width: 300.0,
        });
        handle.execute(&cli(), &command).unwrap();
    }

    fn save_as(path: &str, overwrite: bool) -> Command {
        Command::DocSaveAs(DocSaveAs {
            format: DocFormat::Typefaced,
            path: path.to_owned(),
            overwrite,
        })
    }

    fn engine(fake: &Arc<Fake>) -> Engine {
        Engine::with_clock(|| 7).with_repository(Arc::clone(fake) as Arc<dyn FontRepository>)
    }

    fn code<T: std::fmt::Debug>(result: Result<T, CommandError>) -> ErrorCode {
        result.unwrap_err().code
    }

    #[test]
    fn a_new_document_is_saved_as_and_then_saved() {
        let fake = Arc::new(Fake::default());
        let journal = MemoryJournal::new();
        let new = Command::DocNew(DocNew {
            template: DocTemplate::Blank,
        });
        let created = engine(&fake)
            .create(&new, Box::new(journal.clone()))
            .unwrap();
        let handle = created.handle;
        assert_eq!(handle.snapshot().font.glyphs().len(), 2);
        let save = Command::DocSave(DocSave {});
        assert_eq!(code(handle.execute(&cli(), &save)), ErrorCode::InvalidField);

        widen(&handle);
        handle
            .execute(&cli(), &save_as("a.typefaced", false))
            .unwrap();
        assert_eq!(fake.font("a.typefaced").unwrap(), handle.snapshot().font);
        handle.execute(&cli(), &save).unwrap();
        // The journal starts from the template, so it goes on without a base.
        assert!(handle.is_journaled());
        let notes: Vec<Op> = journal.read_all().unwrap()[1..]
            .iter()
            .map(|line| serde_json::from_slice::<Record>(line).unwrap().op)
            .filter(|op| !matches!(op, Op::Command { .. }))
            .collect();
        let saved = Op::Saved {
            path: "a.typefaced".into(),
        };
        assert_eq!(notes, [saved.clone(), saved]);
    }

    #[test]
    fn a_save_without_a_base_ends_the_journal() {
        let fake = Arc::new(Fake::default());
        let blank = template(DocTemplate::Blank).unwrap();
        fake.files.lock().unwrap().insert("a.ufo".into(), blank);
        let open = Command::DocOpen(DocOpen {
            path: "a.ufo".into(),
        });
        let journal = MemoryJournal::new();
        let handle = engine(&fake)
            .create(&open, Box::new(journal.clone()))
            .unwrap()
            .handle;
        let events = handle.subscribe().unwrap();
        widen(&handle);
        // A refused save leaves the journal as it is.
        let before = journal.bytes();
        assert_eq!(
            code(handle.execute(&cli(), &save_as("a.ufo", false))),
            ErrorCode::TargetExists
        );
        assert!(handle.is_journaled());
        assert_eq!(journal.bytes(), before);
        handle.execute(&cli(), &save_as("b.ufo", false)).unwrap();
        assert!(!handle.is_journaled());
        assert!(journal.bytes().is_empty());
        widen(&handle);
        handle
            .execute(&cli(), &Command::DocSave(DocSave {}))
            .unwrap();
        assert!(journal.bytes().is_empty());
        drop(handle);
        let failures = events
            .iter()
            .filter(|event| matches!(event, EngineEvent::JournalFailed { .. }))
            .count();
        assert_eq!(failures, 1);
    }

    #[test]
    fn open_save_as_overwrite_and_close() {
        let fake = Arc::new(Fake::default());
        let blank = template(DocTemplate::Blank).unwrap();
        fake.files
            .lock()
            .unwrap()
            .insert("a.ufo".into(), blank.clone());
        fake.files.lock().unwrap().insert("b.ufo".into(), blank);
        let open = Command::DocOpen(DocOpen {
            path: "a.ufo".into(),
        });
        let created = engine(&fake)
            .create(&open, Box::new(MemoryJournal::new()))
            .unwrap();
        assert_eq!(created.warnings, ["a.ufo: a warning"]);
        assert!(!created.read_only);
        let handle = created.handle;
        // What the repository says a file lacks reaches the caller.
        let warning = |message: &str| {
            let message = message.to_owned();
            [Event::Warning { message }]
        };

        widen(&handle);
        let saved = handle.execute(&cli(), &Command::DocSave(DocSave {}));
        assert_eq!(saved.unwrap().events, warning("a.ufo: saved with a loss"));
        assert_eq!(fake.font("a.ufo").unwrap(), handle.snapshot().font);

        assert_eq!(
            code(handle.execute(&cli(), &save_as("b.ufo", false))),
            ErrorCode::TargetExists
        );
        let saved = handle.execute(&cli(), &save_as("b.ufo", true)).unwrap();
        assert_eq!(saved.events, warning("b.ufo: saved as with a loss"));
        assert_eq!(*fake.closed.lock().unwrap(), [SessionId(1)]);

        // Saved: closing needs no discard; afterwards every call fails.
        let close = |discard| Command::DocClose(DocClose { discard });
        handle.execute(&cli(), &close(false)).unwrap();
        assert_eq!(*fake.closed.lock().unwrap(), [SessionId(1), SessionId(2)]);
        let changed = Command::GlyphSetWidth(GlyphSetWidth {
            id: GlyphId(1),
            layer: tf_commands::command::LayerId(0),
            width: 999.0,
        });
        assert_eq!(code(handle.execute(&cli(), &changed)), ErrorCode::Io);
    }

    #[test]
    fn close_refuses_unsaved_changes_unless_discarded() {
        let fake = Arc::new(Fake::default());
        fake.files
            .lock()
            .unwrap()
            .insert("a.ufo".into(), template(DocTemplate::Blank).unwrap());
        let open = Command::DocOpen(DocOpen {
            path: "a.ufo".into(),
        });
        let handle = engine(&fake)
            .create(&open, Box::new(MemoryJournal::new()))
            .unwrap()
            .handle;
        widen(&handle);
        let close = |discard| Command::DocClose(DocClose { discard });
        assert_eq!(
            code(handle.execute(&cli(), &close(false))),
            ErrorCode::UnsavedChanges
        );
        handle.execute(&cli(), &close(true)).unwrap();
        assert_eq!(*fake.closed.lock().unwrap(), [SessionId(1)]);
        assert_eq!(code(handle.execute(&cli(), &close(true))), ErrorCode::Io);
        assert_eq!(
            code(handle.diff(tf_commands::query::SandboxId(0))),
            ErrorCode::Io
        );
    }

    #[test]
    fn closing_clears_the_journal_and_dropping_every_handle_closes_the_session() {
        let fake = Arc::new(Fake::default());
        fake.files
            .lock()
            .unwrap()
            .insert("a.ufo".into(), template(DocTemplate::Blank).unwrap());
        let open = Command::DocOpen(DocOpen {
            path: "a.ufo".into(),
        });
        let journal = MemoryJournal::new();
        let handle = engine(&fake)
            .create(&open, Box::new(journal.clone()))
            .unwrap()
            .handle;
        widen(&handle);
        let close = Command::DocClose(DocClose { discard: true });
        handle.execute(&cli(), &close).unwrap();
        assert!(
            journal.bytes().is_empty(),
            "discarded edits stay recoverable"
        );

        let handle = engine(&fake)
            .create(&open, Box::new(MemoryJournal::new()))
            .unwrap()
            .handle;
        drop(handle);
        // The actor ends on its own thread once the mailbox closes.
        for _ in 0..200 {
            if fake.closed.lock().unwrap().contains(&SessionId(2)) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("the session of a dropped document was not closed");
    }

    #[test]
    fn a_read_only_document_is_saved_only_elsewhere() {
        let fake = Arc::new(Fake {
            read_only: BTreeSet::from(["new.typefaced".to_owned()]),
            ..Fake::default()
        });
        fake.files.lock().unwrap().insert(
            "new.typefaced".into(),
            template(DocTemplate::Blank).unwrap(),
        );
        let open = Command::DocOpen(DocOpen {
            path: "new.typefaced".into(),
        });
        let created = engine(&fake)
            .create(&open, Box::new(MemoryJournal::new()))
            .unwrap();
        assert!(created.read_only);
        // Not even over itself, with overwrite: that would rewrite it in an older format.
        assert_eq!(
            code(
                created
                    .handle
                    .execute(&cli(), &save_as("new.typefaced", true))
            ),
            ErrorCode::ReadOnly
        );
        let save = Command::DocSave(DocSave {});
        assert_eq!(
            code(created.handle.execute(&cli(), &save)),
            ErrorCode::ReadOnly
        );
        created
            .handle
            .execute(&cli(), &save_as("copy.typefaced", false))
            .unwrap();
        created.handle.execute(&cli(), &save).unwrap();
    }

    #[test]
    fn refused_calls_keep_their_codes() {
        let open = Command::DocOpen(DocOpen {
            path: "missing.ufo".into(),
        });
        // No repository.
        assert_eq!(
            code(Engine::new().create(&open, Box::new(MemoryJournal::new()))),
            ErrorCode::NotImplemented
        );
        let fake = Arc::new(Fake::default());
        assert_eq!(
            code(engine(&fake).create(&open, Box::new(MemoryJournal::new()))),
            ErrorCode::Io
        );
        assert_eq!(
            code(engine(&fake).create(&save_as("x", false), Box::new(MemoryJournal::new()))),
            ErrorCode::InvalidField
        );
        let new = Command::DocNew(DocNew {
            template: DocTemplate::Blank,
        });
        let handle = engine(&fake)
            .create(&new, Box::new(MemoryJournal::new()))
            .unwrap()
            .handle;
        assert_eq!(code(handle.execute(&cli(), &new)), ErrorCode::InvalidField);
        let txn = handle.begin("edit").unwrap();
        let in_txn = ExecCtx {
            txn: Some(txn),
            ..cli()
        };
        assert_eq!(
            code(handle.execute(&in_txn, &save_as("x", false))),
            ErrorCode::TransactionOpen
        );
        assert_eq!(
            code(handle.execute(&cli(), &save_as("x", false))),
            ErrorCode::TransactionOpen
        );
        // A document without a repository cannot save.
        let bare = Engine::new()
            .create(&new, Box::new(MemoryJournal::new()))
            .unwrap()
            .handle;
        assert_eq!(
            code(bare.execute(&cli(), &save_as("x", false))),
            ErrorCode::NotImplemented
        );
    }

    #[test]
    fn the_blank_template_has_two_glyphs_at_1000_units() {
        let font = template(DocTemplate::Blank).unwrap();
        let info = &font.source(font.default_source()).unwrap().font_info;
        assert_eq!(info.number(keys::UNITS_PER_EM), Some(1000.0));
        let names: Vec<&str> = font.glyphs().iter().map(|(_, g)| g.name.as_str()).collect();
        assert_eq!(names, [".notdef", "space"]);
        let space = font.glyph(font.glyphs().id_of("space").unwrap()).unwrap();
        assert_eq!(space.codepoints(LayerId(0)), [' ']);
    }

    #[test]
    fn port_errors_keep_their_code() {
        let known = port_error(PortError::new("E_TARGET_EXISTS", "x exists"));
        assert_eq!(known.code, ErrorCode::TargetExists);
        assert_eq!(known.message, "x exists");
        assert_eq!(
            port_error(PortError::new("E_WHAT", "?")).code,
            ErrorCode::Io
        );
    }
}
