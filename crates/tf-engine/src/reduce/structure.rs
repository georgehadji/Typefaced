//! Reducers of the glyph-structure family: `glyph.create`, `glyph.delete`,
//! `glyph.setWidth`, `glyph.rename`, `glyph.duplicate` and `glyph.setCodepoints`.

use std::collections::BTreeSet;
use std::sync::Arc;
use tf_commands::command::{
    GlyphCreate, GlyphDelete, GlyphDuplicate, GlyphRename, GlyphSetCodepoints, GlyphSetWidth,
};

use tf_commands::{CommandError, ErrorCode};
use tf_model::{Font, Glyph, GlyphId, GlyphLayer, LibValue, Name};

use super::{Event, Reduced, Touched};
use crate::document::DocState;
use crate::map;

/// The commands of this family that have a reducer (checked by the dispatch test).
#[cfg(test)]
pub(super) const IMPLEMENTED: &[tf_commands::CommandId] = &[
    tf_commands::CommandId::GlyphCreate,
    tf_commands::CommandId::GlyphDelete,
    tf_commands::CommandId::GlyphSetWidth,
    tf_commands::CommandId::GlyphRename,
    tf_commands::CommandId::GlyphDuplicate,
    tf_commands::CommandId::GlyphSetCodepoints,
];

/// Source lib keys that list glyph names (`glyph.rename` updates them).
const GLYPH_ORDER_KEY: &str = "public.glyphOrder";
const POSTSCRIPT_NAMES_KEY: &str = "public.postscriptNames";

/// `glyph.create`: a glyph with the name, code points and width in the default layer of
/// every source (for the default source, the font's default layer).
pub(super) fn create(state: &DocState, p: &GlyphCreate) -> Result<Reduced, CommandError> {
    let name = map::name(&p.name)?;
    let width = map::units("width", p.width)?;
    let codepoints = codepoints(&p.codepoints)?;
    let font = &state.font;
    check_codepoints_free(font, &codepoints, None)?;
    let layer = Arc::new(GlyphLayer {
        width,
        codepoints: codepoints.into_iter().collect(),
        ..GlyphLayer::default()
    });
    let mut glyph = Glyph::new(name.clone());
    for (id, source) in font.sources() {
        // A source always has a layer; its first is its default. The font's default layer
        // (where code points are read) may be another layer of the default source.
        let default = if id == font.default_source() {
            Some(font.default_layer())
        } else {
            source.layers.first().map(|l| l.id)
        };
        if let Some(default) = default {
            glyph.layers.insert(default, Arc::clone(&layer));
        }
    }
    let mut next = font.clone();
    next.reserve_glyph_slots(state.glyph_slots)
        .map_err(map::model_error)?;
    let id = next
        .insert_glyph(Arc::new(glyph))
        .map_err(map::model_error)?;
    let mut reduced = Reduced::new(state, next, BTreeSet::from([Touched::Glyph(id)]));
    reduced.events.push(Event::GlyphCreated { id, name });
    Ok(reduced)
}

/// `E_CODEPOINT_IN_USE` when a glyph other than `except` has one of `codepoints` in any of
/// its layers.
fn check_codepoints_free(
    font: &Font,
    codepoints: &[char],
    except: Option<GlyphId>,
) -> Result<(), CommandError> {
    // ponytail: a scan of every glyph layer; a code-point index in `tf-model` if create or
    // setCodepoints ever shows up in a profile.
    for &c in codepoints {
        let owner = font
            .glyphs()
            .iter()
            .filter(|(id, _)| Some(*id) != except)
            .find(|(_, glyph)| glyph.layers.values().any(|l| l.codepoints.contains(&c)));
        if let Some((_, owner)) = owner {
            return Err(CommandError::new(
                ErrorCode::CodepointInUse,
                format!("U+{:04X} belongs to {}", u32::from(c), owner.name),
            ));
        }
    }
    Ok(())
}

fn codepoints(values: &[u32]) -> Result<Vec<char>, CommandError> {
    values.iter().map(|&c| map::codepoint(c)).collect()
}

/// The most component uses an `E_GLYPH_IN_USE` message names.
const MAX_LISTED_USES: usize = 10;

