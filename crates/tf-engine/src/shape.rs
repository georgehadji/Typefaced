//! `shape.test` (M3 gate G3): the service that compiles and shapes, which the composition root
//! gives the engine. [`DocHandle::query`](crate::DocHandle::query) runs it on the caller's
//! thread, so the document goes on while it works.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;

use tf_commands::query::{ShapeTest, ShapedText};
use tf_commands::{CommandError, ErrorCode};

use crate::document::DocState;

/// What to shape.
#[derive(Clone, Copy, Debug)]
pub struct ShapeJob<'a> {
    /// The document or a sandbox. The same `Arc` means the same font, so a service can keep
    /// what it compiled.
    pub state: &'a Arc<DocState>,
    /// Where the document was opened from or last saved to.
    pub source: Option<&'a Path>,
    pub query: &'a ShapeTest,
}

/// Compiles a state and sets text with it.
pub trait ShapeService: Send + Sync {
    /// A source that does not compile is an answer, with the reason in [`ShapedText::error`]:
    /// whoever writes the feature code needs it. The reason names no folder of this computer.
    fn shape(&self, job: ShapeJob<'_>) -> Result<ShapedText, CommandError>;
}

/// Runs `service`. A panic in it is an error: it must not end the caller.
pub(crate) fn run(
    service: Option<&dyn ShapeService>,
    job: ShapeJob<'_>,
) -> Result<ShapedText, CommandError> {
    let service = service.ok_or_else(|| {
        CommandError::new(ErrorCode::NotImplemented, "this program cannot shape text")
    })?;
    // The service only reads the state.
    catch_unwind(AssertUnwindSafe(|| service.shape(job))).unwrap_or_else(|_| {
        let message = "the text was not shaped because of an internal error";
        Err(CommandError::new(ErrorCode::CompileFailed, message))
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Mutex;

    use tf_commands::command::{DocClose, DocTemplate, FeaturesEditCode};
    use tf_commands::query::{QueryResponse, SandboxId};
    use tf_commands::{Command, Query};

    use super::*;
    use crate::{DocHandle, Engine, ExecCtx, MemoryJournal, Origin};

    /// Answers with the feature code of the state it got.
    #[derive(Default)]
    struct Fake {
        seen: Mutex<Vec<(Arc<DocState>, Option<PathBuf>)>>,
    }

    impl ShapeService for Fake {
        fn shape(&self, job: ShapeJob<'_>) -> Result<ShapedText, CommandError> {
            assert!(job.query.text != "panic", "a bug in a shaper");
            let source = job.source.map(Path::to_path_buf);
            self.seen
                .lock()
                .unwrap()
                .push((Arc::clone(job.state), source));
            let font = &job.state.font;
            let code = font.source(font.default_source()).unwrap().features.clone();
            Ok(ShapedText {
                glyphs: Vec::new(),
                error: Some(code.to_string()),
            })
        }
    }

    fn open(engine: &Engine, source: Option<&str>) -> DocHandle {
        let font = crate::files::template(DocTemplate::Blank).unwrap();
        let source = source.map(str::to_owned);
        engine
            .open(font, source, Box::new(MemoryJournal::new()))
            .unwrap()
    }

    fn with(service: &Arc<Fake>) -> Engine {
        Engine::new().with_shaper(Arc::clone(service) as Arc<dyn ShapeService>)
    }

    fn ask(
        handle: &DocHandle,
        text: &str,
        sandbox: Option<SandboxId>,
    ) -> Result<String, ErrorCode> {
        let query = Query::ShapeTest(ShapeTest {
            text: text.into(),
            features: Vec::new(),
            source: None,
        });
        match handle.query(&query, sandbox) {
            Ok(QueryResponse::Shaped(shaped)) => Ok(shaped.error.unwrap()),
            Ok(other) => panic!("{other:?}"),
            Err(error) => Err(error.code),
        }
    }

    #[test]
    fn the_service_gets_the_state_asked_about_and_the_path_of_the_document() {
        let service = Arc::new(Fake::default());
        let handle = open(&with(&service), Some("fonts/a.ufo"));
        let sandbox = handle.fork("try").unwrap();
        let mut inside = ExecCtx::new(Origin::User, 0);
        inside.sandbox = Some(sandbox);
        let edit = Command::FeaturesEditCode(FeaturesEditCode {
            source: None,
            find: String::new(),
            replace: "# new".into(),
        });
        handle.execute(&inside, &edit).unwrap();

        assert_eq!(ask(&handle, "a", Some(sandbox)), Ok("# new".into()));
        assert_eq!(ask(&handle, "b", Some(sandbox)), Ok("# new".into()));
        assert_eq!(ask(&handle, "a", None), Ok(String::new()));

        let seen = service.seen.lock().unwrap();
        assert!(seen.iter().all(|s| s.1 == Some("fonts/a.ufo".into())));
        // The same `Arc` while nothing changes.
        assert!(Arc::ptr_eq(&seen[0].0, &seen[1].0));
        assert!(Arc::ptr_eq(&seen[2].0, &handle.snapshot()));
    }

    #[test]
    fn a_sandbox_that_is_gone_and_a_closed_document_are_errors() {
        let handle = open(&with(&Arc::default()), None);
        let sandbox = handle.fork("try").unwrap();
        handle.discard(sandbox).unwrap();
        assert_eq!(
            ask(&handle, "a", Some(sandbox)),
            Err(ErrorCode::SandboxNotFound)
        );
        let close = Command::DocClose(DocClose { discard: true });
        handle
            .execute(&ExecCtx::new(Origin::User, 0), &close)
            .unwrap();
        assert!(ask(&handle, "a", None).is_err());
    }

    #[test]
    fn a_panic_in_the_service_is_an_error_and_the_document_goes_on() {
        let handle = open(&with(&Arc::default()), None);
        assert_eq!(ask(&handle, "panic", None), Err(ErrorCode::CompileFailed));
        assert_eq!(ask(&handle, "a", None), Ok(String::new()));
    }

    #[test]
    fn an_engine_without_a_shaper_says_so() {
        let handle = open(&Engine::new(), None);
        assert_eq!(ask(&handle, "a", None), Err(ErrorCode::NotImplemented));
    }
}
