//! [`Compiler`]: the `FontCompiler` port over fontc. It checks the model, writes it as a
//! temporary project with the feature files it includes, and compiles that (M2 gate G2).

use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fontc::Input;
use tempfile::TempDir;
use tf_commands::ErrorCode;
use tf_model::{Font, SourceId};
use tf_ports::{CompileRequest, FontCompiler, PortError};
use tf_qa::export;

use crate::preflight::includes::{self, FeatureFiles};
use crate::{CompileError, Finding, SourceOutlines, capture_panic, generate, ttf_to_otf};

/// fontc, and for OTF the `CFF ` table of this crate. Holds no state.
#[derive(Clone, Debug)]
pub struct Compiler {
    temp: PathBuf,
}

impl Default for Compiler {
    /// Writes its temporary projects where the system keeps temporary files.
    fn default() -> Self {
        Self::with_temp(std::env::temp_dir())
    }
}

impl Compiler {
    /// Writes its temporary projects into the folder `temp`, which must exist. Each is removed
    /// when its compile ends, however it ends.
    #[must_use]
    pub fn with_temp(temp: PathBuf) -> Self {
        Self { temp }
    }

    /// The TTF of `font`, and what `then` makes of it and the source fontc read.
    fn compile<T>(
        &self,
        font: &Font,
        request: &CompileRequest,
        then: impl FnOnce(Vec<u8>, &Path) -> Result<T, CompileError>,
    ) -> Result<T, PortError> {
        let folder = TempDir::with_prefix_in("typefaced-", &self.temp)
            .map_err(|e| PortError::from(CompileError::from(e)).without_folder(&self.temp))?;
        // The checks as well: the parser of feature code panics on some broken files. What is
        // borrowed here is only read.
        capture_panic(AssertUnwindSafe(|| {
            let font = checked(font, request, folder.path())?;
            let source = tf_io::write_scratch(&font, folder.path())?;
            then(generate(&Input::new(&source)?)?, &source)
        }))
        .map_err(|error| PortError::from(error).without_folder(folder.path()))
    }
}

impl FontCompiler for Compiler {
    fn compile_ttf(&self, font: &Font, request: &CompileRequest) -> Result<Vec<u8>, PortError> {
        self.compile(font, request, |ttf, _| Ok(ttf))
    }

    fn compile_otf(&self, font: &Font, request: &CompileRequest) -> Result<Vec<u8>, PortError> {
        if font.designspace().is_some() {
            let reason = "an OTF is made from one source, not from a designspace";
            return Err(CompileError::Transplant(reason.into()).into());
        }
        self.compile(font, request, |ttf, ufo| {
            ttf_to_otf(&ttf, &SourceOutlines::from_ufo(ufo)?)
        })
    }

    fn version(&self) -> String {
        format!("fontc {}", fontc::version())
    }
}

impl From<CompileError> for PortError {
    fn from(error: CompileError) -> Self {
        Self::new(error.code(), error.to_string())
    }
}

impl CompileError {
    /// The stable error code (implementation plan §10.1).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Temp(_) => ErrorCode::Io,
            Self::Preflight(findings) if findings.iter().any(|f| f.outside_project) => {
                ErrorCode::PathOutsideProject
            }
            Self::Preflight(_) => ErrorCode::PreflightFailed,
            Self::Panicked(_) => ErrorCode::CompilerPanicked,
            Self::UnsupportedSource(_)
            | Self::Fontc(_)
            | Self::Ufo(_)
            | Self::Outline { .. }
            | Self::MissingOutline(_)
            | Self::Read(_)
            | Self::Transplant(_)
            | Self::Cff(_)
            | Self::Write(_)
            | Self::Project(_) => ErrorCode::CompileFailed,
        }
        .as_str()
    }
}

/// Checks `font` as [`compile_to_ttf`](crate::compile_to_ttf) checks files. Copies the files
/// its feature code includes into `folder`, and returns the font with feature code that reads
/// the copies: fontc then reads exactly what was checked.
fn checked(font: &Font, request: &CompileRequest, folder: &Path) -> Result<Font, CompileError> {
    // Where the UFO of a source would be. Includes of a font that was never saved can only be
    // in the shared folder.
    let unsaved = request.shared_features.as_deref().unwrap_or(folder);
    let unsaved = unsaved.join("font.ufo");
    let document = request.source.as_deref().unwrap_or(&unsaved);
    let home = document.parent().unwrap_or(Path::new(""));
    let ufo = |id: SourceId| match font.designspace() {
        None => match &request.master {
            Some(filename) => home.join(filename),
            None => document.to_path_buf(),
        },
        Some(designspace) => {
            let master = designspace.masters.iter().find(|m| m.source == id);
            home.join(master.map_or("", |m| &m.filename))
        }
    };

    let (masters, project) = tf_qa::project(font);
    let shared = export::components(&project)
        .into_iter()
        .chain(export::numbers(&project));
    let mut findings = Vec::new();
    for found in shared {
        let Some(&(id, layer)) = masters.get(found.master) else {
            continue;
        };
        let layers = font.source(id).map_or(&[][..], |source| &source.layers);
        // The first layer is the UFO itself.
        let layer = layers.iter().skip(1).find(|l| l.id == layer);
        findings.push(Finding {
            source: ufo(id),
            glyph: found.glyph,
            problem: match layer {
                Some(layer) => {
                    format!("in the layer {:?}, {}", layer.name.as_str(), found.problem)
                }
                None => found.problem,
            },
            fix: found.fix,
            outside_project: false,
        });
    }

    let sources: Vec<_> = font.sources().map(|(id, s)| (id, Arc::clone(s))).collect();
    let texts = sources
        .iter()
        .map(|(id, source)| (ufo(*id), Arc::clone(&source.features)))
        .collect();
    let home = request.source.as_ref().map(|_| home);
    let files = FeatureFiles::load_texts(texts, home, request.shared_features.as_deref());
    includes::check(&files, &mut findings);
    if !findings.is_empty() {
        return Err(CompileError::Preflight(findings));
    }

    let mut font = font.clone();
    let count = sources.len();
    let mut copies = files.into_copies().into_iter().enumerate();
    for ((id, mut source), (_, text)) in sources.into_iter().zip(copies.by_ref().take(count)) {
        Arc::make_mut(&mut source).features = text.into();
        font.replace_source(id, source)
            .map_err(|e| tf_io::IoError::InvalidField {
                path: ufo(id),
                message: e.to_string(),
            })?;
    }
    for (number, text) in copies {
        let path = folder.join(includes::copy_name(number));
        std::fs::create_dir_all(path.parent().unwrap_or(folder))?;
        std::fs::write(path, text)?;
    }
    Ok(font)
}