/// `glyph.delete`: deletes glyphs; refuses one that a glyph outside the set uses as a
/// component (`E_GLYPH_IN_USE`, naming every such use).
pub(super) fn delete(state: &DocState, p: &GlyphDelete) -> Result<Reduced, CommandError> {
    let font = &state.font;
    let ids: BTreeSet<GlyphId> = p.ids.iter().map(|&id| map::glyph_id(id)).collect();
    let mut names = BTreeSet::new();
    for &id in &ids {
        let glyph = font.glyph(id).ok_or_else(|| {
            CommandError::new(ErrorCode::GlyphNotFound, format!("no glyph {}", id.0))
        })?;
        names.insert(&glyph.name);
    }
    let uses: BTreeSet<(&Name, &Name)> = font
        .glyphs()
        .iter()
        .filter(|(id, _)| !ids.contains(id))
        .flat_map(|(_, user)| {
            user.layers
                .values()
                .flat_map(|layer| &layer.components)
                .filter(|component| names.contains(&component.base))
                .map(move |component| (&user.name, &component.base))
        })
        .collect();
    if !uses.is_empty() {
        let mut list: Vec<String> = uses
            .iter()
            .take(MAX_LISTED_USES)
            .map(|(user, base)| format!("{user} uses {base}"))
            .collect();
        if uses.len() > MAX_LISTED_USES {
            list.push(format!("and {} more", uses.len() - MAX_LISTED_USES));
        }
        return Err(CommandError::new(
            ErrorCode::GlyphInUse,
            format!("glyphs used as components: {}", list.join(", ")),
        ));
    }
    if ids.is_empty() {
        return Ok(Reduced::unchanged(state));
    }
    // `next` is a copy (a few pointers), dropped on error: the removals land together.
    let mut next = font.clone();
    ids.iter()
        .try_for_each(|&id| next.remove_glyph(id).map(drop))
        .map_err(map::model_error)?;
    Ok(Reduced::new(
        state,
        next,
        ids.into_iter().map(Touched::Glyph).collect(),
    ))
}

/// `glyph.setWidth`: the advance width of one glyph layer.
pub(super) fn set_width(state: &DocState, p: &GlyphSetWidth) -> Result<Reduced, CommandError> {
    let width = map::units("width", p.width)?;
    let (id, layer) = (map::glyph_id(p.id), map::layer_id(p.layer));
    let (glyph, data) = map::glyph_layer(&state.font, id, layer)?;
    if data.width == width {
        return Ok(Reduced::unchanged(state));
    }
    let data = GlyphLayer {
        width,
        ..(**data).clone()
    };
    super::write_layer(
        state,
        (id, glyph),
        layer,
        data,
        Touched::GlyphLayer(id, layer),
    )
}

/// `glyph.rename`: renames a glyph and every reference to it: components in every layer,
/// kerning pairs and group members in every source, and `public.glyphOrder` and
/// `public.postscriptNames` in each source's lib. `features.fea` is not rewritten (no
/// feature parser in M1, plan deviation 11): a source whose features name the glyph gets
/// a warning event.
pub(super) fn rename(state: &DocState, p: &GlyphRename) -> Result<Reduced, CommandError> {
    let id = map::glyph_id(p.id);
    let new = map::name(&p.name)?;
    let font = &state.font;
    let old = map::glyph(font, id)?.name.clone();
    if new == old {
        return Ok(Reduced::unchanged(state));
    }
    if font.glyphs().id_of(new.as_str()).is_some() {
        return Err(CommandError::new(
            ErrorCode::NameInUse,
            format!("a glyph is already named {new}"),
        ));
    }
    // A dangling reference to the new name would start to resolve to this glyph, or
    // collide with a renamed one (one glyph twice in a group, two pairs on one key).
    if let Some(user) = reference(font, &new) {
        return Err(CommandError::new(
            ErrorCode::NameInUse,
            format!("{new} is already referenced by {user}"),
        ));
    }
    let mut touched = BTreeSet::from([Touched::Glyph(id)]);
    let mut events = Vec::new();
    let mut next = font.clone();
    for (gid, glyph) in font.glyphs().iter() {
        let uses = |l: &Arc<GlyphLayer>| l.components.iter().any(|c| c.base == old);
        if gid != id && !glyph.layers.values().any(uses) {
            continue;
        }
        let mut edited = (**glyph).clone();
        if gid == id {
            edited.name = new.clone();
        }
        for (layer, data) in &mut edited.layers {
            if uses(data) {
                for component in &mut Arc::make_mut(data).components {
                    if component.base == old {
                        component.base = new.clone();
                    }
                }
                touched.insert(Touched::GlyphLayer(gid, *layer));
            }
        }
        next.replace_glyph(gid, Arc::new(edited))
            .map_err(map::model_error)?;
    }
    let swap = |n: &Name| if *n == old { new.clone() } else { n.clone() };
    for (sid, source) in font.sources() {
        let mut edited = (**source).clone();
        let mut changed = false;
        for ((left, right), value) in source.kerning.iter() {
            if *left == old || *right == old {
                edited.kerning.remove(&(left.clone(), right.clone()));
                edited.kerning.insert((swap(left), swap(right)), *value);
                touched.insert(Touched::KerningPair(sid, left.clone(), right.clone()));
                touched.insert(Touched::KerningPair(sid, swap(left), swap(right)));
                changed = true;
            }
        }
        for (group, members) in source.groups.iter() {
            if members.contains(&old) {
                edited
                    .groups
                    .insert(group.clone(), members.iter().map(swap).collect());
                touched.insert(Touched::Group(sid, group.clone()));
                changed = true;
            }
        }
        if let Some((lib, keys)) = rename_in_lib(&source.lib, old.as_str(), new.as_str()) {
            touched.extend(
                keys.into_iter()
                    .map(|k| Touched::SourceLib(sid, k.to_owned())),
            );
            edited.lib = Arc::new(lib);
            changed = true;
        }
        if mentions(&source.features, old.as_str()) {
            events.push(Event::Warning {
                message: format!(
                    "the features of source {} still name {old}: rename it there by hand",
                    sid.0
                ),
            });
        }
        if changed {
            next.replace_source(sid, Arc::new(edited))
                .map_err(map::model_error)?;
        }
    }
    let mut reduced = Reduced::new(state, next, touched);
    reduced.events = events;
    Ok(reduced)
}

