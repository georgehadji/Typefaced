//! Components: no loops, no deep nesting, no missing base glyphs and no outline that
//! multiplies without end.

use std::collections::HashSet;

use super::project::Project;
use super::{Finding, Rule};

/// The deepest nesting of components, as in the OTF outline reader
/// (`source::MAX_COMPONENT_DEPTH`).
const MAX_DEPTH: usize = 64;
/// The most points and components one glyph may expand to.
const MAX_POINTS: u64 = 1_000_000;

pub(super) struct Components;

impl Rule for Components {
    fn check(&self, project: &Project, out: &mut Vec<Finding>) {
        let measured = &project.components;
        let mut report = |glyph: usize, problem: String, fix: &str| {
            out.push(Finding {
                source: project.main_source(),
                glyph: project.glyphs.name(glyph).map(str::to_owned),
                problem,
                fix: fix.into(),
            });
        };
        for found in &measured.loops {
            let Some(&first) = found.nodes.first() else {
                continue;
            };
            let path = found.text(|g| project.glyphs.name(g).unwrap_or_default().to_owned());
            report(
                first,
                format!("its components lead back to the glyph itself ({path})"),
                "Remove one of these components",
            );
        }
        // Only the glyph that crosses a limit is named, not every glyph that uses it.
        for (glyph, extent) in measured.extents.iter().enumerate() {
            if !extent.looped && extent.depth == MAX_DEPTH + 1 {
                report(
                    glyph,
                    format!("its components are nested more than {MAX_DEPTH} deep"),
                    "Replace one of them with its outline",
                );
            }
        }
        for glyph in measured.first_over(MAX_POINTS) {
            report(
                glyph,
                format!("its components expand to more than {MAX_POINTS} points"),
                "Use fewer components, or simplify the glyphs they use",
            );
        }
        // fontc takes the glyph set from the default master alone.
        let lacking = match project.masters.len() {
            1 => "the font".to_owned(),
            _ => format!("the default master {}", project.main_source().display()),
        };
        for (master, name, glyph) in project.glyph_layers() {
            let mut missing = HashSet::new();
            for component in &glyph.components {
                let base = component.base.as_str();
                if project.glyphs.index(base).is_none() && missing.insert(base) {
                    out.push(master.finding(
                        Some(name),
                        format!("it uses the component {base:?}, but {lacking} has no such glyph"),
                        format!("Add the glyph {base:?}, or remove the component"),
                    ));
                }
            }
        }
    }
}
