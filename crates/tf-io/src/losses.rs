//! What a save in another format leaves out of the file, as warnings for the user: one line for
//! each kind of thing, with names. Pure: the save itself goes on, and the source file keeps
//! everything.

use tf_model::{Designspace, Font};
use tf_ports::Format;

/// The most names in one line.
const MAX_NAMES: usize = 5;

/// What the file a save writes has a place for, beside the sources and their glyphs.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Target {
    pub format: Format,
    /// The axes, labels, variable fonts, instances and rules.
    pub designspace: bool,
}

/// What `font` holds and `target` does not.
pub(crate) fn losses(font: &Font, target: Target) -> Vec<String> {
    let mut lines = Vec::new();
    if let (false, Some(designspace)) = (target.designspace, font.designspace()) {
        lines.extend(of_designspace(designspace, target.format));
    }
    if target.format != Format::Typefaced {
        let files = font.project().files.keys().map(String::as_str);
        lines.extend(line(
            files,
            ["project file", "project files"],
            target.format,
        ));
    }
    lines
}

fn of_designspace(designspace: &Designspace, format: Format) -> Vec<String> {
    /// The name of a part that may have none.
    fn named(name: Option<&String>) -> &str {
        name.map_or("unnamed", String::as_str)
    }
    let axes = designspace.axes.iter().map(|axis| axis.name.as_str());
    let mappings = designspace.axis_mappings.iter().flat_map(|m| &m.mappings);
    // The layer of a sparse master stays in its UFO; its place on the axes does not.
    let sparse = designspace.masters.iter().filter(|m| m.layer.is_some());
    let instances = designspace.instances.iter();
    let instances = instances.map(|i| named(i.name.as_ref().or(i.stylename.as_ref())));
    let rules = designspace.rules.rules.iter();
    [
        line(axes, ["axis", "axes"], format),
        line(
            mappings.map(|mapping| named(mapping.description.as_ref())),
            ["axis mapping", "axis mappings"],
            format,
        ),
        line(
            sparse.map(|master| named(master.name.as_ref())),
            ["sparse master", "sparse masters"],
            format,
        ),
        line(
            designspace.location_labels.iter().map(|l| l.name.as_str()),
            ["location label", "location labels"],
            format,
        ),
        line(
            designspace.variable_fonts.iter().map(|f| f.name.as_str()),
            ["variable font", "variable fonts"],
            format,
        ),
        line(instances, ["instance", "instances"], format),
        line(
            rules.map(|rule| named(rule.name.as_ref())),
            ["substitution rule", "substitution rules"],
            format,
        ),
        line(
            designspace.lib.keys().map(String::as_str),
            ["designspace lib entry", "designspace lib entries"],
            format,
        ),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// One line for the things called `names`, whose kind is `one` or `many`; none without names.
pub(crate) fn line<'a>(
    names: impl Iterator<Item = &'a str>,
    [one, many]: [&str; 2],
    format: Format,
) -> Option<String> {
    let names: Vec<&str> = names.collect();
    let file = match format {
        Format::Ufo => "a .ufo",
        Format::Designspace => "a .designspace",
        Format::Typefaced => "this .typefaced package",
    };
    let (what, them) = match names.len() {
        0 => return None,
        1 => (format!("1 {one} is"), "it"),
        n => (format!("{n} {many} are"), "them"),
    };
    Some(format!(
        "{what} not saved, because {file} cannot hold {them}: {}",
        listed(&names)
    ))
}

/// The first [`MAX_NAMES`] names, and how many more there are.
pub(crate) fn listed<S: AsRef<str>>(names: &[S]) -> String {
    let shown: Vec<&str> = names.iter().take(MAX_NAMES).map(AsRef::as_ref).collect();
    let more = names.len() - shown.len();
    let shown = shown.join(", ");
    if more == 0 {
        shown
    } else {
        format!("{shown} and {more} more")
    }
}
