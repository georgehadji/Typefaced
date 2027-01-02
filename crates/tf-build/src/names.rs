//! The file names of an export: `<PostScript name>.ttf`, or `<Family>[<axis tags>].ttf` for a
//! variable font.

use tf_model::{Font, FontInfo};

use crate::ExportProfile;

/// The file name of `font`, the font of one style, without its extension. `None` when the font
/// info has no name that a file can have.
pub(crate) fn file_stem(font: &Font, profile: ExportProfile) -> Option<String> {
    let info = &font.source(font.default_source())?.font_info;
    let family = either(info, "openTypeNamePreferredFamilyName", "familyName");
    let style = either(info, "openTypeNamePreferredSubfamilyName", "styleName");
    if profile != ExportProfile::Variable {
        // Without one, fontc makes the PostScript name from these two.
        let name = match info.string("postscriptFontName") {
            Some(name) => clean(name),
            None => clean(&format!("{family}-{style}")),
        };
        return (!name.is_empty()).then_some(name);
    }
    let family = clean(family);
    if family.is_empty() {
        return None;
    }
    // An upright and an italic family often go into one folder.
    let italic = if style.contains("Italic") {
        "-Italic"
    } else {
        ""
    };
    // An axis with one value is not in the font.
    let axes = font.designspace().into_iter().flat_map(|d| &d.axes);
    let mut tags: Vec<String> = axes
        .filter(|axis| axis.minimum != axis.maximum)
        .map(|axis| clean(&axis.tag))
        .collect();
    tags.sort();
    Some(format!("{family}{italic}[{}]", tags.join(",")))
}

fn either<'a>(info: &'a FontInfo, first: &str, second: &str) -> &'a str {
    let name = info.string(first).or_else(|| info.string(second));
    name.unwrap_or_default()
}

/// `text` without what a PostScript name or a Windows file name cannot have.
fn clean(text: &str) -> String {
    let refused = r#"[](){}<>/%\:*?"|"#;
    let keep = |c: &char| c.is_ascii_graphic() && !refused.contains(*c);
    text.chars().filter(keep).collect()
}
