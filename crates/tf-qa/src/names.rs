//! Checks of names and texts: names that cannot be files, names that cannot go into a font, and
//! characters that XML cannot hold.

use std::collections::BTreeMap;

use tf_commands::command::{Command, GlyphRename};
use tf_commands::query::{ExportProfile, Severity};
use tf_model::{LibValue, Warning};

use crate::subject::{At, Subject, glyph_id};

/// The longest glyph name a font should have (Adobe Glyph List specification).
const MAX_NAME: usize = 63;

/// An export writes the font as a UFO first. norad names the file of each glyph and escapes
/// most Windows device names, but not all, and `tf-io` refuses the rest. Layer folders all start
/// with `glyphs`, so their names are always safe.
///
/// shortcut: 100 glyphs whose names differ only in characters that files cannot hold are not
/// found here; the save refuses them.
pub(crate) fn file_names(subject: &mut Subject) {
    let font = subject.font;
    for (_, glyph) in font.glyphs().iter() {
        let name = glyph.name.as_str();
        if is_unescaped_device(name) {
            let at = At {
                glyph: Some(name),
                ..At::default()
            };
            subject.report(
                Severity::Blocking,
                at,
                "Windows keeps this name for a device, so the glyph cannot be saved as a file",
                "Rename the glyph",
            );
        }
    }
}

/// Whether the file of this glyph gets a Windows device name (`tf_io::check_name`) that norad
/// does not know.
fn is_unescaped_device(name: &str) -> bool {
    // A capital letter gets a `_` behind it, which makes the name safe.
    let stem = name.split('.').next().unwrap_or(name);
    if stem.chars().any(char::is_uppercase) {
        return false;
    }
    let digit = |rest: &str| {
        let mut chars = rest.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) => Some(c),
            _ => None,
        }
    };
    let device = stem.trim_end().to_uppercase();
    let numbered = ["COM", "LPT"]
        .iter()
        .find_map(|port| device.strip_prefix(port).and_then(digit));
    match numbered {
        Some('1'..='9') => stem.ends_with(char::is_whitespace),
        Some(other) => matches!(other, '0' | '¹' | '²' | '³'),
        None => match device.as_str() {
            "CONIN$" | "CONOUT$" => true,
            "CON" | "PRN" | "AUX" | "NUL" => stem.ends_with(char::is_whitespace),
            _ => false,
        },
    }
}

/// Names as the font will have them: those of `public.postscriptNames`, without the characters
/// fontc removes when the font has that list.
pub(crate) fn glyph_names(subject: &mut Subject) {
    let font = subject.font;
    let lib = font.source(font.default_source()).map(|source| &source.lib);
    let wanted = lib.and_then(|lib| lib.get("com.github.googlei18n.ufo2ft.useProductionNames"));
    let listed = match lib.and_then(|lib| lib.get("public.postscriptNames")) {
        Some(LibValue::Dict(names)) if wanted != Some(&LibValue::Boolean(false)) => Some(names),
        _ => None,
    };
    let clean = |name: &str| -> String { name.chars().filter(|c| is_allowed(*c)).collect() };

    let mut names: Vec<&str> = subject.glyph_names().into_iter().collect();
    names.sort_unstable();
    let mut owners: BTreeMap<String, &str> = BTreeMap::new();
    for name in names {
        let production = listed.and_then(|names| names.get(name)?.as_str());
        let written = production.unwrap_or(name);
        let valid = written == ".notdef"
            || (written.len() <= MAX_NAME
                && written.chars().all(is_allowed)
                && written.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_'));
        let at = |command| At {
            glyph: Some(name),
            command,
            ..At::default()
        };
        if !valid {
            let better = clean(name);
            let free = font.glyphs().id_of(&better).is_none();
            let starts_well = better.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
            let rename = production.is_none() && free && starts_well && better.len() <= MAX_NAME;
            let id = font.glyphs().id_of(name).filter(|_| rename);
            let command = id.map(|id| {
                Command::GlyphRename(GlyphRename {
                    id: glyph_id(id),
                    name: better,
                })
            });
            let problem = format!(
                "its name in the font, {written:?}, is not valid: some programs will not accept it"
            );
            let fix = format!(
                "Use at most {MAX_NAME} of A-Z, a-z, 0-9, \".\" and \"_\", and start with a \
                 letter or \"_\""
            );
            subject.report(Severity::Warning, at(command), &problem, &fix);
        }
        // fontc adds a number to the second one; the conversion to OTF refuses it.
        if listed.is_none() {
            continue;
        }
        if let Some(owner) = owners.insert(clean(written), name) {
            let severity = match subject.profile {
                ExportProfile::Desktop => Severity::Blocking,
                ExportProfile::Web | ExportProfile::Variable => Severity::Warning,
            };
            let problem = format!("the glyph {owner:?} gets the same name in the font");
            let fix = "Give one of them another name in public.postscriptNames";
            subject.report(severity, at(None), &problem, fix);
        }
    }
}

/// What fontc keeps of a production name.
fn is_allowed(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '.' || c == '_'
}

pub(crate) fn characters(subject: &mut Subject) {
    for warning in subject.font.warnings() {
        if let Warning::ForbiddenCharacter { place, character } = warning {
            let problem = format!(
                "{place} holds the character U+{:04X}, which other programs may refuse to open",
                u32::from(character)
            );
            let fix = "Remove the character";
            subject.report(Severity::Warning, At::default(), &problem, fix);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_found_are_those_a_save_refuses() {
        let stems = [
            "con", "prn", "aux", "nul", "conin$", "conout$", "com0", "com1", "com9", "com10",
            "com", "lpt0", "lpt5", "com¹", "lpt³", "com⁴", "a", "_con", "comb", "CON", "Com0",
            "CONIN$", "con ", "com1 ", "aux  ", "clock$",
        ];
        let mut refused = 0;
        for stem in stems {
            for end in ["", ".alt", ". ", "."] {
                for start in ["", ".", "x."] {
                    let name = format!("{start}{stem}{end}");
                    let file = norad::user_name_to_file_name(&name, "", ".glif", |_| true);
                    let expected = tf_io::check_name(&file.to_string_lossy()).is_err();
                    assert_eq!(is_unescaped_device(&name), expected, "{name:?}: {file:?}");
                    refused += u32::from(expected);
                }
            }
        }
        assert!(refused >= 9 * 4, "{refused}");
    }

    #[test]
    fn a_layer_folder_is_never_refused() {
        for name in ["con", "com¹", "a. ", "background", "x:y", ".."] {
            let folder = norad::user_name_to_file_name(name, "glyphs.", "", |_| true);
            assert_eq!(
                tf_io::check_name(&folder.to_string_lossy()),
                Ok(()),
                "{name:?}"
            );
        }
    }
}
