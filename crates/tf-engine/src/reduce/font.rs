//! Reducers of the font-data family (per source): `font.setInfo`, `font.setVerticalMetrics`,
//! `kerning.setPairs`, `kerning.removePairs`, `kerning.setGroup`, `features.setCode`,
//! `features.editCode`.
//! Each names a source; `null` means the default source.
//!
//! The checks follow what norad 0.19.2 refuses when it loads or saves a UFO, so a value
//! the engine accepts never makes a later save fail: the `fontinfo.plist` value types,
//! ranges and enumerations, and one kerning group per glyph and side. Two rules go further
//! than norad: no text holds a character that XML cannot, and the em size is above 0.

use std::collections::BTreeSet;
use std::sync::Arc;

use tf_commands::command::{
    self as dto, FeaturesEditCode, FeaturesSetCode, FontSetInfo, FontSetVerticalMetrics, InfoValue,
    KerningRemovePairs, KerningSetGroup, KerningSetPairs, KerningSide,
};
use tf_commands::registry::{FONT_INFO_KEYS, InfoValueType};
use tf_commands::{CommandError, ErrorCode};
use tf_model::{FontInfo, LibValue, Name, Source, SourceId, check_units_per_em, keys};

use super::{Reduced, Touched};
use crate::document::DocState;
use crate::map;

/// The commands of this family that have a reducer (checked by the dispatch test).
#[cfg(test)]
pub(super) const IMPLEMENTED: &[tf_commands::CommandId] = &[
    tf_commands::CommandId::FontSetInfo,
    tf_commands::CommandId::FontSetVerticalMetrics,
    tf_commands::CommandId::KerningSetPairs,
    tf_commands::CommandId::KerningRemovePairs,
    tf_commands::CommandId::KerningSetGroup,
    tf_commands::CommandId::FeaturesSetCode,
    tf_commands::CommandId::FeaturesEditCode,
];

/// Group name prefixes of the two kerning sides (UFO `groups.plist`).
const FIRST_PREFIX: &str = "public.kern1.";
const SECOND_PREFIX: &str = "public.kern2.";

/// Runs `edit` on a copy of the named source. Nothing touched: no change.
fn edit_source(
    state: &DocState,
    source: Option<dto::SourceId>,
    edit: impl FnOnce(SourceId, &mut Source, &mut BTreeSet<Touched>) -> Result<(), CommandError>,
) -> Result<Reduced, CommandError> {
    let (id, source) = map::source(&state.font, source)?;
    let mut edited = (**source).clone();
    let mut touched = BTreeSet::new();
    edit(id, &mut edited, &mut touched)?;
    if touched.is_empty() {
        return Ok(Reduced::unchanged(state));
    }
    let mut next = state.font.clone();
    next.replace_source(id, Arc::new(edited))
        .map_err(map::model_error)?;
    Ok(Reduced::new(state, next, touched))
}

fn invalid(message: String) -> CommandError {
    CommandError::new(ErrorCode::InvalidField, message)
}

/// Sets (`Some`) or removes (`None`) one `fontinfo.plist` key. A new key goes last; an
/// existing one keeps its place.
fn put(
    info: &mut FontInfo,
    source: SourceId,
    key: &str,
    value: Option<LibValue>,
    touched: &mut BTreeSet<Touched>,
) {
    let changed = match value {
        None => info.fields.shift_remove(key).is_some(),
        Some(value) if info.fields.get(key) != Some(&value) => {
            info.fields.insert(key.to_owned(), value);
            true
        }
        Some(_) => false,
    };
    if changed {
        touched.insert(Touched::FontInfo(source, key.to_owned()));
    }
}

/// `font.setInfo`: sets or removes `fontinfo.plist` keys. Only the keys of the registry
/// (`FONT_INFO_KEYS`) are accepted, with their value types; anything else fails with
/// `E_INVALID_FIELD`, so nothing set here is dropped on save.
pub(super) fn set_info(state: &DocState, p: &FontSetInfo) -> Result<Reduced, CommandError> {
    edit_source(state, p.source, |id, source, touched| {
        let mut info = (*source.font_info).clone();
        for field in &p.fields {
            let ty = FONT_INFO_KEYS
                .iter()
                .find(|(key, _)| *key == field.key)
                .map(|(_, ty)| *ty)
                .ok_or_else(|| {
                    invalid(format!(
                        "font.setInfo does not accept the key {}",
                        field.key
                    ))
                })?;
            let value = field
                .value
                .as_ref()
                .map(|v| info_value(&field.key, ty, v))
                .transpose()?;
            put(&mut info, id, &field.key, value, touched);
        }
        source.font_info = Arc::new(info);
        Ok(())
    })
}

/// `font.setVerticalMetrics`: ascender, descender, x-height and cap height; `null` leaves
/// a metric unchanged.
pub(super) fn set_vertical_metrics(
    state: &DocState,
    p: &FontSetVerticalMetrics,
) -> Result<Reduced, CommandError> {
    edit_source(state, p.source, |id, source, touched| {
        let mut info = (*source.font_info).clone();
        for (key, value) in [
            (keys::ASCENDER, p.ascender),
            (keys::DESCENDER, p.descender),
            (keys::X_HEIGHT, p.x_height),
            (keys::CAP_HEIGHT, p.cap_height),
        ] {
            if let Some(value) = value {
                let value = number(plist_number(key, value)?);
                put(&mut info, id, key, Some(value), touched);
            }
        }
        source.font_info = Arc::new(info);
        Ok(())
    })
}

