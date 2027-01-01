//! The file names a save gives to glyphs that are new in a layer. norad chooses them and keeps
//! them private (gate G10), and some of its choices are names a load refuses ([`check_name`]):
//! it knows fewer Windows device names. It also panics when a hundred glyphs need the same
//! name. So a save works out each name first, and refuses the glyph before it writes anything.

use std::collections::{BTreeMap, HashSet};

use tf_model::{Font, LayerId, Name, Source};

use crate::limits::check_name;

/// The names norad tries for one glyph: the plain one, then `01` to `99` at its end.
const ATTEMPTS: u32 = 100;

/// Checks the name of every `.glif` file that a save of `source` adds to `shadow`, whose layers
/// are called `old_names`. The error names the glyph and asks for a rename.
pub(crate) fn check_new_files(
    font: &Font,
    source: &Source,
    old_names: &BTreeMap<LayerId, Name>,
    shadow: &norad::Font,
) -> Result<(), String> {
    for (index, layer) in source.layers.iter().enumerate() {
        // The first layer is always norad's default layer, whatever its name.
        let old = if index == 0 {
            Some(shadow.default_layer())
        } else {
            let name = old_names.get(&layer.id);
            name.and_then(|name| shadow.layers.get(name))
        };
        let (mut taken, mut new) = (HashSet::new(), Vec::new());
        for (_, glyph) in font.glyphs().iter() {
            if !glyph.layers.contains_key(&layer.id) {
                continue;
            }
            match old.and_then(|old| old.get_path(&glyph.name)) {
                Some(file) => {
                    taken.insert(file.to_string_lossy().to_lowercase());
                }
                None => new.push(&glyph.name),
            }
        }
        for name in new {
            let file = file_name(name, &taken)?;
            check_name(&file).map_err(|reason| {
                format!(
                    "glyph {:?}: its file would be {file:?}, which could not be opened again \
                     ({reason}); rename the glyph",
                    name.as_str()
                )
            })?;
            taken.insert(file.to_lowercase());
        }
    }
    Ok(())
}

/// The name norad gives to the file of glyph `name` when the lower-case names `taken` are in
/// use; an error where norad would panic.
fn file_name(name: &Name, taken: &HashSet<String>) -> Result<String, String> {
    let (mut attempts, mut first) = (0, String::new());
    let file = norad::user_name_to_file_name(name.as_str(), "", ".glif", |file| {
        attempts += 1;
        if attempts == 1 {
            file.clone_into(&mut first);
        }
        !taken.contains(file) || attempts == ATTEMPTS
    });
    let file = file.to_string_lossy().into_owned();
    if taken.contains(&file.to_lowercase()) {
        return Err(format!(
            "glyph {:?}: {ATTEMPTS} other glyphs already use the file name {first:?} with a \
             number; rename the glyph",
            name.as_str()
        ));
    }
    Ok(file)
}
