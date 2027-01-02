//! What to build: the request, the plan and its two states, and the styles a font gives
//! (M2 gate G4).

use std::marker::PhantomData;

use tf_commands::query::{ExportProfile, Finding, Severity};
use tf_model::{Font, Instance, SourceId};
use tf_ports::{CompileRequest, HintOptions};

use crate::BuildError;

/// What the user asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportRequest {
    pub profile: ExportProfile,
    /// Hints the TTFs of the desktop and web profiles. `None` leaves them unhinted.
    pub hint: Option<HintOptions>,
    /// Where feature code may include files from. The build sets `master` itself.
    pub compile: CompileRequest,
    /// Replaces files that exist, also the report of an earlier export.
    pub overwrite: bool,
    /// The revision of the document, for the report.
    pub revision: u32,
}

impl ExportRequest {
    /// A request without hinting or overwriting, for a font that was never saved.
    #[must_use]
    pub fn new(profile: ExportProfile) -> Self {
        Self {
            profile,
            hint: None,
            compile: CompileRequest::default(),
            overwrite: false,
            revision: 0,
        }
    }

    /// The plan to build `font` as it is now: later edits do not reach it.
    #[must_use]
    pub fn plan(self, font: &Font) -> ExportPlan<Draft> {
        ExportPlan {
            font: font.clone(),
            request: self,
            findings: Vec::new(),
            state: PhantomData,
        }
    }
}

/// The state of a plan that no check has seen.
#[derive(Clone, Copy, Debug)]
pub enum Draft {}

/// The state of a plan without blocking findings.
#[derive(Clone, Copy, Debug)]
pub enum Validated {}

/// A font and what to make of it.
#[derive(Clone, Debug)]
pub struct ExportPlan<S> {
    pub(crate) font: Font,
    pub(crate) request: ExportRequest,
    pub(crate) findings: Vec<Finding>,
    state: PhantomData<S>,
}

impl ExportPlan<Draft> {
    /// Runs the checks of the profile. Any blocking finding refuses the plan, and the error
    /// holds the others too.
    pub fn validate(self) -> Result<ExportPlan<Validated>, BuildError> {
        if self.request.profile == ExportProfile::Variable && self.request.hint.is_some() {
            return Err(BuildError::HintedVariable);
        }
        let findings = tf_qa::run(&self.font, self.request.profile);
        if findings.iter().any(|f| f.severity == Severity::Blocking) {
            return Err(BuildError::Preflight(findings));
        }
        Ok(ExportPlan {
            font: self.font,
            request: self.request,
            findings,
            state: PhantomData,
        })
    }
}

/// One font that the build makes, in one or more formats.
pub(crate) enum Style<'a> {
    /// The document as it is: a single source, or the variable font.
    Document,
    Instance(&'a Instance),
    /// The default layer of a source.
    Master(SourceId),
}

impl Style<'_> {
    pub(crate) fn font(&self, document: &Font) -> Result<Font, BuildError> {
        Ok(match self {
            Self::Document => document.clone(),
            Self::Instance(instance) => tf_interp::instance(document, instance)?,
            Self::Master(source) => tf_interp::master(document, *source)?,
        })
    }
}

/// The styles of `font`. A static profile makes the instances of a designspace or, without
/// any, its masters. A master in a layer of its own is never a style: it has only some glyphs.
pub(crate) fn styles(font: &Font, profile: ExportProfile) -> Vec<Style<'_>> {
    let designspace = match font.designspace() {
        Some(designspace) if profile != ExportProfile::Variable => designspace,
        _ => return vec![Style::Document],
    };
    if !designspace.instances.is_empty() {
        return designspace.instances.iter().map(Style::Instance).collect();
    }
    let is_default = |source, layer| {
        let first = font.source(source).and_then(|s| s.layers.first());
        first.is_some_and(|first| first.id == layer)
    };
    let mut sources: Vec<SourceId> = designspace
        .masters
        .iter()
        .filter(|m| m.layer.is_none_or(|layer| is_default(m.source, layer)))
        .map(|m| m.source)
        .collect();
    if sources.is_empty() {
        sources.push(font.default_source());
    }
    sources.into_iter().map(Style::Master).collect()
}