/// Below 2^53 every whole `f64` converts to an integer exactly.
const EXACT: f64 = 9_007_199_254_740_992.0;

/// A whole number that converts exactly, as an integer.
fn whole(value: f64) -> Option<i128> {
    (value.fract() == 0.0 && value.abs() < EXACT).then_some(value as i128)
}

/// A whole number as a plist integer, anything else as a real.
fn number(value: f64) -> LibValue {
    whole(value).map_or(LibValue::Real(value), LibValue::Integer)
}

/// A number of `fontinfo.plist` or `kerning.plist` as the file will hold it. norad writes a
/// whole number there as a 32-bit integer and drops a fraction below `f64::EPSILON`; a whole
/// number that does not fit would be saved as another one, so it is refused.
fn plist_number(field: &str, value: f64) -> Result<f64, CommandError> {
    let value = map::units(field, value)?;
    let whole = value.round();
    if (value - whole).abs() >= f64::EPSILON {
        return Ok(value);
    }
    if (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&whole) {
        Ok(whole)
    } else {
        Err(invalid(format!("{field} must fit in 32 bits, not {value}")))
    }
}

/// An `InfoValue` as the plist value of `key`, by the key's type, then checked against
/// the rules norad applies to that key.
fn info_value(key: &str, ty: InfoValueType, value: &InfoValue) -> Result<LibValue, CommandError> {
    use InfoValue as V;
    use InfoValueType as T;
    let wrong = || invalid(format!("{key} takes {}", type_name(ty)));
    // JSON `400` arrives as `Integer`, `400.5` as `Number`; an integral `Number` is
    // accepted where an integer is expected.
    let integer = |v: &V| match v {
        V::Integer(i) => Some(i128::from(*i)),
        V::Number(f) => whole(*f),
        _ => None,
    };
    let ints =
        |list: &[i32]| LibValue::Array(list.iter().map(|&i| LibValue::Integer(i.into())).collect());
    let value = match (ty, value) {
        (T::String, V::String(s)) => LibValue::String(map::text(key, s)?.to_owned()),
        (T::Boolean, V::Boolean(b)) => LibValue::Boolean(*b),
        (T::Integer, v) => match integer(v) {
            Some(i) if i32::try_from(i).is_ok() => LibValue::Integer(i),
            _ => return Err(wrong()),
        },
        (T::NonNegativeInteger, v) => match integer(v) {
            Some(i) if u32::try_from(i).is_ok() => LibValue::Integer(i),
            _ => return Err(wrong()),
        },
        (T::Number | T::NonNegativeNumber, V::Integer(i)) => number(plist_number(key, *i as f64)?),
        (T::Number | T::NonNegativeNumber, V::Number(f)) => number(plist_number(key, *f)?),
        (T::IntegerList | T::NumberList, V::IntegerList(list)) => ints(list),
        (T::IntegerList, V::NumberList(list)) => LibValue::Array(
            list.iter()
                .map(|&f| whole(f).map(LibValue::Integer).ok_or_else(wrong))
                .collect::<Result<_, _>>()?,
        ),
        (T::NumberList, V::NumberList(list)) => LibValue::Array(
            list.iter()
                .map(|&f| plist_number(key, f).map(number))
                .collect::<Result<_, _>>()?,
        ),
        _ => return Err(wrong()),
    };
    if ty == T::NonNegativeNumber && value.as_f64().is_some_and(|f| f < 0.0) {
        return Err(wrong());
    }
    if key == keys::UNITS_PER_EM
        && let Some(Err(reason)) = value.as_f64().map(check_units_per_em)
    {
        return Err(invalid(format!("{key} {reason}")));
    }
    check_rule(key, &value)?;
    Ok(value)
}

fn type_name(ty: InfoValueType) -> &'static str {
    use InfoValueType as T;
    match ty {
        T::String => "a string",
        T::Integer => "a 32-bit integer",
        T::NonNegativeInteger => "a non-negative 32-bit integer",
        T::Number => "a finite number",
        T::NonNegativeNumber => "a non-negative finite number",
        T::Boolean => "a boolean",
        T::IntegerList => "a list of integers",
        T::NumberList => "a list of finite numbers",
    }
}

