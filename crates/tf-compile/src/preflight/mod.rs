//! Preflight: checks a source before fontc compiles it, for TTF and OTF alike.
//!
//! fontc 3.0.0 trusts its input. A very long chain of components overflows its stack, which
//! ends the process; numbers a font file cannot hold are changed without a word; and an
//! `include` in the feature code may name any file on the computer. Every rule runs, so the user
//! sees all problems at once, also those fontc reports itself, one at a time (a component loop,
//! an em size out of range).
//!
//! The rules for components and numbers are those of `tf-qa`, which a document is checked with
//! too. They and the include rule are pure functions of a [`Project`], which reads the files
//! once.
//!
//! What this does not cover:
//! - Files that change between the check and the compile.
//! - XML nested too deeply for norad. `tf-io` refuses it when it opens a font, so callers open
//!   the source through `tf-io` first.
//! - Numbers fontc works out from several masters or metrics (the differences stored in
//!   `gvar`, a default `winAscent`): each one in the source is checked, not their sums.

pub(crate) mod includes;
mod project;

use std::fmt;
use std::path::{Path, PathBuf};

use project::Project;
use tf_qa::export;

/// How many findings the text of a [`CompileError`](crate::CompileError) lists.
const LISTED: usize = 20;

/// One problem that would make fontc fail, or write another font than the source describes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// The UFO, feature file or designspace with the problem.
    pub source: PathBuf,
    /// The glyph with the problem, if it is in a glyph.
    pub glyph: Option<String>,
    /// What is wrong.
    pub problem: String,
    /// What the user can do about it.
    pub fix: String,
    /// Whether feature code includes a file from outside the folders it may read.
    pub outside_project: bool,
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: ", self.source.display())?;
        if let Some(glyph) = &self.glyph {
            write!(f, "glyph {glyph:?}: ")?;
        }
        write!(f, "{}. {}.", self.problem, self.fix)
    }
}

/// Runs every rule on the source at `path`. Feature files may come from the folder that holds
/// it and from `shared_features`. An empty result means that fontc may compile it.
pub(crate) fn check(path: &Path, shared_features: Option<&Path>) -> Vec<Finding> {
    let project = match Project::load(path, shared_features) {
        Ok(project) => project,
        Err(unreadable) => return unreadable,
    };
    let shared = export::components(&project.data)
        .into_iter()
        .chain(export::numbers(&project.data));
    let mut out: Vec<Finding> = shared.map(|found| project.finding(found)).collect();
    includes::check(&project.features, &mut out);
    out
}

/// The text of the error: the number of findings and the first of them, one per line.
pub(crate) fn summary(findings: &[Finding]) -> String {
    let problems = match findings.len() {
        1 => "1 problem".to_owned(),
        n => format!("{n} problems"),
    };
    let mut text = format!("the font has {problems} to fix before it can be exported");
    for finding in findings.iter().take(LISTED) {
        text.push_str(&format!("\n- {finding}"));
    }
    if findings.len() > LISTED {
        text.push_str(&format!("\n- and {} more", findings.len() - LISTED));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finding(glyph: Option<&str>) -> Finding {
        Finding {
            source: "a.ufo".into(),
            glyph: glyph.map(str::to_owned),
            problem: "the advance width is -50".into(),
            fix: "Set it to 0 or more".into(),
            outside_project: false,
        }
    }

    #[test]
    fn the_text_names_the_file_the_glyph_the_problem_and_the_fix() {
        assert_eq!(
            summary(&[finding(Some("A"))]),
            "the font has 1 problem to fix before it can be exported\n\
             - a.ufo: glyph \"A\": the advance width is -50. Set it to 0 or more."
        );
    }

    #[test]
    fn a_long_list_is_cut() {
        let text = summary(&vec![finding(None); 23]);

        assert_eq!(text.lines().count(), 1 + 20 + 1);
        assert!(text.starts_with("the font has 23 problems"), "{text}");
        assert!(text.ends_with("\n- and 3 more"), "{text}");
    }
}
