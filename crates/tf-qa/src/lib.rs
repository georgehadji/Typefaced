//! Checks of a font before it is built (implementation plan §5.15, and the preflight of §5.13).
//!
//! [`run`] runs every [`Check`] of an [`ExportProfile`] on a [`Font`] and returns what they
//! find. A finding says what is wrong and what to do about it, and carries the command that
//! does it when there is one. [`export`] holds the rules that `tf-compile` applies to the files
//! it compiles as well.

mod designspace;
pub mod export;
mod glyphs;
mod names;
mod subject;

use tf_commands::query::{ExportProfile, Finding, Severity};
use tf_model::Font;

use subject::Subject;
pub use subject::project;

/// One check.
#[derive(Clone, Copy, Debug)]
pub struct Check {
    /// Stable id, e.g. `contours`.
    pub id: &'static str,
    /// The profiles that run it.
    pub profiles: &'static [ExportProfile],
    run: fn(&mut Subject),
}

const ALL: &[ExportProfile] = &[
    ExportProfile::Desktop,
    ExportProfile::Web,
    ExportProfile::Variable,
];

/// Every check, in the order they run.
pub const CHECKS: &[Check] = &[
    check("designspace", ALL, designspace::designspace),
    check("compatibility", ALL, designspace::compatibility),
    check(
        "features",
        &[ExportProfile::Variable],
        designspace::features,
    ),
    check("components", ALL, glyphs::components),
    check("numbers", ALL, glyphs::numbers),
    check("contours", ALL, glyphs::contours),
    check("codepoints", ALL, glyphs::codepoints),
    check("fileNames", ALL, names::file_names),
    check("glyphNames", ALL, names::glyph_names),
    check("characters", ALL, names::characters),
    check("space", ALL, glyphs::space),
    check("clipping", ALL, glyphs::clipping),
    check("notdef", ALL, glyphs::notdef),
];

const fn check(
    id: &'static str,
    profiles: &'static [ExportProfile],
    run: fn(&mut Subject),
) -> Check {
    Check { id, profiles, run }
}

/// What the checks of `profile` find in `font`: the findings that stop an export first, then
/// warnings, then the rest.
pub fn run(font: &Font, profile: ExportProfile) -> Vec<Finding> {
    let mut subject = Subject::new(font, profile);
    for check in CHECKS.iter().filter(|c| c.profiles.contains(&profile)) {
        subject.check = check.id;
        (check.run)(&mut subject);
    }
    let mut findings = subject.findings;
    findings.sort_by_key(|finding| match finding.severity {
        Severity::Blocking => 0,
        Severity::Warning => 1,
        Severity::Info => 2,
    });
    findings
}