/// The per-key rules of the UFO 3 `fontinfo.plist` spec that norad 0.19.2 enforces when
/// it reads or writes the file.
fn check_rule(key: &str, value: &LibValue) -> Result<(), CommandError> {
    let items: &[LibValue] = match value {
        LibValue::Array(items) => items,
        _ => &[],
    };
    let ints: Vec<i128> = items
        .iter()
        .filter_map(|v| match v {
            LibValue::Integer(i) => Some(*i),
            _ => None,
        })
        .collect();
    let len = items.len();
    let int = match value {
        LibValue::Integer(i) => Some(*i),
        _ => None,
    };
    let rule = match key {
        "styleMapStyleName"
            if !matches!(
                value.as_str(),
                Some("regular" | "italic" | "bold" | "bold italic")
            ) =>
        {
            "one of regular, italic, bold, bold italic"
        }
        "openTypeHeadCreated" if !value.as_str().is_some_and(is_head_created) => {
            "a date as YYYY/MM/DD HH:MM:SS"
        }
        "openTypeOS2WidthClass" if !int.is_some_and(|i| (1..=9).contains(&i)) => {
            "an integer from 1 to 9"
        }
        "postscriptWindowsCharacterSet" if !int.is_some_and(|i| (1..=20).contains(&i)) => {
            "an integer from 1 to 20"
        }
        "openTypeHeadFlags"
        | "openTypeOS2CodePageRanges"
        | "openTypeOS2Type"
        | "openTypeOS2UnicodeRanges"
        | "openTypeOS2Selection"
            if ints.iter().any(|i| !(0..=255).contains(i)) =>
        {
            "bit numbers from 0 to 255"
        }
        "openTypeOS2Selection" if ints.iter().any(|i| matches!(i, 0 | 5 | 6)) => {
            "bits 0, 5 and 6 are not allowed"
        }
        "openTypeOS2Panose" if len != 10 || ints.iter().any(|i| u32::try_from(*i).is_err()) => {
            "ten non-negative integers"
        }
        "openTypeOS2FamilyClass"
            if !matches!(ints.as_slice(),
                [class, sub] if (0..=14).contains(class) && (0..=15).contains(sub)) =>
        {
            "a class from 0 to 14 and a subclass from 0 to 15"
        }
        "postscriptBlueValues" | "postscriptFamilyBlues" if len > 14 || !len.is_multiple_of(2) => {
            "at most 14 numbers, in pairs"
        }
        "postscriptOtherBlues" | "postscriptFamilyOtherBlues"
            if len > 10 || !len.is_multiple_of(2) =>
        {
            "at most 10 numbers, in pairs"
        }
        "postscriptStemSnapH" | "postscriptStemSnapV" if len > 12 => "at most 12 numbers",
        _ => return Ok(()),
    };
    Err(invalid(format!("{key} must be {rule}")))
}

/// `YYYY/MM/DD HH:MM:SS`, with month ≤ 12, day ≤ 31, hour < 24, minute and second < 60.
fn is_head_created(s: &str) -> bool {
    let b = s.as_bytes();
    let num = |range: std::ops::Range<usize>| -> Option<u32> {
        let part = b.get(range)?;
        part.iter()
            .all(u8::is_ascii_digit)
            .then(|| part.iter().fold(0, |n, d| n * 10 + u32::from(d - b'0')))
    };
    b.len() == 19
        && [(4, b'/'), (7, b'/'), (10, b' '), (13, b':'), (16, b':')]
            .iter()
            .all(|&(at, sep)| b[at] == sep)
        && num(0..4).is_some()
        && num(5..7).is_some_and(|m| m <= 12)
        && num(8..10).is_some_and(|d| d <= 31)
        && num(11..13).is_some_and(|h| h < 24)
        && num(14..16).is_some_and(|m| m < 60)
        && num(17..19).is_some_and(|s| s < 60)
}

/// A kerning side: a glyph or group name. A group of the other side is refused.
fn side(name: &str, other_prefix: &str) -> Result<Name, CommandError> {
    if name.starts_with(other_prefix) {
        return Err(invalid(format!(
            "{name} is a group of the other kerning side"
        )));
    }
    map::name(name)
}

/// `kerning.setPairs`: adds or changes kerning pairs.
pub(super) fn set_kerning_pairs(
    state: &DocState,
    p: &KerningSetPairs,
) -> Result<Reduced, CommandError> {
    edit_source(state, p.source, |id, source, touched| {
        for pair in &p.pairs {
            let key = (
                side(&pair.left, SECOND_PREFIX)?,
                side(&pair.right, FIRST_PREFIX)?,
            );
            let value = plist_number("kerning value", pair.value)?;
            if source.kerning.get(&key) != Some(&value) {
                source.kerning.insert(key.clone(), value);
                touched.insert(Touched::KerningPair(id, key.0, key.1));
            }
        }
        Ok(())
    })
}

/// `kerning.removePairs`: removes kerning pairs; a pair the source does not have is skipped.
pub(super) fn remove_kerning_pairs(
    state: &DocState,
    p: &KerningRemovePairs,
) -> Result<Reduced, CommandError> {
    edit_source(state, p.source, |id, source, touched| {
        for pair in &p.pairs {
            let key = (map::known_name(&pair.left)?, map::known_name(&pair.right)?);
            if source.kerning.remove(&key).is_some() {
                touched.insert(Touched::KerningPair(id, key.0, key.1));
            }
        }
        Ok(())
    })
}

/// `kerning.setGroup`: the members of a kerning group; no members removes the group. A
/// glyph may be in one group per side only (UFO rule; norad refuses to save otherwise).
/// Kerning pairs that name a removed group stay; they kern nothing until it is back.
pub(super) fn set_kerning_group(
    state: &DocState,
    p: &KerningSetGroup,
) -> Result<Reduced, CommandError> {
    edit_source(state, p.source, |id, source, touched| {
        let prefix = match p.side {
            KerningSide::First => FIRST_PREFIX,
            KerningSide::Second => SECOND_PREFIX,
        };
        if p.name.is_empty() {
            return Err(CommandError::new(
                ErrorCode::InvalidName,
                "a kerning group needs a name after its prefix",
            ));
        }
        let group = format!("{prefix}{}", p.name);
        let group = if p.members.is_empty() {
            map::known_name(&group)?
        } else {
            map::name(&group)?
        };
        let members = p
            .members
            .iter()
            .map(|m| map::name(m))
            .collect::<Result<Vec<Name>, _>>()?;
        let mut seen = BTreeSet::new();
        for member in &members {
            if !seen.insert(member) {
                return Err(invalid(format!("{member} is listed twice")));
            }
            let other = source.groups.iter().find(|(name, list)| {
                **name != group && name.as_str().starts_with(prefix) && list.contains(member)
            });
            if let Some((other, _)) = other {
                return Err(invalid(format!("{member} is already in {other}")));
            }
        }
        let changed = if members.is_empty() {
            source.groups.remove(&group).is_some()
        } else if source.groups.get(&group) != Some(&members) {
            source.groups.insert(group.clone(), members);
            true
        } else {
            false
        };
        if changed {
            touched.insert(Touched::Group(id, group));
        }
        Ok(())
    })
}

