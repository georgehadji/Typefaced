//! Numbers: everything fontc writes as a 16-bit number (or smaller) must fit. fontc rounds and
//! then takes the nearest number that fits, or drops the high bits, so a glyph or a line
//! height changes without a word.

use std::ops::RangeInclusive;

use kurbo::{Affine, Rect};
use norad::{FontInfo, Glyph};

use super::project::{Master, Project};
use super::{Finding, Rule};

/// What a signed 16-bit number holds: coordinates, most metrics, kerning.
const SIGNED: RangeInclusive<f64> = -32_768.0..=32_767.0;
/// What an unsigned 16-bit number holds: advance widths, `winAscent`.
const UNSIGNED: RangeInclusive<f64> = 0.0..=65_535.0;
/// The em sizes OpenType allows.
const EM_SIZE: RangeInclusive<f64> = 16.0..=16_384.0;
const BYTE: RangeInclusive<f64> = 0.0..=255.0;

/// The widest and highest an outline may be: TTF and CFF store the step from one point to the
/// next, in a signed 16-bit number. fontc 1.0.0 wraps a longer step around.
const MAX_SPAN: f64 = 32_767.0;

/// The UFO 3 lib key with the y of a glyph's vertical origin.
const VERTICAL_ORIGIN: &str = "public.verticalOrigin";

pub(super) struct Numbers;

impl Rule for Numbers {
    fn check(&self, project: &Project, out: &mut Vec<Finding>) {
        let default = project.default.and_then(|i| project.masters.get(i));
        for master in &project.masters {
            let Some(font) = master.font() else { continue };
            metrics(master, &font.font_info, out);
            for (first, seconds) in &font.kerning {
                for (second, value) in seconds {
                    let what = format!(
                        "the kerning of {:?} and {:?}",
                        first.as_str(),
                        second.as_str()
                    );
                    check(master, None, &what, *value, &SIGNED, out);
                }
            }
        }
        if let Some((master, font)) = default.and_then(|m| Some((m, m.font()?))) {
            default_only(master, &font.font_info, out);
        }
        // fontc writes vertical metrics only then.
        let vertical = default.and_then(Master::font).is_some_and(|font| {
            let info = &font.font_info;
            info.open_type_vhea_vert_typo_ascender.is_some()
                && info.open_type_vhea_vert_typo_descender.is_some()
                && info.open_type_vhea_vert_typo_line_gap.is_some()
        });
        for (master, name, glyph) in project.glyph_layers() {
            glyph_numbers(master, name, glyph, vertical, out);
        }
        for master in &project.masters {
            outlines(project, master, default, out);
        }
    }
}

/// Whether the number still has its value after fontc rounds it into `range`. NaN is in no
/// range.
fn fits(value: f64, range: &RangeInclusive<f64>) -> bool {
    range.contains(&(value + 0.5).floor())
}

/// Reports `value` unless it fits.
fn check(
    master: &Master,
    glyph: Option<&str>,
    what: &str,
    value: f64,
    range: &RangeInclusive<f64>,
    out: &mut Vec<Finding>,
) {
    if fits(value, range) {
        return;
    }
    let problem = match tf_model::check_finite(value) {
        Err(reason) => format!("{what} is {value}, but it {reason}"),
        Ok(()) => format!(
            "{what} is {}, but a font can only hold {} to {}",
            shown(value),
            range.start(),
            range.end()
        ),
    };
    out.push(master.finding(glyph, problem, "Change it to a number in that range"));
}

/// A number for a message: not 300 digits of it.
fn shown(value: f64) -> String {
    if value.abs() < 1e15 {
        value.to_string()
    } else {
        format!("{value:e}")
    }
}