/// Where `name` is used as a reference: a component base, a kerning side or a group
/// member; `None` when nowhere.
fn reference(font: &Font, name: &Name) -> Option<String> {
    if let Some((_, user)) = font.glyphs().iter().find(|(_, glyph)| {
        glyph
            .layers
            .values()
            .any(|l| l.components.iter().any(|c| c.base == *name))
    }) {
        return Some(format!("a component of {}", user.name));
    }
    for (sid, source) in font.sources() {
        if source.kerning.keys().any(|(l, r)| l == name || r == name) {
            return Some(format!("kerning of source {}", sid.0));
        }
        if let Some((group, _)) = source.groups.iter().find(|(_, m)| m.contains(name)) {
            return Some(format!("group {group} of source {}", sid.0));
        }
    }
    None
}

/// A source lib with `old` renamed in its glyph-name lists, and the keys that changed;
/// `None` when neither list names `old`.
fn rename_in_lib(
    lib: &tf_model::LibDict,
    old: &str,
    new: &str,
) -> Option<(tf_model::LibDict, Vec<&'static str>)> {
    let in_order = matches!(lib.get(GLYPH_ORDER_KEY), Some(LibValue::Array(order))
        if order.iter().any(|v| v.as_str() == Some(old)));
    let in_names = matches!(lib.get(POSTSCRIPT_NAMES_KEY), Some(LibValue::Dict(names))
        if names.contains_key(old));
    if !in_order && !in_names {
        return None;
    }
    let mut lib = lib.clone();
    let mut changed = Vec::new();
    if let Some(LibValue::Array(order)) = lib.get_mut(GLYPH_ORDER_KEY)
        && order.iter().any(|v| v.as_str() == Some(old))
    {
        // `new` may already be listed (the order may name glyphs that do not exist): keep it
        // once, where it is.
        if order.iter().any(|v| v.as_str() == Some(new)) {
            order.retain(|v| v.as_str() != Some(old));
        } else {
            for v in order.iter_mut().filter(|v| v.as_str() == Some(old)) {
                *v = LibValue::String(new.to_owned());
            }
        }
        changed.push(GLYPH_ORDER_KEY);
    }
    if let Some(LibValue::Dict(names)) = lib.get_mut(POSTSCRIPT_NAMES_KEY)
        && names.contains_key(old)
    {
        // Same position, new key; an existing entry for `new` would be a stale duplicate.
        *names = std::mem::take(names)
            .into_iter()
            .filter(|(k, _)| k != new)
            .map(|(k, v)| {
                if k == old {
                    (new.to_owned(), v)
                } else {
                    (k, v)
                }
            })
            .collect();
        changed.push(POSTSCRIPT_NAMES_KEY);
    }
    Some((lib, changed))
}

/// Whether feature code names the glyph `name` as a whole token.
fn mentions(text: &str, name: &str) -> bool {
    let is_name_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    text.match_indices(name).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + name.len()..].chars().next();
        !before.is_some_and(is_name_char) && !after.is_some_and(is_name_char)
    })
}

/// `glyph.duplicate`: copies a glyph, with every layer, under a new name. The copy has no
/// code points: they stay with the original.
pub(super) fn duplicate(state: &DocState, p: &GlyphDuplicate) -> Result<Reduced, CommandError> {
    let name = map::name(&p.name)?;
    let font = &state.font;
    let mut copy = (**map::glyph(font, map::glyph_id(p.id))?).clone();
    copy.name = name.clone();
    for layer in copy.layers.values_mut() {
        if !layer.codepoints.is_empty() {
            Arc::make_mut(layer).codepoints.clear();
        }
    }
    let mut next = font.clone();
    next.reserve_glyph_slots(state.glyph_slots)
        .map_err(map::model_error)?;
    let id = next
        .insert_glyph(Arc::new(copy))
        .map_err(map::model_error)?;
    let mut reduced = Reduced::new(state, next, BTreeSet::from([Touched::Glyph(id)]));
    reduced.events.push(Event::GlyphCreated { id, name });
    Ok(reduced)
}

/// `glyph.setCodepoints`: the glyph's code points, written to every layer of the glyph
/// (code points are per layer in UFO). A code point another glyph has is refused.
pub(super) fn set_codepoints(
    state: &DocState,
    p: &GlyphSetCodepoints,
) -> Result<Reduced, CommandError> {
    let id = map::glyph_id(p.id);
    let codepoints = codepoints(&p.codepoints)?;
    let font = &state.font;
    let glyph = map::glyph(font, id)?;
    check_codepoints_free(font, &codepoints, Some(id))?;
    let mut edited = (**glyph).clone();
    let mut changed = false;
    for layer in edited.layers.values_mut() {
        if layer.codepoints.as_slice() != codepoints.as_slice() {
            Arc::make_mut(layer).codepoints = codepoints.iter().copied().collect();
            changed = true;
        }
    }
    if !changed {
        return Ok(Reduced::unchanged(state));
    }
    let mut next = font.clone();
    next.replace_glyph(id, Arc::new(edited))
        .map_err(map::model_error)?;
    Ok(Reduced::new(
        state,
        next,
        BTreeSet::from([Touched::Glyph(id)]),
    ))
}