/// `features.setCode`: the source's `features.fea` text, with line feeds as line ends, as the
/// saved file will hold it. Control characters are refused as in the XML files: no feature
/// syntax has them.
pub(super) fn set_features(state: &DocState, p: &FeaturesSetCode) -> Result<Reduced, CommandError> {
    edit_source(state, p.source, |id, source, touched| {
        let text = tf_model::line_feeds(&p.text);
        if *source.features != *text {
            source.features = Arc::from(map::text("the feature code", &text)?);
            touched.insert(Touched::Features(id));
        }
        Ok(())
    })
}

/// `features.editCode`: replaces the one place where `find` is, or adds `replace` after the last
/// line when `find` is empty. Line ends compare as line feeds.
pub(super) fn edit_features(
    state: &DocState,
    p: &FeaturesEditCode,
) -> Result<Reduced, CommandError> {
    let (_, source) = map::source(&state.font, p.source)?;
    let code = &*source.features;
    let find = tf_model::line_feeds(&p.find);
    let mut text;
    if find.is_empty() {
        text = code.to_owned();
        // After a comment without a line end the new code would be part of the comment.
        if !(text.is_empty() || text.ends_with('\n') || p.replace.is_empty()) {
            text.push('\n');
        }
        text.push_str(&p.replace);
    } else {
        let Some(at) = code.find(&*find) else {
            return Err(CommandError::new(
                ErrorCode::TextNotFound,
                "the feature code does not hold the text to replace; query.features returns it as \
                 it is now",
            ));
        };
        // From the next character on, so that two places that overlap count as two.
        let next = at + find.chars().next().map_or(0, char::len_utf8);
        if code[next..].contains(&*find) {
            return Err(CommandError::new(
                ErrorCode::TextAmbiguous,
                "the feature code holds the text to replace more than once; include more of the \
                 text around the place you mean",
            ));
        }
        text = [&code[..at], &p.replace, &code[at + find.len()..]].concat();
    }
    let source = p.source;
    set_features(state, &FeaturesSetCode { source, text })
}

/// Generators of this family's commands for the history property tests.
#[cfg(test)]
pub(crate) mod testing {
    use proptest::strategy::BoxedStrategy;
    use tf_commands::Command;
    use tf_commands::command::{
        FeaturesEditCode, FeaturesSetCode, FontSetInfo, FontSetVerticalMetrics, InfoField,
        InfoValue, KerningPair, KerningPairKey, KerningRemovePairs, KerningSetGroup,
        KerningSetPairs, KerningSide,
    };
    use tf_model::Font;

    use crate::reduce::testing::{CommandGen, Pick, family, live_glyph};

    pub fn commands() -> BoxedStrategy<CommandGen> {
        family(&[
            set_info,
            set_vertical_metrics,
            set_pair,
            remove_pair,
            set_group,
            set_features,
            edit_features,
        ])
    }

    /// The name of a picked live glyph (`A` in an empty font: kerning may name any glyph).
    fn glyph_name(font: &Font, index: &proptest::sample::Index) -> String {
        font.glyph(live_glyph(font, index))
            .map_or_else(|| "A".to_owned(), |g| g.name.to_string())
    }

    /// Sets or removes `familyName`, or sets `unitsPerEm`.
    fn set_info(_: &Font, pick: &Pick) -> Command {
        let field = match pick.value.rem_euclid(3) {
            0 => InfoField {
                key: "familyName".into(),
                value: None,
            },
            1 => InfoField {
                key: "familyName".into(),
                value: Some(InfoValue::String(format!("Family {}", pick.value))),
            },
            _ => InfoField {
                key: "unitsPerEm".into(),
                value: Some(InfoValue::Integer(i32::from(pick.value.unsigned_abs()))),
            },
        };
        Command::FontSetInfo(FontSetInfo {
            source: None,
            fields: vec![field],
        })
    }

    fn set_vertical_metrics(_: &Font, pick: &Pick) -> Command {
        Command::FontSetVerticalMetrics(FontSetVerticalMetrics {
            source: None,
            ascender: Some(f64::from(pick.value)),
            descender: None,
            x_height: (pick.value % 2 == 0).then_some(500.0),
            cap_height: None,
        })
    }

    fn set_pair(font: &Font, pick: &Pick) -> Command {
        Command::KerningSetPairs(KerningSetPairs {
            source: None,
            pairs: vec![KerningPair {
                left: glyph_name(font, &pick.a),
                right: glyph_name(font, &pick.b),
                value: f64::from(pick.value),
            }],
        })
    }

    fn remove_pair(font: &Font, pick: &Pick) -> Command {
        Command::KerningRemovePairs(KerningRemovePairs {
            source: None,
            pairs: vec![KerningPairKey {
                left: glyph_name(font, &pick.a),
                right: glyph_name(font, &pick.b),
            }],
        })
    }

    /// One of three groups per side with one live glyph, or emptied every fourth time.
    fn set_group(font: &Font, pick: &Pick) -> Command {
        Command::KerningSetGroup(KerningSetGroup {
            source: None,
            side: if pick.value % 2 == 0 {
                KerningSide::First
            } else {
                KerningSide::Second
            },
            name: format!("g{}", pick.value.unsigned_abs() % 3),
            members: if pick.value % 4 == 0 {
                Vec::new()
            } else {
                vec![glyph_name(font, &pick.a)]
            },
        })
    }

