//! [`Build`]: runs a validated plan.

use std::collections::HashMap;
use std::time::Duration;

use tf_commands::command::GlyphId;
use tf_commands::query::{ExportProfile, Finding, Severity};
use tf_geometry::BooleanEngine;
use tf_model::{Font, Name};
use tf_ops::{ComponentPolicy, Direction, OpError};
use tf_ports::{CompileRequest, FontCompiler, Hinter, OutputSink, PortError, Woff2Codec};

use crate::names::file_stem;
use crate::plan::styles;
use crate::progress::Cancellable;
use crate::report::{self, REPORT_FILE, Timer};
use crate::{BuildError, BuildReport, CancelFlag, ExportPlan, Progress, Stage, Validated};

/// The tools of a build.
pub struct Build<'a, E> {
    /// Removes overlaps. Pass one that checks its results (`tf_boolean::Checked`).
    pub engine: &'a E,
    pub compiler: &'a dyn FontCompiler,
    /// Runs only when the request asks for hinting.
    pub hinter: &'a dyn Hinter,
    pub woff2: &'a dyn Woff2Codec,
    /// Gets the fonts and the report.
    pub sink: &'a dyn OutputSink,
    /// The time since any fixed moment, for the timings in the report.
    pub clock: &'a dyn Fn() -> Duration,
}

/// The fonts of one style, ready to compile.
struct Prepared {
    style: String,
    /// The file name without its extension.
    stem: String,
    request: CompileRequest,
    ttf: Font,
    /// The font for the OTF, which has no components.
    otf: Option<Font>,
}

impl<E: BooleanEngine> Build<'_, E> {
    /// Makes every font of `plan`, then writes them, and the report last. Nothing is written when
    /// any font cannot be made; a write that fails leaves the files before it and no report.
    /// Blocks until it is done; `cancel` stops it until the first write, and `progress` hears of
    /// every stage before it starts.
    pub fn run(
        &self,
        plan: ExportPlan<Validated>,
        cancel: &CancelFlag,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<BuildReport, BuildError> {
        let ExportPlan {
            font,
            request,
            findings,
            ..
        } = plan;
        let profile = request.profile;
        let styles = styles(&font, profile);
        let total = styles.len();
        let count = |styles| u32::try_from(styles).unwrap_or(u32::MAX);
        self.sink.check(REPORT_FILE, request.overwrite)?;
        let mut timer = Timer::new(self.clock);
        let mut start = |stage, done| {
            timer.start(stage);
            progress(Progress {
                stage,
                done: count(done),
                total: count(total),
            });
            match cancel.is_cancelled() {
                true => Err(BuildError::Cancelled),
                false => Ok(()),
            }
        };

        let mut ready = Vec::with_capacity(total);
        let mut problems = Vec::new();
        let mut taken = HashMap::new();
        for (done, style) in styles.iter().enumerate() {
            start(Stage::Instance, done)?;
            let made = style.font(&font)?;
            let name = style_name(&made);
            let from = CompileRequest {
                master: master_file(&font, &made),
                ..request.compile.clone()
            };
            let Some(stem) = file_stem(&made, profile) else {
                problems.push(no_file_name(&name));
                continue;
            };
            // Windows and macOS do not tell `a.ttf` from `A.ttf`.
            if let Some(other) = taken.insert(stem.to_lowercase(), name.clone()) {
                problems.push(same_file_name(&other, &name, &stem));
                continue;
            }
            for extension in extensions(profile) {
                let file = format!("{stem}.{extension}");
                self.sink.check(&file, request.overwrite)?;
            }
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
                    stem,
                    request: from,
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

        let mut files = Vec::new();
        for (done, font) in ready.into_iter().enumerate() {
            let Prepared {
                style,
                stem,
                request: from,
                ttf,
                otf,
            } = font;
            let mut output = |extension, bytes: Vec<u8>| {
                let name = format!("{stem}.{extension}");
                files.push((report::output(&name, &style, &bytes), bytes));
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
                    output(TTF, ttf);
                }
                output(WOFF2, woff2);
                continue;
            }
            output(TTF, ttf);
            if let Some(otf) = otf {
                start(Stage::Compile, done)?;
                output(OTF, self.compiler.compile_otf(&otf, &from)?);
            }
        }

        start(Stage::Write, 0)?;
        for (output, bytes) in &files {
            self.sink.write(&output.name, bytes, request.overwrite)?;
        }
        let hinting = request.hint.as_ref();
        let report = BuildReport {
            revision: request.revision,
            profile,
            hinting: hinting.map(|options| report::hinting(self.hinter.version(), options)),
            shared_features: request.compile.shared_features.is_some(),
            compiler: self.compiler.version(),
            findings,
            outputs: files.into_iter().map(|(output, _)| output).collect(),
            timings: timer.finish(),
        };
        let json = serde_json::to_vec_pretty(&report)
            .map_err(|e| PortError::new("E_SAVE_FAILED", format!("{REPORT_FILE}: {e}")))?;
        self.sink.write(REPORT_FILE, &json, request.overwrite)?;
        Ok(report)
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

const TTF: &str = "ttf";
const OTF: &str = "otf";
const WOFF2: &str = "woff2";

/// What a profile writes for each style.
fn extensions(profile: ExportProfile) -> &'static [&'static str] {
    match profile {
        ExportProfile::Desktop => &[TTF, OTF],
        ExportProfile::Web => &[WOFF2],
        ExportProfile::Variable => &[TTF, WOFF2],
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

fn no_file_name(style: &str) -> Finding {
    blocking(format!(
        "the style {style:?} has no name for its file. Set a family name or a PostScript name with ASCII letters."
    ))
}

fn same_file_name(a: &str, b: &str, stem: &str) -> Finding {
    blocking(format!(
        "the styles {a:?} and {b:?} would both be written as {stem:?}. Give them different style names or PostScript names."
    ))
}

fn blocking(message: String) -> Finding {
    Finding {
        check: "fileNames".into(),
        severity: Severity::Blocking,
        glyph: None,
        message,
        fix: None,
    }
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
