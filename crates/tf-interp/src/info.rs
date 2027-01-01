//! Font info of an instance: interpolated metrics, names of the instance, and the OS/2 classes
//! its axes give.

use tf_model::{Designspace, FontInfo, Instance, LibDict, LibValue, keys};

use crate::InterpError;
use crate::axes::{AxisValue, through};
use crate::masters::{Masters, sum};

/// Integers in the font tables, so they round after they interpolate.
const METRICS: &[&str] = &[
    keys::UNITS_PER_EM,
    keys::ASCENDER,
    keys::DESCENDER,
    keys::X_HEIGHT,
    keys::CAP_HEIGHT,
    "openTypeHheaAscender",
    "openTypeHheaDescender",
    "openTypeHheaLineGap",
    "openTypeHheaCaretSlopeRise",
    "openTypeHheaCaretSlopeRun",
    "openTypeHheaCaretOffset",
    "openTypeOS2WidthClass",
    "openTypeOS2WeightClass",
    "openTypeOS2SubscriptXSize",
    "openTypeOS2SubscriptYSize",
    "openTypeOS2SubscriptXOffset",
    "openTypeOS2SubscriptYOffset",
    "openTypeOS2SuperscriptXSize",
    "openTypeOS2SuperscriptYSize",
    "openTypeOS2SuperscriptXOffset",
    "openTypeOS2SuperscriptYOffset",
    "openTypeOS2StrikeoutSize",
    "openTypeOS2StrikeoutPosition",
    "openTypeOS2TypoAscender",
    "openTypeOS2TypoDescender",
    "openTypeOS2TypoLineGap",
    "openTypeOS2WinAscent",
    "openTypeOS2WinDescent",
    "openTypeVheaVertTypoAscender",
    "openTypeVheaVertTypoDescender",
    "openTypeVheaVertTypoLineGap",
    "openTypeVheaCaretSlopeRise",
    "openTypeVheaCaretSlopeRun",
    "openTypeVheaCaretOffset",
    "postscriptUnderlinePosition",
    "postscriptUnderlineThickness",
];

const ANGLES: &[&str] = &[keys::ITALIC_ANGLE, "postscriptSlantAngle"];

/// Names of the default master alone: an instance has its own or none.
const STYLE_NAMES: &[&str] = &[
    "postscriptFontName",
    "postscriptFullName",
    "postscriptWeightName",
    "postscriptUniqueID",
    "styleMapFamilyName",
    "styleMapStyleName",
    "openTypeNameUniqueID",
    "openTypeNameCompatibleFullName",
    "openTypeNamePreferredFamilyName",
    "openTypeNamePreferredSubfamilyName",
    "openTypeNameWWSFamilyName",
    "openTypeNameWWSSubfamilyName",
    "macintoshFONDName",
    "macintoshFONDFamilyID",
    "woffMetadataUniqueID",
];

/// `usWidthClass` of `wdth` values, from the OpenType OS/2 table.
const WIDTH_CLASSES: [(f64, f64); 9] = [
    (50.0, 1.0),
    (62.5, 2.0),
    (75.0, 3.0),
    (87.5, 4.0),
    (100.0, 5.0),
    (112.5, 6.0),
    (125.0, 7.0),
    (150.0, 8.0),
    (200.0, 9.0),
];

/// The font info of `instance`. `infos` are the masters that have font info of their own. A
/// number interpolates over those that have it, and one the default master lacks is left out.
/// Everything else comes from the default master, `base`.
pub(crate) fn font_info(
    base: &FontInfo,
    infos: &[(usize, &FontInfo)],
    designspace: &Designspace,
    instance: &Instance,
    masters: &mut Masters,
) -> Result<FontInfo, InterpError> {
    let mut fields = base.fields.clone();
    fields.retain(|key, _| !STYLE_NAMES.contains(&key.as_str()));
    for key in METRICS.iter().chain(ANGLES) {
        if base.number(key).is_none() {
            continue;
        }
        let found: Vec<(usize, f64)> = infos
            .iter()
            .filter_map(|(master, info)| Some((*master, info.number(key)?)))
            .collect();
        let value = sum(&masters.weigh(&found)?, |v| v);
        let value = if ANGLES.contains(key) {
            LibValue::Real(value)
        } else {
            whole(value)
        };
        fields.insert((*key).into(), value);
    }
    // The axes say what the instance is, whatever the masters say.
    for (axis, AxisValue { user, .. }) in designspace.axes.iter().zip(&masters.target) {
        match axis.tag.as_str() {
            "wght" => {
                let class = whole(user.clamp(1.0, 1000.0));
                fields.insert("openTypeOS2WeightClass".into(), class);
            }
            "wdth" => {
                let class = through(&WIDTH_CLASSES, user.clamp(50.0, 200.0));
                fields.insert("openTypeOS2WidthClass".into(), whole(class));
            }
            "slnt" if base.italic_angle().is_none() => {
                fields.insert(keys::ITALIC_ANGLE.into(), LibValue::Real(*user));
            }
            _ => {}
        }
    }
    set_names(&mut fields, instance);
    Ok(FontInfo {
        fields,
        guidelines: base.guidelines.clone(),
    })
}

fn set_names(fields: &mut LibDict, instance: &Instance) {
    let style = instance.stylemapstylename.as_ref();
    let style = style.map(|name| name.to_lowercase());
    for (key, name) in [
        (keys::FAMILY_NAME, &instance.familyname),
        (keys::STYLE_NAME, &instance.stylename),
        ("postscriptFontName", &instance.postscriptfontname),
        ("styleMapFamilyName", &instance.stylemapfamilyname),
        // UFO allows four lower-case values.
        ("styleMapStyleName", &style),
    ] {
        if let Some(name) = name {
            fields.insert(key.into(), LibValue::String(name.clone()));
        }
    }
}

/// Rounded as OpenType rounds: halves go up.
#[allow(clippy::cast_possible_truncation)]
fn whole(value: f64) -> LibValue {
    LibValue::Integer((value + 0.5).floor() as i128)
}