/// Generators of this family's commands for the history property tests.
#[cfg(test)]
pub(crate) mod testing {
    use proptest::strategy::BoxedStrategy;
    use tf_commands::Command;
    use tf_commands::command::{
        self as dto, GlyphCreate, GlyphDelete, GlyphDuplicate, GlyphRename, GlyphSetCodepoints,
        GlyphSetWidth,
    };
    use tf_model::Font;

    use crate::reduce::testing::{CommandGen, Pick, family, live_glyph, live_layer};

    pub fn commands() -> BoxedStrategy<CommandGen> {
        family(&[
            create,
            delete,
            set_width,
            set_first_width,
            rename,
            duplicate,
            set_codepoints,
        ])
    }

    /// A name no generated glyph has yet: built from the slot count and the picked value.
    fn fresh(font: &Font, pick: &Pick, prefix: &str) -> String {
        format!("{prefix}.{}.{}", font.glyphs().slot_count(), pick.value)
    }

    /// Renames a live glyph; fails when the new name is referenced (rarely).
    fn rename(font: &Font, pick: &Pick) -> Command {
        Command::GlyphRename(GlyphRename {
            id: dto::GlyphId(live_glyph(font, &pick.a).0),
            name: fresh(font, pick, "renamed"),
        })
    }

    fn duplicate(font: &Font, pick: &Pick) -> Command {
        Command::GlyphDuplicate(GlyphDuplicate {
            id: dto::GlyphId(live_glyph(font, &pick.a).0),
            name: fresh(font, pick, "copy"),
        })
    }

    /// One private-use code point, or none every fourth time.
    fn set_codepoints(font: &Font, pick: &Pick) -> Command {
        Command::GlyphSetCodepoints(GlyphSetCodepoints {
            id: dto::GlyphId(live_glyph(font, &pick.a).0),
            codepoints: if pick.value % 4 == 0 {
                Vec::new()
            } else {
                vec![0xF000 + u32::from(pick.value.unsigned_abs() % 0x100)]
            },
        })
    }

    /// A fresh name (longer than any generated one); a private-use code point every third
    /// time.
    fn create(font: &Font, pick: &Pick) -> Command {
        let slot = u32::try_from(font.glyphs().slot_count()).unwrap_or(u32::MAX);
        Command::GlyphCreate(GlyphCreate {
            name: format!("new.glyph.{slot}"),
            codepoints: if pick.value % 3 == 0 {
                vec![0xE000 + slot % 0x1000]
            } else {
                Vec::new()
            },
            width: f64::from(pick.value),
        })
    }

    /// Deletes one live glyph; fails when another glyph uses it as a component.
    fn delete(font: &Font, pick: &Pick) -> Command {
        Command::GlyphDelete(GlyphDelete {
            ids: vec![dto::GlyphId(live_glyph(font, &pick.a).0)],
        })
    }

    /// Sets the width of one layer of a live glyph.
    fn set_width(font: &Font, pick: &Pick) -> Command {
        let id = live_glyph(font, &pick.a);
        Command::GlyphSetWidth(GlyphSetWidth {
            id: dto::GlyphId(id.0),
            layer: dto::LayerId(live_layer(font, id, &pick.b).0),
            width: f64::from(pick.value),
        })
    }