    fn set_features(_: &Font, pick: &Pick) -> Command {
        Command::FeaturesSetCode(FeaturesSetCode {
            source: None,
            text: format!("# {}", pick.value % 4),
        })
    }

    /// Adds a line, or replaces the sign of a comment, which is not there or there often.
    fn edit_features(_: &Font, pick: &Pick) -> Command {
        let find = if pick.value % 2 == 0 { "" } else { "#" };
        Command::FeaturesEditCode(FeaturesEditCode {
            source: None,
            find: find.into(),
            replace: format!("# {}", pick.value % 3),
        })
    }
}

#[cfg(test)]
mod tests {
    use tf_commands::command::{InfoField, KerningPair, KerningPairKey, SourceId as Sid};
    use tf_model::SourceId as ModelSid;

    use super::*;
    use crate::Revision;
    use crate::reduce::fixture::{self, FORBIDDEN, name};

    fn state() -> DocState {
        let mut font = fixture::font();
        fixture::edit_source(&mut font, 0, |s| {
            let info = Arc::make_mut(&mut s.font_info);
            info.fields
                .insert("familyName".into(), LibValue::String("Test".into()));
            info.fields
                .insert("unitsPerEm".into(), LibValue::Integer(1000));
            s.kerning.insert((name("A"), name("acute")), -10.0);
            s.groups
                .insert(name("public.kern1.A"), vec![name("A"), name("Aacute")]);
            s.groups.insert(name("other"), vec![name("A")]);
        });
        DocState::new(font, Revision(3))
    }

    fn source(reduced: &Reduced, id: u32) -> &Source {
        reduced.state.font.source(ModelSid(id)).unwrap()
    }

    fn code(result: Result<Reduced, CommandError>) -> ErrorCode {
        result.unwrap_err().code
    }

    fn info(source: Option<u32>, fields: Vec<(&str, Option<InfoValue>)>) -> FontSetInfo {
        FontSetInfo {
            source: source.map(Sid),
            fields: fields
                .into_iter()
                .map(|(key, value)| InfoField {
                    key: key.into(),
                    value,
                })
                .collect(),
        }
    }

    #[test]
    fn set_info_sets_and_removes_keys_in_place() {
        let state = state();
        let p = info(
            None,
            vec![
                ("styleName", Some(InfoValue::String("Bold".into()))),
                ("familyName", None),
                ("unitsPerEm", Some(InfoValue::Integer(1000))),
                ("italicAngle", Some(InfoValue::Number(-12.5))),
            ],
        );
        let reduced = set_info(&state, &p).unwrap();
        let fields = &source(&reduced, 0).font_info.fields;
        assert_eq!(
            fields.keys().collect::<Vec<_>>(),
            ["unitsPerEm", "styleName", "italicAngle"]
        );
        assert_eq!(fields["italicAngle"], LibValue::Real(-12.5));
        // `unitsPerEm` kept its value: not touched.
        assert_eq!(
            reduced.touched,
            BTreeSet::from([
                Touched::FontInfo(ModelSid(0), "styleName".into()),
                Touched::FontInfo(ModelSid(0), "familyName".into()),
                Touched::FontInfo(ModelSid(0), "italicAngle".into()),
            ])
        );
        assert_eq!(reduced.state.revision, Revision(4));

        // Source 1, by ID; removing a key it lacks changes nothing.
        let other = set_info(&state, &info(Some(1), vec![("note", None)])).unwrap();
        assert!(other.touched.is_empty());
        assert_eq!(
            code(set_info(&state, &info(Some(7), vec![]))),
            ErrorCode::SourceNotFound
        );
    }

    #[test]
    fn set_info_converts_values_by_the_key_type() {
        let ok = |key: &str, value: InfoValue| {
            let ty = FONT_INFO_KEYS.iter().find(|(k, _)| *k == key).unwrap().1;
            info_value(key, ty, &value).unwrap()
        };
        use InfoValue as V;
        assert_eq!(ok("unitsPerEm", V::Number(1000.0)), LibValue::Integer(1000));
        assert_eq!(ok("versionMajor", V::Number(2.0)), LibValue::Integer(2));
        assert_eq!(
            ok("postscriptBlueValues", V::IntegerList(vec![-10, 0])),
            LibValue::Array(vec![LibValue::Integer(-10), LibValue::Integer(0)])
        );
        assert_eq!(
            ok("postscriptStemSnapH", V::NumberList(vec![80.5])),
            LibValue::Array(vec![LibValue::Real(80.5)])
        );
        // Whole numbers of a list come back from the file as integers, so they go in as such.
        assert_eq!(
            ok("postscriptStemSnapH", V::NumberList(vec![80.5, 90.0])),
            LibValue::Array(vec![LibValue::Real(80.5), LibValue::Integer(90)])
        );
        assert_eq!(ok("unitsPerEm", V::Number(0.5)), LibValue::Real(0.5));
        assert_eq!(
            ok("ascender", V::Number(-2_147_483_648.0)),
            LibValue::Integer(-2_147_483_648)
        );
        // Too small a fraction for the file.
        assert_eq!(ok("descender", V::Number(1e-17)), LibValue::Integer(0));
        assert_eq!(
            ok("openTypeOS2Type", V::NumberList(vec![2.0])),
            LibValue::Array(vec![LibValue::Integer(2)])
        );
        assert_eq!(
            ok("postscriptIsFixedPitch", V::Boolean(true)),
            LibValue::Boolean(true)
        );
        assert_eq!(
            ok("openTypeOS2WeightClass", V::Number(4_000_000_000.0)),
            LibValue::Integer(4_000_000_000)
        );
    }

