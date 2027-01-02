//! [`Build`]: runs a validated plan.

use tf_commands::command::GlyphId;
use tf_commands::query::{ExportProfile, Finding, Severity};
use tf_geometry::BooleanEngine;
use tf_model::{Font, Name};
use tf_ops::{ComponentPolicy, Direction, OpError};
use tf_ports::{CompileRequest, FontCompiler, Hinter, Woff2Codec};

use crate::plan::styles;
use crate::progress::Cancellable;
use crate::{BuildError, CancelFlag, ExportPlan, Progress, Stage, Validated};

/// The tools of a build.
pub struct Build<'a, E> {
    /// Removes overlaps. Pass one that checks its results (`tf_boolean::Checked`).
    pub engine: &'a E,
    pub compiler: &'a dyn FontCompiler,
    /// Runs only when the request asks for hinting.
    pub hinter: &'a dyn Hinter,
    pub woff2: &'a dyn Woff2Codec,
}

/// What a build made.
#[derive(Clone, Debug, PartialEq)]
pub struct Built {
    /// Style by style, in the order of the designspace.
    pub outputs: Vec<Output>,
    /// Warnings and notes of the preflight.
    pub findings: Vec<Finding>,
}

/// One font file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    /// Family and style name.
    pub style: String,
    pub format: Format,
    pub bytes: Vec<u8>,
}

/// The format of a font file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Ttf,
    Otf,
    Woff2,
}

/// The fonts of one style, ready to compile.
struct Prepared {
    style: String,
    request: CompileRequest,
    ttf: Font,
    /// The font for the OTF, which has no components.
    otf: Option<Font>,
}

impl<E: BooleanEngine> Build<'_, E> {
    /// Makes every font of `plan`, or none. Blocks until it is done; `cancel` stops it, and
    /// `progress` hears of every stage before it starts.
    pub fn run(
        &self,
        plan: ExportPlan<Validated>,
        cancel: &CancelFlag,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<Built, BuildError> {
        let ExportPlan {
            font,
            request,
            findings,
            ..
        } = plan;
        let profile = request.profile;
        let styles = styles(&font, profile);
        let total = styles.len();
        let mut start = |stage, done| {
            progress(Progress { stage, done, total });
            match cancel.is_cancelled() {
                true => Err(BuildError::Cancelled),
                false => Ok(()),
            }
        };

        let mut ready = Vec::with_capacity(total);
        let mut problems = Vec::new();
        for (done, style) in styles.iter().enumerate() {
            start(Stage::Instance, done)?;
            let made = style.font(&font)?;
            let name = style_name(&made);
            let request = CompileRequest {
                master: master_file(&font, &made),
                ..request.compile.clone()
            };
            start(Stage::Prepare, done)?;
            // Overlaps in a variable font stay: without them its masters would not match, and
            // directions can only be set once they are gone.
            let fonts = match profile {
                ExportProfile::Variable => Ok((made, None)),
                ExportProfile::Web => self.prepare(&made, cancel).map(|ttf| (ttf, None)),
                ExportProfile::Desktop => self.prepare(&made, cancel).and_then(|ttf| {
                    let flat = tf_ops::decompose(&made, ComponentPolicy::DecomposeAll)?.font;
                    Ok((ttf, Some(self.prepare(&flat, cancel)?)))
                }),
            };
            if cancel.is_cancelled() {
                return Err(BuildError::Cancelled);
            }
            match fonts {
                Ok((ttf, otf)) => ready.push(Prepared {
                    style: name,
                    request,
                    ttf,
                    otf,
                }),
                Err(error) => problems.push(finding(&font, &name, &error)),
            }
        }
        if !problems.is_empty() {
            problems.extend(findings);
            return Err(BuildError::Preflight(problems));
        }

        let mut outputs = Vec::new();
        for (done, font) in ready.into_iter().enumerate() {
            let Prepared {
                style,
                request: from,
                ttf,
                otf,
            } = font;
            let mut output = |format, bytes| {
                outputs.push(Output {
                    style: style.clone(),
                    format,
                    bytes,
                });
            };
            start(Stage::Compile, done)?;
            let mut ttf = self.compiler.compile_ttf(&ttf, &from)?;
            if let Some(options) = &request.hint {
                start(Stage::Hint, done)?;
                ttf = self.hinter.hint_ttf(&ttf, options)?;
            }
            if profile != ExportProfile::Desktop {
                start(Stage::Pack, done)?;
                let woff2 = self.woff2.encode(&ttf)?;
                if profile == ExportProfile::Variable {
                    output(Format::Ttf, ttf);
                }
                output(Format::Woff2, woff2);
                continue;
            }
            output(Format::Ttf, ttf);
            if let Some(otf) = otf {
                start(Stage::Compile, done)?;
                output(Format::Otf, self.compiler.compile_otf(&otf, &from)?);
            }
        }
        if cancel.is_cancelled() {
            return Err(BuildError::Cancelled);
        }
        Ok(Built { outputs, findings })
    }

    /// The outlines of a static font as the compiler wants them (`tf-ops`: both flavours in the
    /// PostScript direction). Any error may be that of a cancelled build.
    fn prepare(&self, font: &Font, cancel: &CancelFlag) -> Result<Font, OpError> {
        let engine = Cancellable {
            engine: self.engine,
            cancel,
        };
        let font = tf_ops::remove_overlaps(font, &engine)?.font;
        let font = tf_ops::round(&font)?.font;
        Ok(tf_ops::set_direction(&font, Direction::PostScript)?.font)
    }
}

/// Family and style name of a static font, or of the default master of a variable one.
fn style_name(font: &Font) -> String {
    let info = font.source(font.default_source()).map(|s| &s.font_info);
    let names = info.map(|info| [info.family_name(), info.style_name()]);
    let names: Vec<&str> = names.into_iter().flatten().flatten().collect();
    names.join(" ")
}

/// The UFO whose data the static font `made` has, as the designspace of `document` names it.
fn master_file(document: &Font, made: &Font) -> Option<String> {
    if made.designspace().is_some() {
        return None;
    }
    let masters = &document.designspace()?.masters;
    let master = masters.iter().find(|m| m.source == made.default_source())?;
    Some(master.filename.clone())
}

/// A problem of the outlines that only the preparation finds, as a finding about a glyph.
fn finding(document: &Font, style: &str, error: &OpError) -> Finding {
    let (glyph, check, fix): (Option<&Name>, _, _) = match error {
        OpError::Boolean { glyph, .. } => (
            Some(glyph),
            "overlaps",
            "Remove the overlaps of this glyph by hand, or simplify its outline",
        ),
        OpError::ComponentCycle { glyph }
        | OpError::MissingBase { glyph, .. }
        | OpError::TooLarge { glyph } => (
            Some(glyph),
            "components",
            "Correct the components of this glyph",
        ),
        OpError::Model(_) => (None, "outlines", "Correct the outlines of this style"),
    };
    Finding {
        check: check.into(),
        severity: Severity::Blocking,
        glyph: glyph
            .and_then(|name| document.glyphs().id_of(name))
            .map(|id| GlyphId(id.0)),
        message: format!("in the style {style:?}, {error}. {fix}."),
        fix: None,
    }
}
