//! Components: no loops, no deep nesting, no missing base glyphs and no outline that
//! multiplies without end.

use std::collections::HashSet;

use super::{Problem, Project};

/// The deepest nesting of components, as in the OTF outline reader of `tf-compile`.
const MAX_DEPTH: usize = 64;
/// The most points and components one glyph may expand to.
const MAX_POINTS: u64 = 1_000_000;

/// The problems of the component graph, and the components without a base glyph.
pub fn components(project: &Project) -> Vec<Problem> {
    let mut out = Vec::new();
    let measured = &project.components;
    let main = project.default.unwrap_or(0);
    let mut report = |glyph: usize, problem: String, fix: &str| {
        out.push(Problem {
            master: main,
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
    let lacking = match project.masters.as_slice() {
        [_] => "the font".to_owned(),
        masters => {
            let label = masters.get(main).map(|m| m.label.as_str());
            format!("the default master {}", label.unwrap_or_default())
        }
    };
    for (master, name, glyph) in project.glyph_layers() {
        let mut missing = HashSet::new();
        for (base, _) in &glyph.components {
            if project.glyphs.index(base).is_none() && missing.insert(base) {
                out.push(Problem {
                    master,
                    glyph: Some(name.to_owned()),
                    problem: format!(
                        "it uses the component {base:?}, but {lacking} has no such glyph"
                    ),
                    fix: format!("Add the glyph {base:?}, or remove the component"),
                });
            }
        }
    }
    out
}