    /// Sets the width of the first layer of the first live glyph: repeated, it exercises
    /// coalescing (same key).
    fn set_first_width(font: &Font, pick: &Pick) -> Command {
        let (id, glyph) = font
            .glyphs()
            .iter()
            .next()
            .map_or((0, None), |(id, g)| (id.0, Some(g)));
        let layer = glyph
            .and_then(|g| g.layers.keys().next())
            .map_or(0, |l| l.0);
        Command::GlyphSetWidth(GlyphSetWidth {
            id: dto::GlyphId(id),
            layer: dto::LayerId(layer),
            width: f64::from(pick.value),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use tf_commands::command::{GlyphId, LayerId};
    use tf_model::{GlyphId as Gid, LayerId as Lid};

    use super::*;
    use crate::Revision;
    use crate::reduce::fixture::{self, name};
    use crate::reduce::{Event, Touched};

    fn state() -> DocState {
        DocState::new(fixture::font(), Revision(7))
    }

    fn create_cmd(glyph: &str, codepoints: &[u32], width: f64) -> GlyphCreate {
        GlyphCreate {
            name: glyph.into(),
            codepoints: codepoints.to_vec(),
            width,
        }
    }

    fn code(result: Result<Reduced, CommandError>) -> ErrorCode {
        result.unwrap_err().code
    }

    #[test]
    fn create_uses_the_font_default_layer_in_the_default_source() {
        let mut font = fixture::font();
        font.set_default_layer(Lid(1)).unwrap();
        let state = DocState::new(font, Revision(0));
        let reduced = create(&state, &create_cmd("B", &[0x42], 0.0)).unwrap();
        let font = &reduced.state.font;
        let id = font.glyphs().id_of("B").unwrap();
        let layers: Vec<Lid> = font.glyph(id).unwrap().layers.keys().copied().collect();
        assert_eq!(layers, [Lid(1), Lid(2)]);
        assert_eq!(font.codepoints(id), ['B']);
    }

    #[test]
    fn create_skips_ids_that_an_earlier_state_handed_out() {
        let mut state = state();
        state.glyph_slots = 9;
        let reduced = create(&state, &create_cmd("B", &[], 0.0)).unwrap();
        assert_eq!(reduced.state.font.glyphs().id_of("B"), Some(Gid(9)));
        assert_eq!(reduced.state.glyph_slots, 10);
    }

    #[test]
    fn delete_names_at_most_ten_uses() {
        let mut font = fixture::font();
        let template = (**font.glyph(Gid(2)).unwrap()).clone();
        for i in 0..12 {
            let mut user = template.clone();
            user.name = name(&format!("user{i:02}"));
            for layer in user.layers.values_mut() {
                std::sync::Arc::make_mut(layer).codepoints.clear();
            }
            font.insert_glyph(std::sync::Arc::new(user)).unwrap();
        }
        let state = DocState::new(font, Revision(0));
        let p = GlyphDelete {
            ids: vec![GlyphId(1)],
        };
        let error = delete(&state, &p).unwrap_err();
        assert!(
            error.message.ends_with("user08 uses acute, and 3 more"),
            "{}",
            error.message
        );
    }

    #[test]
    fn create_adds_the_glyph_to_the_default_layer_of_every_source() {
        let state = state();
        let reduced = create(&state, &create_cmd("B", &[0x42, 0x62], 550.0)).unwrap();
        let font = &reduced.state.font;
        let id = font.glyphs().id_of("B").unwrap();
        assert_eq!(id, Gid(4));
        let glyph = font.glyph(id).unwrap();
        assert_eq!(
            glyph.layers.keys().copied().collect::<Vec<_>>(),
            [Lid(0), Lid(2)]
        );
        for layer in glyph.layers.values() {
            assert_eq!(layer.width, 550.0);
            assert_eq!(layer.codepoints.as_slice(), ['B', 'b']);
        }
        assert_eq!(reduced.state.revision, Revision(8));
        assert_eq!(reduced.touched, BTreeSet::from([Touched::Glyph(id)]));
        assert_eq!(
            reduced.events,
            [Event::GlyphCreated {
                id,
                name: name("B")
            }]
        );
        // The input is untouched.
        assert!(state.font.glyphs().id_of("B").is_none());
    }

    #[test]
    fn create_refuses_bad_names_widths_and_code_points() {
        let state = state();
        assert_eq!(
            code(create(&state, &create_cmd("A", &[], 0.0))),
            ErrorCode::NameInUse
        );
        assert_eq!(
            code(create(&state, &create_cmd("", &[], 0.0))),
            ErrorCode::InvalidName
        );
        for character in fixture::FORBIDDEN {
            let bad = format!("B{character}");
            assert_eq!(
                code(create(&state, &create_cmd(&bad, &[], 0.0))),
                ErrorCode::InvalidName
            );
        }
        assert_eq!(
            code(create(&state, &create_cmd("B", &[], f64::NAN))),
            ErrorCode::InvalidField
        );
        assert_eq!(
            code(create(&state, &create_cmd("B", &[0xD800], 0.0))),
            ErrorCode::InvalidField
        );
        assert_eq!(
            code(create(&state, &create_cmd("B", &[0x42, 0x42], 0.0))),
            ErrorCode::InvalidField
        );
        // `A` has U+0041; `Aacute` has U+00C1 (in layers 0 and 2).
        let in_use = create(&state, &create_cmd("B", &[0x42, 0xC1], 0.0)).unwrap_err();
        assert_eq!(in_use.code, ErrorCode::CodepointInUse);
        assert!(in_use.message.contains("U+00C1") && in_use.message.contains("Aacute"));
    }

    #[test]
    fn delete_leaves_tombstones() {
        let state = state();
        let p = GlyphDelete {
            ids: vec![GlyphId(3), GlyphId(3)],
        };
        let reduced = delete(&state, &p).unwrap();
        assert!(reduced.state.font.glyph(Gid(3)).is_none());
        assert_eq!(reduced.state.font.glyphs().slot_count(), 4);
        assert_eq!(reduced.touched, BTreeSet::from([Touched::Glyph(Gid(3))]));
        assert_eq!(reduced.state.revision, Revision(8));

        // A base glyph goes together with every glyph that uses it.
        let p = GlyphDelete {
            ids: vec![GlyphId(2), GlyphId(0), GlyphId(1)],
        };
        let reduced = delete(&state, &p).unwrap();
        assert_eq!(reduced.state.font.glyphs().len(), 1);
        assert_eq!(reduced.touched.len(), 3);

        // Nothing to delete: nothing changes.
        let reduced = delete(&state, &GlyphDelete { ids: vec![] }).unwrap();
        assert!(reduced.touched.is_empty());
        assert_eq!(reduced.state.revision, Revision(7));
    }

    #[test]
    fn delete_refuses_unknown_glyphs_and_glyphs_in_use() {
        let state = state();
        let unknown = GlyphDelete {
            ids: vec![GlyphId(3), GlyphId(9)],
        };
        assert_eq!(code(delete(&state, &unknown)), ErrorCode::GlyphNotFound);

        let in_use = delete(
            &state,
            &GlyphDelete {
                ids: vec![GlyphId(1), GlyphId(0)],
            },
        )
        .unwrap_err();
        assert_eq!(in_use.code, ErrorCode::GlyphInUse);
        // Every use, in name order, once.
        assert!(
            in_use.message.ends_with("Aacute uses A, Aacute uses acute"),
            "{}",
            in_use.message
        );
    }

    #[test]
    fn set_width_changes_one_layer() {
        let state = state();
        let p = GlyphSetWidth {
            id: GlyphId(0),
            layer: LayerId(2),
            width: 700.0,
        };
        let reduced = set_width(&state, &p).unwrap();
        let glyph = reduced.state.font.glyph(Gid(0)).unwrap();
        assert_eq!(glyph.layers[&Lid(2)].width, 700.0);
        assert_eq!(glyph.layers[&Lid(0)].width, 600.0);
        assert_eq!(
            reduced.touched,
            BTreeSet::from([Touched::GlyphLayer(Gid(0), Lid(2))])
        );

        // The same width: nothing changes.
        let same = GlyphSetWidth { width: 640.0, ..p };
        assert!(set_width(&state, &same).unwrap().touched.is_empty());
    }

    /// The fixture with references to `A` in both sources: kerning, a kerning group, the
    /// glyph-name lists of source 0's lib, and feature code.
    fn referenced_font() -> Font {
        use tf_model::LibDict;
        let mut font = fixture::font();
        fixture::edit_source(&mut font, 0, |s| {
            s.kerning.insert((name("A"), name("acute")), -10.0);
            s.kerning.insert((name("space"), name("acute")), 5.0);
            s.groups
                .insert(name("public.kern1.A"), vec![name("A"), name("Aacute")]);
            let mut lib = LibDict::new();
            lib.insert(
                GLYPH_ORDER_KEY.into(),
                LibValue::Array(
                    ["space", "A", "acute"]
                        .map(|n| LibValue::String(n.into()))
                        .to_vec(),
                ),
            );
            let mut ps = LibDict::new();
            ps.insert("A".into(), LibValue::String("A".into()));
            ps.insert("acute".into(), LibValue::String("acutecomb".into()));
            lib.insert(POSTSCRIPT_NAMES_KEY.into(), LibValue::Dict(ps));
            s.lib = Arc::new(lib);
            s.features = Arc::from("feature ccmp { sub A acute by Aacute; } ccmp;");
        });
        fixture::edit_source(&mut font, 1, |s| {
            s.kerning.insert((name("A"), name("A")), -5.0);
            s.features = Arc::from("# Aacute only");
        });
        font
    }

    fn rename_cmd(id: u32, glyph: &str) -> GlyphRename {
        GlyphRename {
            id: GlyphId(id),
            name: glyph.into(),
        }
    }

    #[test]
    fn rename_updates_every_reference() {
        use tf_model::SourceId as Sid;
        let state = DocState::new(referenced_font(), Revision(1));
        let reduced = rename(&state, &rename_cmd(0, "Alpha")).unwrap();
        let font = &reduced.state.font;
        assert_eq!(font.glyph(Gid(0)).unwrap().name.as_str(), "Alpha");
        assert_eq!(font.glyphs().id_of("A"), None);
        let bases = |layer| -> Vec<String> {
            font.glyph(Gid(2)).unwrap().layers[&Lid(layer)]
                .components
                .iter()
                .map(|c| c.base.to_string())
                .collect()
        };
        assert_eq!(bases(0), ["Alpha", "acute"]);
        assert_eq!(bases(2), ["Alpha"]);

        let s0 = font.source(Sid(0)).unwrap();
        let pairs: Vec<(String, String)> = s0
            .kerning
            .keys()
            .map(|(l, r)| (l.to_string(), r.to_string()))
            .collect();
        assert_eq!(
            pairs,
            [
                ("Alpha".into(), "acute".into()),
                ("space".into(), "acute".into())
            ]
        );
        assert_eq!(
            s0.groups[&name("public.kern1.A")],
            [name("Alpha"), name("Aacute")]
        );
        assert_eq!(
            s0.lib[GLYPH_ORDER_KEY],
            LibValue::Array(
                ["space", "Alpha", "acute"]
                    .map(|n| LibValue::String(n.into()))
                    .to_vec()
            )
        );
        let LibValue::Dict(ps) = &s0.lib[POSTSCRIPT_NAMES_KEY] else {
            panic!("postscriptNames is a dict")
        };
        assert_eq!(ps.keys().collect::<Vec<_>>(), ["Alpha", "acute"]);
        let s1 = font.source(Sid(1)).unwrap();
        assert!(s1.kerning.contains_key(&(name("Alpha"), name("Alpha"))));

        assert_eq!(
            reduced.touched,
            BTreeSet::from([
                Touched::Glyph(Gid(0)),
                Touched::GlyphLayer(Gid(2), Lid(0)),
                Touched::GlyphLayer(Gid(2), Lid(2)),
                Touched::KerningPair(Sid(0), name("A"), name("acute")),
                Touched::KerningPair(Sid(0), name("Alpha"), name("acute")),
                Touched::KerningPair(Sid(1), name("A"), name("A")),
                Touched::KerningPair(Sid(1), name("Alpha"), name("Alpha")),
                Touched::Group(Sid(0), name("public.kern1.A")),
                Touched::SourceLib(Sid(0), GLYPH_ORDER_KEY.into()),
                Touched::SourceLib(Sid(0), POSTSCRIPT_NAMES_KEY.into()),
            ])
        );
        // Source 0's features name `A`; source 1's only name `Aacute`.
        assert_eq!(reduced.events.len(), 1);
        assert!(
            matches!(&reduced.events[0], Event::Warning { message } if message.contains("source 0")),
            "{:?}",
            reduced.events
        );
        assert_eq!(
            &*font.source(Sid(0)).unwrap().features,
            &*state.font.source(Sid(0)).unwrap().features
        );
    }

    #[test]
    fn rename_refuses_taken_referenced_and_bad_names() {
        let mut font = referenced_font();
        // `B` has no glyph, but kerning names it.
        fixture::edit_source(&mut font, 1, |s| {
            s.kerning.insert((name("B"), name("A")), 1.0);
        });
        let state = DocState::new(font, Revision(0));
        assert_eq!(
            code(rename(&state, &rename_cmd(9, "Z"))),
            ErrorCode::GlyphNotFound
        );
        assert_eq!(
            code(rename(&state, &rename_cmd(0, "acute"))),
            ErrorCode::NameInUse
        );
        assert_eq!(
            code(rename(&state, &rename_cmd(0, ""))),
            ErrorCode::InvalidName
        );
        assert_eq!(
            code(rename(&state, &rename_cmd(0, "C\u{fffe}"))),
            ErrorCode::InvalidName
        );
        let referenced = rename(&state, &rename_cmd(1, "B")).unwrap_err();
        assert_eq!(referenced.code, ErrorCode::NameInUse);
        assert!(
            referenced.message.contains("kerning of source 1"),
            "{referenced}"
        );
        // The same name: nothing changes.
        assert!(
            rename(&state, &rename_cmd(0, "A"))
                .unwrap()
                .touched
                .is_empty()
        );
    }

    #[test]
    fn rename_finds_references_in_components_and_groups() {
        let font = referenced_font();
        assert_eq!(
            reference(&font, &name("acute")).as_deref(),
            Some("a component of Aacute")
        );
        assert_eq!(
            reference(&font, &name("Aacute")).as_deref(),
            Some("group public.kern1.A of source 0")
        );
        assert_eq!(
            reference(&font, &name("space")).as_deref(),
            Some("kerning of source 0")
        );
        assert_eq!(reference(&font, &name("nothing")), None);
    }

    #[test]
    fn rename_keeps_one_entry_in_glyph_name_lists() {
        use tf_model::LibDict;
        let mut lib = LibDict::new();
        lib.insert(
            GLYPH_ORDER_KEY.into(),
            LibValue::Array(["A", "B"].map(|n| LibValue::String(n.into())).to_vec()),
        );
        let mut ps = LibDict::new();
        ps.insert("B".into(), LibValue::String("old".into()));
        ps.insert("A".into(), LibValue::String("a".into()));
        lib.insert(POSTSCRIPT_NAMES_KEY.into(), LibValue::Dict(ps));
        let (renamed, keys) = rename_in_lib(&lib, "A", "B").unwrap();
        assert_eq!(keys, [GLYPH_ORDER_KEY, POSTSCRIPT_NAMES_KEY]);
        assert_eq!(
            renamed[GLYPH_ORDER_KEY],
            LibValue::Array(vec![LibValue::String("B".into())])
        );
        let LibValue::Dict(ps) = &renamed[POSTSCRIPT_NAMES_KEY] else {
            panic!("postscriptNames is a dict")
        };
        assert_eq!(ps.len(), 1);
        assert_eq!(ps["B"], LibValue::String("a".into()));
        assert!(rename_in_lib(&lib, "C", "D").is_none());
        // Lists of another type are left alone.
        let mut odd = LibDict::new();
        odd.insert(GLYPH_ORDER_KEY.into(), LibValue::String("A".into()));
        assert!(rename_in_lib(&odd, "A", "B").is_none());
    }

    #[test]
    fn features_mention_whole_glyph_names_only() {
        assert!(mentions("sub A by B;", "A"));
        assert!(mentions("[A]", "A"));
        assert!(mentions("A", "A"));
        assert!(mentions("sub \\A by B;", "A"));
        assert!(!mentions("sub Aacute by B;", "A"));
        assert!(!mentions("sub B.A by B;", "A"));
        assert!(!mentions("sub A_b by B;", "A"));
        assert!(!mentions("", "A"));
    }

    #[test]
    fn duplicate_copies_every_layer_without_code_points() {
        let state = state();
        let p = GlyphDuplicate {
            id: GlyphId(2),
            name: "Aacute.alt".into(),
        };
        let reduced = duplicate(&state, &p).unwrap();
        let font = &reduced.state.font;
        let (original, copy) = (font.glyph(Gid(2)).unwrap(), font.glyph(Gid(4)).unwrap());
        assert_eq!(copy.name.as_str(), "Aacute.alt");
        assert_eq!(copy.layers.len(), 2);
        for (layer, data) in &copy.layers {
            assert!(data.codepoints.is_empty());
            assert_eq!(data.components, original.layers[layer].components);
        }
        assert_eq!(font.codepoints(Gid(2)), ['Á']);
        assert_eq!(reduced.touched, BTreeSet::from([Touched::Glyph(Gid(4))]));
        assert_eq!(
            reduced.events,
            [Event::GlyphCreated {
                id: Gid(4),
                name: name("Aacute.alt")
            }]
        );

        let taken = GlyphDuplicate {
            id: GlyphId(2),
            name: "A".into(),
        };
        assert_eq!(code(duplicate(&state, &taken)), ErrorCode::NameInUse);
        let unknown = GlyphDuplicate {
            id: GlyphId(9),
            name: "Z".into(),
        };
        assert_eq!(code(duplicate(&state, &unknown)), ErrorCode::GlyphNotFound);
        let bad = GlyphDuplicate {
            id: GlyphId(2),
            name: "Z\u{fffe}".into(),
        };
        assert_eq!(code(duplicate(&state, &bad)), ErrorCode::InvalidName);
    }

    fn codepoints_cmd(id: u32, codepoints: &[u32]) -> GlyphSetCodepoints {
        GlyphSetCodepoints {
            id: GlyphId(id),
            codepoints: codepoints.to_vec(),
        }
    }

    #[test]
    fn set_codepoints_writes_every_layer() {
        let state = state();
        let reduced = set_codepoints(&state, &codepoints_cmd(0, &[0x41, 0x61])).unwrap();
        let glyph = reduced.state.font.glyph(Gid(0)).unwrap();
        for layer in glyph.layers.values() {
            assert_eq!(layer.codepoints.as_slice(), ['A', 'a']);
        }
        assert_eq!(reduced.touched, BTreeSet::from([Touched::Glyph(Gid(0))]));

        // Its own code points again: nothing changes. Empty: all removed.
        assert!(
            set_codepoints(&state, &codepoints_cmd(2, &[0xC1]))
                .unwrap()
                .touched
                .is_empty()
        );
        let cleared = set_codepoints(&state, &codepoints_cmd(2, &[])).unwrap();
        assert!(cleared.state.font.codepoints(Gid(2)).is_empty());
    }

    #[test]
    fn set_codepoints_refuses_taken_and_bad_code_points() {
        let state = state();
        let taken = set_codepoints(&state, &codepoints_cmd(0, &[0xC1])).unwrap_err();
        assert_eq!(taken.code, ErrorCode::CodepointInUse);
        assert!(taken.message.contains("Aacute"));
        assert_eq!(
            code(set_codepoints(&state, &codepoints_cmd(0, &[0x42, 0x42]))),
            ErrorCode::InvalidField
        );
        assert_eq!(
            code(set_codepoints(&state, &codepoints_cmd(0, &[0xDFFF]))),
            ErrorCode::InvalidField
        );
        assert_eq!(
            code(set_codepoints(&state, &codepoints_cmd(9, &[]))),
            ErrorCode::GlyphNotFound
        );
    }

    #[test]
    fn set_width_refuses_unknown_targets_and_bad_widths() {
        let state = state();
        let p = |id, layer, width| GlyphSetWidth {
            id: GlyphId(id),
            layer: LayerId(layer),
            width,
        };
        assert_eq!(
            code(set_width(&state, &p(9, 0, 1.0))),
            ErrorCode::GlyphNotFound
        );
        // Layer 1 exists, but `A` has no glyph there; layer 5 does not exist.
        assert_eq!(
            code(set_width(&state, &p(0, 1, 1.0))),
            ErrorCode::LayerNotFound
        );
        assert_eq!(
            code(set_width(&state, &p(0, 5, 1.0))),
            ErrorCode::LayerNotFound
        );
        assert_eq!(
            code(set_width(&state, &p(0, 0, f64::INFINITY))),
            ErrorCode::InvalidField
        );
    }
}
