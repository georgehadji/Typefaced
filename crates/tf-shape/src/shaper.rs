//! [`Shaper`]: the engine's service for `shape.test`, over the `FontCompiler` port.
//!
//! A source is compiled alone, as a static font with its own feature code and kerning. So a
//! designspace that fontc refuses (masters that do not match, a discrete axis) still shapes,
//! and what only the variable font has, its designspace rules, is not in the answer. A source
//! that fontc refuses gives the reason as the answer.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use tf_commands::query::ShapedText;
use tf_commands::{CommandError, ErrorCode};
use tf_engine::{DocState, ShapeJob, ShapeService};
use tf_model::{LibValue, SourceId};
use tf_ports::{CompileRequest, FontCompiler, PortError};

use crate::{Font, Settings, check_text, open, shape};

/// The ufo2ft key that says whether a font gets its production names.
const PRODUCTION_NAMES_KEY: &str = "com.github.googlei18n.ufo2ft.useProductionNames";

/// A font, or why the source does not compile.
type Compiled = Result<Font, String>;

/// Compiles and shapes. Keeps the last font, so that several texts cost one compile.
pub struct Shaper {
    compiler: Box<dyn FontCompiler>,
    /// `Weak`: a font that is kept must not keep a discarded sandbox.
    last: Mutex<Option<(Weak<DocState>, SourceId, Font)>>,
}

impl Shaper {
    #[must_use]
    pub fn new(compiler: Box<dyn FontCompiler>) -> Self {
        Self {
            compiler,
            last: Mutex::new(None),
        }
    }

    /// The font of one source of `job.state`, from the last call if that asked for the same.
    fn font(&self, job: &ShapeJob<'_>, id: SourceId) -> Result<Compiled, CommandError> {
        // Held while it compiles: a second call for the same state waits for the font.
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((state, source, font)) = &*last
            && state.as_ptr() == Arc::as_ptr(job.state)
            && *source == id
        {
            return Ok(Ok(font.clone()));
        }
        let compiled = self.compile(job, id)?;
        // Included files can change while the state stays the same.
        let includes = job
            .state
            .font
            .source(id)
            .is_some_and(|s| s.features.contains("include"));
        // A refusal is not kept: it can have another cause than the font, such as a full disk.
        *last = match &compiled {
            Ok(font) if !includes => Some((Arc::downgrade(job.state), id, font.clone())),
            _ => None,
        };
        Ok(compiled)
    }

    /// Compiles one source.
    ///
    /// shortcut: a whole TTF, outlines included (Inria Sans: 50 ms in a release build). M4's live
    /// preview needs the layout-only font of §5.14.
    fn compile(&self, job: &ShapeJob<'_>, id: SourceId) -> Result<Compiled, CommandError> {
        let document = &job.state.font;
        let refused = |e: &dyn ToString| CommandError::new(ErrorCode::CompileFailed, e.to_string());
        let mut font = tf_interp::master(document, id).map_err(|e| refused(&e))?;
        // Glyphs are called what the document calls them.
        if let Some(mut source) = font.source(id).cloned() {
            let source_mut = Arc::make_mut(&mut source);
            Arc::make_mut(&mut source_mut.lib)
                .insert(PRODUCTION_NAMES_KEY.into(), LibValue::Boolean(false));
            font.replace_source(id, source).map_err(|e| refused(&e))?;
        }
        let master = document.designspace().and_then(|designspace| {
            let master = designspace.masters.iter().find(|m| m.source == id)?;
            Some(master.filename.clone())
        });
        let request = CompileRequest {
            source: job.source.map(Path::to_path_buf),
            // shortcut: no shared folder, so a font that builds only with `--shared-features` does
            // not shape. Give `Shaper` the folder when a project can name one.
            shared_features: None,
            master,
        };
        match self.compiler.compile_ttf(&font, &request) {
            Ok(bytes) => Ok(Ok(open(bytes)?)),
            Err(error) => {
                let io = error.code == ErrorCode::Io.as_str();
                let reason = reason(error, job.source);
                match io {
                    true => Err(CommandError::new(ErrorCode::Io, reason)),
                    false => Ok(Err(reason)),
                }
            }
        }
    }
}

impl ShapeService for Shaper {
    fn shape(&self, job: ShapeJob<'_>) -> Result<ShapedText, CommandError> {
        let query = job.query;
        check_text(&query.text)?;
        let settings = Settings::with_features(&query.features)?;
        let font = &job.state.font;
        let id = query
            .source
            .map_or(font.default_source(), |id| SourceId(id.0));
        if font.source(id).is_none() {
            let message = format!("no source {}", id.0);
            return Err(CommandError::new(ErrorCode::SourceNotFound, message));
        }
        Ok(match self.font(&job, id)? {
            Ok(font) => ShapedText {
                glyphs: shape(&font, &query.text, &settings)?,
                error: None,
            },
            Err(error) => ShapedText {
                glyphs: Vec::new(),
                error: Some(error),
            },
        })
    }
}

/// The text of `error` for a reader who sees this font and nothing else of this computer, such
/// as a model: no folder names, and no lines of the files that the feature code includes.
fn reason(error: PortError, document: Option<&Path>) -> String {
    let error = match document.and_then(Path::parent) {
        Some(folder) => error.without_folder(folder),
        None => error,
    };
    let text = error.to_string();
    // A panic can quote any text it worked on.
    if error.code == ErrorCode::CompilerPanicked.as_str() {
        return "the compiler crashed on this source; undo the last change to the feature code"
            .into();
    }
    // Where the compiler puts the copies of included files. It quotes the lines it refuses, so
    // only the places in the source's own code are kept.
    if !text.contains("typefaced-includes/") {
        return text;
    }
    let places = text
        .lines()
        .filter(|line| line.starts_with("in ") && line.contains("features.fea at "));
    let first = text.lines().take(1).chain(places);
    let note = "a file that the feature code includes has a problem, or is no feature code";
    first.chain([note]).collect::<Vec<_>>().join("\n")
}