/// The metrics fontc reads from every master.
fn metrics(master: &Master, info: &FontInfo, out: &mut Vec<Finding>) {
    let int = |value: Option<i32>| value.map(f64::from);
    let signed = [
        ("ascender", info.ascender),
        ("descender", info.descender),
        ("xHeight", info.x_height),
        ("capHeight", info.cap_height),
        ("italicAngle", info.italic_angle),
        (
            "postscriptUnderlinePosition",
            info.postscript_underline_position,
        ),
        (
            "postscriptUnderlineThickness",
            info.postscript_underline_thickness,
        ),
        ("openTypeHheaAscender", int(info.open_type_hhea_ascender)),
        ("openTypeHheaDescender", int(info.open_type_hhea_descender)),
        ("openTypeHheaLineGap", int(info.open_type_hhea_line_gap)),
        (
            "openTypeHheaCaretSlopeRise",
            int(info.open_type_hhea_caret_slope_rise),
        ),
        (
            "openTypeHheaCaretSlopeRun",
            int(info.open_type_hhea_caret_slope_run),
        ),
        (
            "openTypeHheaCaretOffset",
            int(info.open_type_hhea_caret_offset),
        ),
        (
            "openTypeOS2TypoAscender",
            int(info.open_type_os2_typo_ascender),
        ),
        (
            "openTypeOS2TypoDescender",
            int(info.open_type_os2_typo_descender),
        ),
        (
            "openTypeOS2TypoLineGap",
            int(info.open_type_os2_typo_line_gap),
        ),
        (
            "openTypeOS2SubscriptXSize",
            int(info.open_type_os2_subscript_x_size),
        ),
        (
            "openTypeOS2SubscriptYSize",
            int(info.open_type_os2_subscript_y_size),
        ),
        (
            "openTypeOS2SubscriptXOffset",
            int(info.open_type_os2_subscript_x_offset),
        ),
        (
            "openTypeOS2SubscriptYOffset",
            int(info.open_type_os2_subscript_y_offset),
        ),
        (
            "openTypeOS2SuperscriptXSize",
            int(info.open_type_os2_superscript_x_size),
        ),
        (
            "openTypeOS2SuperscriptYSize",
            int(info.open_type_os2_superscript_y_size),
        ),
        (
            "openTypeOS2SuperscriptXOffset",
            int(info.open_type_os2_superscript_x_offset),
        ),
        (
            "openTypeOS2SuperscriptYOffset",
            int(info.open_type_os2_superscript_y_offset),
        ),
        (
            "openTypeOS2StrikeoutSize",
            int(info.open_type_os2_strikeout_size),
        ),
        (
            "openTypeOS2StrikeoutPosition",
            int(info.open_type_os2_strikeout_position),
        ),
        (
            "openTypeVheaVertTypoAscender",
            int(info.open_type_vhea_vert_typo_ascender),
        ),
        (
            "openTypeVheaVertTypoDescender",
            int(info.open_type_vhea_vert_typo_descender),
        ),
        (
            "openTypeVheaVertTypoLineGap",
            int(info.open_type_vhea_vert_typo_line_gap),
        ),
        (
            "openTypeVheaCaretSlopeRise",
            int(info.open_type_vhea_caret_slope_rise),
        ),
        (
            "openTypeVheaCaretSlopeRun",
            int(info.open_type_vhea_caret_slope_run),
        ),
        (
            "openTypeVheaCaretOffset",
            int(info.open_type_vhea_caret_offset),
        ),
    ];
    let unsigned = [
        ("openTypeOS2WinAscent", info.open_type_os2_win_ascent),
        ("openTypeOS2WinDescent", info.open_type_os2_win_descent),
    ];
    let em_size = info.units_per_em.map(|value| value.as_f64());
    let all = (signed.into_iter().map(|(key, value)| (key, value, SIGNED)))
        .chain(unsigned.map(|(key, value)| (key, value.map(f64::from), UNSIGNED)))
        .chain([("unitsPerEm", em_size, EM_SIZE)]);
    for (key, value, range) in all {
        if let Some(value) = value {
            check(master, None, key, value, &range, out);
        }
    }
}