    #[test]
    fn set_info_refuses_unknown_keys_wrong_types_and_broken_rules() {
        let state = state();
        let bad = |key: &str, value: InfoValue| {
            let error = set_info(&state, &info(None, vec![(key, Some(value))])).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidField, "{key}: {error}");
            assert!(error.message.contains(key), "{error}");
        };
        use InfoValue as V;
        bad("guidelines", V::IntegerList(vec![]));
        bad("openTypeNameRecords", V::IntegerList(vec![]));
        bad("familyName", V::Integer(1));
        bad("versionMajor", V::Number(1.5));
        bad("versionMajor", V::Number(3e9));
        bad("versionMinor", V::Integer(-1));
        bad("unitsPerEm", V::Integer(-1000));
        bad("unitsPerEm", V::Number(-0.5));
        bad("unitsPerEm", V::Integer(0));
        bad("unitsPerEm", V::Number(0.0));
        bad("unitsPerEm", V::Number(-0.0));
        bad("unitsPerEm", V::Number(f64::INFINITY));
        // As a whole number above 32 bits it would be saved as another number.
        bad("ascender", V::Number(2_147_483_648.0));
        bad("ascender", V::Number(-2_147_483_649.0));
        bad("postscriptStemSnapV", V::NumberList(vec![1e300]));
        for character in FORBIDDEN {
            bad("familyName", V::String(format!("A{character}B")));
        }
        bad("ascender", V::Number(f64::NAN));
        bad("ascender", V::String("700".into()));
        bad("postscriptForceBold", V::Integer(1));
        bad("openTypeOS2Type", V::NumberList(vec![1.5]));
        bad("postscriptStemSnapV", V::NumberList(vec![f64::INFINITY]));
        bad("openTypeOS2Panose", V::Integer(1));
        bad("styleMapStyleName", V::String("Bold".into()));
        bad(
            "openTypeHeadCreated",
            V::String("2024-01-31 12:00:00".into()),
        );
        bad("openTypeOS2WidthClass", V::Integer(10));
        bad("postscriptWindowsCharacterSet", V::Integer(0));
        bad("openTypeHeadFlags", V::IntegerList(vec![256]));
        bad("openTypeOS2Selection", V::IntegerList(vec![1, 5]));
        bad("openTypeOS2Panose", V::IntegerList(vec![0; 9]));
        bad(
            "openTypeOS2Panose",
            V::IntegerList(vec![-1, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
        );
        bad("openTypeOS2FamilyClass", V::IntegerList(vec![15, 0]));
        bad("openTypeOS2FamilyClass", V::IntegerList(vec![1]));
        bad("postscriptBlueValues", V::IntegerList(vec![0, 10, 20]));
        bad("postscriptFamilyBlues", V::IntegerList(vec![0; 16]));
        bad("postscriptOtherBlues", V::IntegerList(vec![0; 12]));
        bad("postscriptStemSnapH", V::IntegerList(vec![0; 13]));
        // A failed field leaves the whole command undone.
        let mixed = info(
            None,
            vec![
                ("styleName", Some(V::String("Bold".into()))),
                ("year", Some(V::String("now".into()))),
            ],
        );
        assert!(set_info(&state, &mixed).is_err());
    }

    #[test]
    fn set_info_accepts_valid_rule_values() {
        let state = state();
        use InfoValue as V;
        let p = info(
            None,
            vec![
                ("styleMapStyleName", Some(V::String("bold italic".into()))),
                (
                    "openTypeHeadCreated",
                    Some(V::String("2024/01/31 23:59:59".into())),
                ),
                ("openTypeOS2WidthClass", Some(V::Integer(5))),
                ("postscriptWindowsCharacterSet", Some(V::Integer(20))),
                ("openTypeOS2Selection", Some(V::IntegerList(vec![7, 8]))),
                ("openTypeOS2Panose", Some(V::IntegerList(vec![2; 10]))),
                ("openTypeOS2FamilyClass", Some(V::IntegerList(vec![14, 15]))),
                (
                    "postscriptBlueValues",
                    Some(V::IntegerList(vec![-10, 0, 500, 510])),
                ),
            ],
        );
        assert_eq!(set_info(&state, &p).unwrap().touched.len(), 8);
    }

    #[test]
    fn head_created_dates_are_checked_field_by_field() {
        assert!(is_head_created("2024/12/31 00:00:00"));
        for bad in [
            "2024/13/01 00:00:00",
            "2024/01/32 00:00:00",
            "2024/01/01 24:00:00",
            "2024/01/01 00:60:00",
            "2024/01/01 00:00:60",
            "2024/01/01T00:00:00",
            "2024/01/01 00:00:0",
            "2024/1a/01 00:00:00",
            "20é4/01/01 00:00:0",
        ] {
            assert!(!is_head_created(bad), "{bad}");
        }
    }

    #[test]
    fn vertical_metrics_set_only_given_values() {
        let state = state();
        let p = FontSetVerticalMetrics {
            source: Some(Sid(1)),
            ascender: Some(750.0),
            descender: Some(-250.5),
            x_height: None,
            cap_height: Some(700.0),
        };
        let reduced = set_vertical_metrics(&state, &p).unwrap();
        let info = &source(&reduced, 1).font_info;
        assert_eq!(info.fields["ascender"], LibValue::Integer(750));
        assert_eq!(info.descender(), Some(-250.5));
        assert_eq!(info.x_height(), None);
        assert_eq!(info.cap_height(), Some(700.0));
        assert_eq!(reduced.touched.len(), 3);
        let nan = FontSetVerticalMetrics {
            ascender: Some(f64::NAN),
            ..p
        };
        assert_eq!(
            code(set_vertical_metrics(&state, &nan)),
            ErrorCode::InvalidField
        );
    }

    fn pair(left: &str, right: &str, value: f64) -> KerningPair {
        KerningPair {
            left: left.into(),
            right: right.into(),
            value,
        }
    }

    fn key(left: &str, right: &str) -> KerningPairKey {
        KerningPairKey {
            left: left.into(),
            right: right.into(),
        }
    }

    #[test]
    fn kerning_pairs_are_set_and_removed() {
        let state = state();
        let p = KerningSetPairs {
            source: None,
            pairs: vec![
                pair("A", "acute", -10.0),
                pair("public.kern1.A", "public.kern2.V", -40.0),
                pair("acute", "A", 5.0),
            ],
        };
        let reduced = set_kerning_pairs(&state, &p).unwrap();
        let kerning = &source(&reduced, 0).kerning;
        assert_eq!(kerning.len(), 3);
        assert_eq!(kerning[&(name("acute"), name("A"))], 5.0);
        // `A acute` kept its value: not touched.
        assert_eq!(reduced.touched.len(), 2);

        let next = DocState::new(reduced.state.font.clone(), Revision(0));
        let removed = remove_kerning_pairs(
            &next,
            &KerningRemovePairs {
                source: None,
                pairs: vec![key("acute", "A"), key("space", "A")],
            },
        )
        .unwrap();
        assert_eq!(
            removed.touched,
            BTreeSet::from([Touched::KerningPair(ModelSid(0), name("acute"), name("A"))])
        );
        assert_eq!(source(&removed, 0).kerning.len(), 2);
    }

    #[test]
    fn kerning_refuses_wrong_sides_bad_names_and_values() {
        let state = state();
        let set = |p: KerningPair| {
            code(set_kerning_pairs(
                &state,
                &KerningSetPairs {
                    source: None,
                    pairs: vec![p],
                },
            ))
        };
        assert_eq!(
            set(pair("public.kern2.V", "A", 1.0)),
            ErrorCode::InvalidField
        );
        assert_eq!(
            set(pair("A", "public.kern1.O", 1.0)),
            ErrorCode::InvalidField
        );
        assert_eq!(set(pair("", "A", 1.0)), ErrorCode::InvalidName);
        assert_eq!(set(pair("A", "A", f64::INFINITY)), ErrorCode::InvalidField);
        assert_eq!(set(pair("A", "A", 1e10)), ErrorCode::InvalidField);
        for character in FORBIDDEN {
            let bad = format!("A{character}");
            assert_eq!(set(pair(&bad, "A", 1.0)), ErrorCode::InvalidName);
            assert_eq!(set(pair("A", &bad, 1.0)), ErrorCode::InvalidName);
        }
        let remove = KerningRemovePairs {
            source: None,
            pairs: vec![key("A", "")],
        };
        assert_eq!(
            code(remove_kerning_pairs(&state, &remove)),
            ErrorCode::InvalidName
        );
    }

    fn group(side: KerningSide, group_name: &str, members: &[&str]) -> KerningSetGroup {
        KerningSetGroup {
            source: None,
            side,
            name: group_name.into(),
            members: members.iter().map(|&m| m.into()).collect(),
        }
    }

    #[test]
    fn kerning_groups_are_set_replaced_and_removed() {
        let state = state();
        let set = |g| set_kerning_group(&state, &g).unwrap();
        let reduced = set(group(KerningSide::Second, "A", &["A", "Aacute"]));
        let groups = &source(&reduced, 0).groups;
        assert_eq!(groups[&name("public.kern2.A")], [name("A"), name("Aacute")]);
        assert_eq!(
            reduced.touched,
            BTreeSet::from([Touched::Group(ModelSid(0), name("public.kern2.A"))])
        );

        // A group's own members may move; a non-kerning group naming the glyph is no clash.
        let replaced = set(group(KerningSide::First, "A", &["Aacute"]));
        assert_eq!(
            source(&replaced, 0).groups[&name("public.kern1.A")],
            [name("Aacute")]
        );
        let same = set(group(KerningSide::First, "A", &["A", "Aacute"]));
        assert!(same.touched.is_empty());

        let removed = set(group(KerningSide::First, "A", &[]));
        assert!(
            !source(&removed, 0)
                .groups
                .contains_key(&name("public.kern1.A"))
        );
        assert_eq!(removed.touched.len(), 1);
        let absent = set(group(KerningSide::First, "B", &[]));
        assert!(absent.touched.is_empty());
    }

    #[test]
    fn kerning_groups_refuse_overlaps_repeats_and_bad_names() {
        let state = state();
        let set = |g| set_kerning_group(&state, &g);
        let overlap = set(group(KerningSide::First, "B", &["A"])).unwrap_err();
        assert_eq!(overlap.code, ErrorCode::InvalidField);
        assert!(overlap.message.contains("public.kern1.A"), "{overlap}");
        assert_eq!(
            code(set(group(KerningSide::Second, "B", &["A", "A"]))),
            ErrorCode::InvalidField
        );
        assert_eq!(
            code(set(group(KerningSide::First, "", &["A"]))),
            ErrorCode::InvalidName
        );
        assert_eq!(
            code(set(group(KerningSide::First, "B", &[""]))),
            ErrorCode::InvalidName
        );
        for character in FORBIDDEN {
            let bad = format!("B{character}");
            let named = set(group(KerningSide::First, &bad, &["B"]));
            assert_eq!(code(named), ErrorCode::InvalidName);
            let listed = set(group(KerningSide::First, "B", &[&bad]));
            assert_eq!(code(listed), ErrorCode::InvalidName);
        }
    }

    /// The characters that norad lets through on load but that no command writes.
    #[test]
    fn names_that_a_loaded_file_brought_can_be_removed() {
        let mut font = state().font;
        let bad = name("public.kern1.B\u{fffe}");
        fixture::edit_source(&mut font, 0, |s| {
            s.groups.insert(bad.clone(), vec![name("B")]);
            s.kerning.insert((bad.clone(), name("A")), 5.0);
        });
        let state = DocState::new(font, Revision(0));
        let pairs = KerningRemovePairs {
            source: None,
            pairs: vec![key(&bad, "A")],
        };
        let removed = remove_kerning_pairs(&state, &pairs).unwrap();
        assert!(
            !source(&removed, 0)
                .kerning
                .contains_key(&(bad.clone(), name("A")))
        );
        let p = group(KerningSide::First, "B\u{fffe}", &[]);
        let removed = set_kerning_group(&state, &p).unwrap();
        assert!(!source(&removed, 0).groups.contains_key(&bad));
    }

    #[test]
    fn features_replace_the_text() {
        let state = state();
        let p = FeaturesSetCode {
            source: Some(Sid(1)),
            text: "languagesystem DFLT dflt;".into(),
        };
        let reduced = set_features(&state, &p).unwrap();
        assert_eq!(&*source(&reduced, 1).features, "languagesystem DFLT dflt;");
        assert_eq!(
            reduced.touched,
            BTreeSet::from([Touched::Features(ModelSid(1))])
        );
        let next = DocState::new(reduced.state.font.clone(), Revision(0));
        assert!(set_features(&next, &p).unwrap().touched.is_empty());
        // As the saved file will hold it, and so no change the second time.
        let windows = FeaturesSetCode {
            source: Some(Sid(1)),
            text: "# a\r\n# b\r\n".into(),
        };
        let reduced = set_features(&next, &windows).unwrap();
        assert_eq!(&*source(&reduced, 1).features, "# a\n# b\n");
        let next = DocState::new(reduced.state.font.clone(), Revision(0));
        assert!(set_features(&next, &windows).unwrap().touched.is_empty());
        for character in FORBIDDEN {
            let text = format!("# {character}");
            let p = FeaturesSetCode { source: None, text };
            assert_eq!(code(set_features(&state, &p)), ErrorCode::InvalidField);
        }
    }

    #[test]
    fn an_edit_changes_only_the_text_it_names() {
        let with = |text: &str| {
            let p = FeaturesSetCode {
                source: None,
                text: text.into(),
            };
            set_features(&state(), &p).unwrap().state
        };
        let edit = |state: &DocState, find: &str, replace: &str| {
            let p = FeaturesEditCode {
                source: None,
                find: find.into(),
                replace: replace.into(),
            };
            edit_features(state, &p).map(|r| (source(&r, 0).features.to_string(), r.touched))
        };
        let touched = BTreeSet::from([Touched::Features(ModelSid(0))]);
        let done = |text: &str| (text.to_owned(), touched.clone());
        let state = with("# a\n# b\n# a\né");

        assert_eq!(
            edit(&state, "# b", "# c").unwrap(),
            done("# a\n# c\n# a\né")
        );
        assert_eq!(edit(&state, "# b\r\n", "").unwrap(), done("# a\n# a\né"));
        assert_eq!(
            edit(&state, "é", "x\r\ny").unwrap(),
            done("# a\n# b\n# a\nx\ny")
        );
        // The same text again: no change.
        assert!(edit(&state, "# b", "# b").unwrap().1.is_empty());

        let refused = |find| edit(&state, find, "x").unwrap_err().code;
        assert_eq!(refused("# c"), ErrorCode::TextNotFound);
        assert_eq!(refused("# a"), ErrorCode::TextAmbiguous);
        // Two places that overlap.
        let twice = edit(&with("aaa"), "aa", "b").unwrap_err();
        assert_eq!(twice.code, ErrorCode::TextAmbiguous);
        let control = edit(&state, "# b", "\u{1}").unwrap_err();
        assert_eq!(control.code, ErrorCode::InvalidField);
    }

    #[test]
    fn an_edit_that_finds_nothing_to_replace_adds_a_line() {
        let add = |before: &str, text: &str| {
            let p = FeaturesSetCode {
                source: Some(Sid(1)),
                text: before.into(),
            };
            let before = set_features(&state(), &p).unwrap().state;
            let p = FeaturesEditCode {
                source: Some(Sid(1)),
                find: String::new(),
                replace: text.into(),
            };
            source(&edit_features(&before, &p).unwrap(), 1)
                .features
                .to_string()
        };
        assert_eq!(add("", "# a"), "# a");
        assert_eq!(add("# a\n", "# b\n"), "# a\n# b\n");
        assert_eq!(add("# a", "# b"), "# a\n# b");
        assert_eq!(add("# a", ""), "# a");
    }

    #[test]
    fn numbers_keep_integers_whole() {
        assert_eq!(number(-250.0), LibValue::Integer(-250));
        assert_eq!(number(0.5), LibValue::Real(0.5));
        assert_eq!(number(1e300), LibValue::Real(1e300));
    }
}
