//! `export.build` (M2 gate G10): the service that builds the fonts, which the composition root
//! gives the engine. The actor runs it on the current state, as it runs the file commands
//! ([`crate::files`]), but changes nothing and writes nothing to the journal.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use tf_commands::build::{BuildReport, Progress};
use tf_commands::command::ExportBuild;
use tf_commands::{CommandError, ErrorCode};
use tf_model::Font;

use crate::ctx::Revision;

/// What to build.
#[derive(Clone, Copy, Debug)]
pub struct BuildJob<'a> {
    pub font: &'a Font,
    pub revision: Revision,
    /// Where the document was opened from or last saved to.
    pub source: Option<&'a Path>,
    pub command: &'a ExportBuild,
}

/// Builds fonts and writes them.
pub trait BuildService: Send + Sync {
    /// Blocks until the files are written. Stops with `E_EXPORT_CANCELLED` soon after `cancel`
    /// becomes `true`, and tells `progress` of every stage before it starts.
    fn build(
        &self,
        job: BuildJob<'_>,
        cancel: &Arc<AtomicBool>,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<BuildReport, CommandError>;
}

/// Runs `service`. A panic in it is an error: it must not end the actor, which holds the
/// document.
pub(crate) fn run(
    service: Option<&dyn BuildService>,
    job: BuildJob<'_>,
    cancel: &Arc<AtomicBool>,
    progress: &mut dyn FnMut(Progress),
) -> Result<BuildReport, CommandError> {
    let service = service.ok_or_else(|| {
        CommandError::new(ErrorCode::NotImplemented, "this program cannot build fonts")
    })?;
    // The service only reads the font, and its progress goes to channels.
    catch_unwind(AssertUnwindSafe(|| service.build(job, cancel, progress))).unwrap_or_else(|_| {
        let message = "the export stopped because of an internal error";
        Err(CommandError::new(ErrorCode::CompileFailed, message))
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::sync::atomic::Ordering;
    use std::sync::mpsc::{Receiver, Sender, channel};
    use std::time::Duration;

    use tf_commands::Command;
    use tf_commands::build::Stage;
    use tf_commands::command::{
        DocClose, DocNew, DocTemplate, ExportOptions, GlyphId, GlyphSetWidth, LayerId,
    };
    use tf_commands::query::ExportProfile;
    use tf_ports::JournalStore;

    use super::*;
    use crate::{DocHandle, Engine, EngineEvent, Event, ExecCtx, MemoryJournal, Origin};

    /// Reports two stages, and waits for the cancel when `waits`.
    #[derive(Default)]
    struct Fake {
        waits: bool,
        panics: bool,
        sources: Mutex<Vec<Option<PathBuf>>>,
        started: Mutex<Option<Sender<()>>>,
    }

    impl BuildService for Fake {
        fn build(
            &self,
            job: BuildJob<'_>,
            cancel: &Arc<AtomicBool>,
            progress: &mut dyn FnMut(Progress),
        ) -> Result<BuildReport, CommandError> {
            assert!(!self.panics, "a bug in a build");
            let source = job.source.map(Path::to_path_buf);
            self.sources.lock().unwrap().push(source);
            for stage in [Stage::Instance, Stage::Compile] {
                let (done, total) = (0, 1);
                progress(Progress { stage, done, total });
            }
            if self.waits {
                if let Some(started) = self.started.lock().unwrap().take() {
                    started.send(()).unwrap();
                }
                for _ in 0..1000 {
                    if cancel.load(Ordering::Relaxed) {
                        return Err(CommandError::new(ErrorCode::ExportCancelled, "stopped"));
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                panic!("no cancel came");
            }
            assert!(!cancel.load(Ordering::Relaxed), "an old cancel");
            Ok(report(job.revision.0))
        }
    }

    fn report(revision: u32) -> BuildReport {
        BuildReport {
            revision,
            profile: ExportProfile::Web,
            hinting: None,
            shared_features: false,
            compiler: "fake".into(),
            findings: Vec::new(),
            outputs: Vec::new(),
            timings: Vec::new(),
        }
    }

    fn export() -> Command {
        Command::ExportBuild(ExportBuild {
            profile: ExportProfile::Web,
            destination: "out".into(),
            options: ExportOptions {
                hint: false,
                shared_features: None,
            },
            overwrite: false,
        })
    }

    fn ctx() -> ExecCtx {
        ExecCtx::new(Origin::User, 0)
    }

    fn open(service: Fake) -> (DocHandle, MemoryJournal, Arc<Fake>) {
        let service = Arc::new(service);
        let engine = Engine::new().with_builder(Arc::clone(&service) as Arc<dyn BuildService>);
        let journal = MemoryJournal::new();
        let new = Command::DocNew(DocNew {
            template: DocTemplate::Blank,
        });
        let created = engine.create(&new, Box::new(journal.clone())).unwrap();
        (created.handle, journal, service)
    }

    fn widen(handle: &DocHandle) {
        let command = Command::GlyphSetWidth(GlyphSetWidth {
            id: GlyphId(1),
            layer: LayerId(0),
            width: 300.0,
        });
        handle.execute(&ctx(), &command).unwrap();
    }

    fn progress(events: &Receiver<EngineEvent>) -> Vec<Stage> {
        let stage = |event| match event {
            EngineEvent::BuildProgress(progress) => Some(progress.stage),
            _ => None,
        };
        events.try_iter().filter_map(stage).collect()
    }

    #[test]
    fn a_build_returns_its_report_and_leaves_the_document_and_the_journal_alone() {
        let (handle, journal, service) = open(Fake::default());
        widen(&handle);
        let events = handle.subscribe().unwrap();
        let before = (handle.snapshot(), journal.read_all().unwrap());

        let outcome = handle.execute(&ctx(), &export()).unwrap();

        let report = Box::new(report(1));
        assert_eq!(outcome.events, [Event::Exported { report }]);
        assert!(outcome.touched.is_empty());
        assert_eq!(progress(&events), [Stage::Instance, Stage::Compile]);
        assert!(Arc::ptr_eq(&before.0, &handle.snapshot()));
        assert_eq!(journal.read_all().unwrap(), before.1);
        // A new document has no file.
        assert_eq!(*service.sources.lock().unwrap(), [None]);
    }

    #[test]
    fn a_cancel_stops_the_running_build_and_not_the_next_one() {
        let (started, wait) = channel();
        let (handle, ..) = open(Fake {
            waits: true,
            started: Mutex::new(Some(started)),
            ..Fake::default()
        });
        let other = handle.clone();
        let build = std::thread::spawn(move || other.execute(&ctx(), &export()));
        wait.recv().unwrap();
        handle.cancel_build();
        let error = build.join().unwrap().unwrap_err();
        assert_eq!(error.code, ErrorCode::ExportCancelled);

        let (handle, ..) = open(Fake::default());
        handle.cancel_build();
        handle.execute(&ctx(), &export()).unwrap();
    }

    #[test]
    fn a_build_runs_only_outside_transactions_and_sandboxes_and_on_an_open_document() {
        let (handle, _, service) = open(Fake::default());
        let code = |ctx: &ExecCtx| handle.execute(ctx, &export()).unwrap_err().code;

        let sandbox = handle.fork("try").unwrap();
        let mut inside = ctx();
        inside.sandbox = Some(sandbox);
        assert_eq!(code(&inside), ErrorCode::TransactionOpen);
        let txn = handle.begin("edit").unwrap();
        assert_eq!(code(&ctx()), ErrorCode::TransactionOpen);
        handle.rollback(txn).unwrap();
        handle.execute(&ctx(), &export()).unwrap();

        let close = Command::DocClose(DocClose { discard: true });
        handle.execute(&ctx(), &close).unwrap();
        handle.execute(&ctx(), &export()).unwrap_err();
        assert_eq!(service.sources.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_recovered_document_builds_from_the_file_it_had() {
        let engine = Engine::new();
        let font = crate::files::template(DocTemplate::Blank).unwrap();
        let journal = MemoryJournal::new();
        let handle = engine.open(font, None, Box::new(journal.clone())).unwrap();
        widen(&handle);
        drop(handle);
        let service = Arc::new(Fake::default());
        let engine = engine.with_builder(Arc::clone(&service) as Arc<dyn BuildService>);

        let handle = engine.recover(Box::new(journal)).unwrap().handle;
        let outcome = handle.execute(&ctx(), &export()).unwrap();

        let report = Box::new(report(1));
        assert_eq!(outcome.events, [Event::Exported { report }]);
    }

    #[test]
    fn a_panic_in_a_build_does_not_take_the_document_with_it() {
        let (handle, ..) = open(Fake {
            panics: true,
            ..Fake::default()
        });
        let error = handle.execute(&ctx(), &export()).unwrap_err();
        assert_eq!(error.code, ErrorCode::CompileFailed);
        widen(&handle);
    }

    #[test]
    fn an_engine_without_a_builder_says_so() {
        let new = Command::DocNew(DocNew {
            template: DocTemplate::Blank,
        });
        let created = Engine::new().create(&new, Box::new(MemoryJournal::new()));
        let error = created.unwrap().handle.execute(&ctx(), &export());
        assert_eq!(error.unwrap_err().code, ErrorCode::NotImplemented);
    }
}