/// What fontc reads from the default master alone.
fn default_only(master: &Master, info: &FontInfo, out: &mut Vec<Finding>) {
    let mut numbers = vec![
        ("versionMajor", info.version_major.map(f64::from), SIGNED),
        (
            "openTypeOS2WeightClass",
            info.open_type_os2_weight_class.map(f64::from),
            UNSIGNED,
        ),
        (
            "openTypeHeadLowestRecPPEM",
            info.open_type_head_lowest_rec_ppem.map(f64::from),
            UNSIGNED,
        ),
    ];
    for record in info.open_type_gasp_range_records.iter().flatten() {
        let limit = Some(f64::from(record.range_max_ppem));
        numbers.push((
            "a rangeMaxPPEM of openTypeGaspRangeRecords",
            limit,
            UNSIGNED,
        ));
    }
    if let Some(panose) = &info.open_type_os2_panose {
        let digits = [
            panose.family_type,
            panose.serif_style,
            panose.weight,
            panose.proportion,
            panose.contrast,
            panose.stroke_variation,
            panose.arm_style,
            panose.letterform,
            panose.midline,
            panose.x_height,
        ];
        let digit = |value| {
            (
                "a number of openTypeOS2Panose",
                Some(f64::from(value)),
                BYTE,
            )
        };
        numbers.extend(digits.map(digit));
    }
    for (key, value, range) in numbers {
        if let Some(value) = value {
            check(master, None, key, value, &range, out);
        }
    }

    // Lists of bit numbers, with the last bit the font has.
    let bits = [
        ("openTypeHeadFlags", &info.open_type_head_flags, 15),
        ("openTypeOS2Selection", &info.open_type_os2_selection, 15),
        ("openTypeOS2Type", &info.open_type_os2_type, 15),
        (
            "openTypeOS2UnicodeRanges",
            &info.open_type_os2_unicode_ranges,
            127,
        ),
        (
            "openTypeOS2CodePageRanges",
            &info.open_type_os2_code_page_ranges,
            63,
        ),
    ];
    for (key, list, last) in bits {
        for bit in list.iter().flatten().filter(|&&bit| bit > last) {
            out.push(master.finding(
                None,
                format!("{key} names the bit {bit}, but its last bit is {last}"),
                "Remove this bit from the list",
            ));
        }
    }
}

/// The glyph's own numbers in one master.
fn glyph_numbers(
    master: &Master,
    name: &str,
    glyph: &Glyph,
    vertical: bool,
    out: &mut Vec<Finding>,
) {
    let glyph_name = Some(name);
    check(
        master,
        glyph_name,
        "the advance width",
        glyph.width,
        &UNSIGNED,
        out,
    );
    if vertical {
        check(
            master,
            glyph_name,
            "the advance height",
            glyph.height,
            &UNSIGNED,
            out,
        );
        let origin = glyph.lib.get(VERTICAL_ORIGIN);
        let origin = origin.and_then(|v| v.as_real().or(v.as_signed_integer().map(|n| n as f64)));
        if let Some(y) = origin {
            check(master, glyph_name, "the vertical origin", y, &SIGNED, out);
        }
    }
    let outside = |(x, y): &(f64, f64)| !fits(*x, &SIGNED) || !fits(*y, &SIGNED);
    let mut place = |what: String, (x, y): (f64, f64)| {
        let problem = format!(
            "{what} at ({}, {}), but a font can only hold {} to {}",
            shown(x),
            shown(y),
            SIGNED.start(),
            SIGNED.end()
        );
        out.push(master.finding(
            glyph_name,
            problem,
            "Move what lies outside, or scale the glyph down",
        ));
    };

    let points = glyph.contours.iter().flat_map(|contour| &contour.points);
    let bad: Vec<(f64, f64)> = points.map(|p| (p.x, p.y)).filter(outside).collect();
    match bad.as_slice() {
        [] => {}
        [point] => place("it has a point".into(), *point),
        [first, ..] => place(
            format!("it has {} points too far out, the first", bad.len()),
            *first,
        ),
    }
    for anchor in &glyph.anchors {
        let named = anchor
            .name
            .as_ref()
            .map(|name| format!(" {:?}", name.as_str()));
        if outside(&(anchor.x, anchor.y)) {
            let what = format!("it has the anchor{}", named.unwrap_or_default());
            place(what, (anchor.x, anchor.y));
        }
    }
    for component in &glyph.components {
        let t = &component.transform;
        let offset = (t.x_offset, t.y_offset);
        if outside(&offset) {
            let base = component.base.as_str();
            place(format!("it has the component {base:?}"), offset);
        }
    }
    for component in &glyph.components {
        if !linear_part(component).all(f64::is_finite) {
            let base = component.base.as_str();
            out.push(master.finding(
                glyph_name,
                format!("the scale of its component {base:?} holds a number that is not finite"),
                "Remove the component and add it again",
            ));
        }
    }
}

fn linear_part(component: &norad::Component) -> impl Iterator<Item = f64> {
    let t = &component.transform;
    [t.x_scale, t.xy_scale, t.yx_scale, t.y_scale].into_iter()
}

/// Glyphs whose numbers fit one by one, but not the outline as a whole: with its components
/// written out (a scaled or moved component that lands too far out), or from one side to the
/// other. A glyph that uses a reported one is not reported again.
///
/// ponytail: a rotated component counts with the box around its rotated box, which is larger
/// than its outline. That refuses a font only if the outline is already past two thirds of the
/// range; the largest em is half of it.
fn outlines(project: &Project, master: &Master, default: Option<&Master>, out: &mut Vec<Finding>) {
    #[derive(Clone, Copy)]
    enum Extent {
        Empty,
        Box(Rect),
        /// It does not fit, or is part of a loop: reported elsewhere.
        Bad,
    }
    let inside = |rect: &Rect| {
        [rect.x0, rect.y0, rect.x1, rect.y1]
            .iter()
            .all(|&edge| fits(edge, &SIGNED))
    };
    let components = &project.components;
    let mut extents = vec![Extent::Bad; components.nodes.len()];
    for &index in &components.order {
        let Some(name) = project.glyphs.name(index) else {
            continue;
        };
        // A master may leave out a base glyph: fontc then interpolates it.
        let own = master.glyphs().get_glyph(name);
        let Some(glyph) = own.or_else(|| default?.glyphs().get_glyph(name)) else {
            continue;
        };
        if components.extents[index].looped {
            continue;
        }
        let mut whole: Option<Rect> = None;
        let mut add = |rect: Rect| whole = Some(whole.map_or(rect, |w| w.union(rect)));
        for point in glyph.contours.iter().flat_map(|contour| &contour.points) {
            add(Rect::new(point.x, point.y, point.x, point.y));
        }
        let mut bad = false;
        for component in &glyph.components {
            let base = project.glyphs.index(component.base.as_str());
            match base.map_or(Extent::Empty, |base| extents[base]) {
                Extent::Empty => {}
                Extent::Box(rect) => {
                    add(Affine::from(component.transform).transform_rect_bbox(rect));
                }
                Extent::Bad => bad = true,
            }
        }
        extents[index] = match whole {
            _ if bad => Extent::Bad,
            None => Extent::Empty,
            Some(rect) if inside(&rect) && spans_fit(&rect) => Extent::Box(rect),
            Some(rect) => {
                // Its own numbers have a finding of their own.
                if own.is_some() && own_numbers_fit(glyph) {
                    let (problem, fix) = too_far(&rect, inside(&rect));
                    out.push(master.finding(Some(name), problem, fix));
                }
                Extent::Bad
            }
        };
    }
}

fn spans_fit(rect: &Rect) -> bool {
    let span = |from: f64, to: f64| (to + 0.5).floor() - (from + 0.5).floor();
    span(rect.x0, rect.x1) <= MAX_SPAN && span(rect.y0, rect.y1) <= MAX_SPAN
}

/// The problem and the fix for an outline that does not fit as a whole.
fn too_far(rect: &Rect, inside: bool) -> (String, &'static str) {
    if inside {
        return (
            format!(
                "its outline is {} wide and {} high, but a font can only hold {MAX_SPAN}",
                shown(rect.width()),
                shown(rect.height())
            ),
            "Scale the glyph down, or split it",
        );
    }
    (
        format!(
            "with its components it reaches from ({}, {}) to ({}, {}), \
             but a font can only hold {} to {}",
            shown(rect.x0),
            shown(rect.y0),
            shown(rect.x1),
            shown(rect.y1),
            SIGNED.start(),
            SIGNED.end()
        ),
        "Move its components closer, or scale them down",
    )
}

fn own_numbers_fit(glyph: &Glyph) -> bool {
    let points = glyph.contours.iter().flat_map(|contour| &contour.points);
    let offsets = glyph.components.iter().map(|c| &c.transform);
    points
        .map(|p| (p.x, p.y))
        .chain(offsets.map(|t| (t.x_offset, t.y_offset)))
        .all(|(x, y)| fits(x, &SIGNED) && fits(y, &SIGNED))
        && glyph
            .components
            .iter()
            .flat_map(linear_part)
            .all(f64::is_finite)
}
