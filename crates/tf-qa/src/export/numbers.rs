//! Numbers: everything fontc writes as a 16-bit number (or smaller) must fit. fontc rounds and
//! then takes the nearest number that fits, or drops the high bits, so a glyph or a line
//! height changes without a word.

use std::ops::RangeInclusive;

use kurbo::{Affine, Rect};

use super::{FontData, Glyph, Problem, Project};

/// What a signed 16-bit number holds: coordinates, most metrics, kerning.
const SIGNED: RangeInclusive<f64> = -32_768.0..=32_767.0;
/// What an unsigned 16-bit number holds: advance widths, `winAscent`.
const UNSIGNED: RangeInclusive<f64> = 0.0..=65_535.0;
/// The em sizes OpenType allows.
const EM_SIZE: RangeInclusive<f64> = 16.0..=16_384.0;
const BYTE: RangeInclusive<f64> = 0.0..=255.0;

/// The widest and highest an outline may be: TTF and CFF store the step from one point to the
/// next, in a signed 16-bit number. fontc wraps a longer step around.
const MAX_SPAN: f64 = 32_767.0;

/// The metrics fontc reads from every master into signed numbers.
const METRICS: &[&str] = &[
    "ascender",
    "descender",
    "xHeight",
    "capHeight",
    "italicAngle",
    "postscriptUnderlinePosition",
    "postscriptUnderlineThickness",
    "openTypeHheaAscender",
    "openTypeHheaDescender",
    "openTypeHheaLineGap",
    "openTypeHheaCaretSlopeRise",
    "openTypeHheaCaretSlopeRun",
    "openTypeHheaCaretOffset",
    "openTypeOS2TypoAscender",
    "openTypeOS2TypoDescender",
    "openTypeOS2TypoLineGap",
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
    "openTypeVheaVertTypoAscender",
    "openTypeVheaVertTypoDescender",
    "openTypeVheaVertTypoLineGap",
    "openTypeVheaCaretSlopeRise",
    "openTypeVheaCaretSlopeRun",
    "openTypeVheaCaretOffset",
];

/// What fontc reads from the default master alone: the key, what a message calls one of its
/// numbers, and their range.
const DEFAULT_ONLY: &[(&str, &str, RangeInclusive<f64>)] = &[
    ("versionMajor", "versionMajor", SIGNED),
    ("openTypeOS2WeightClass", "openTypeOS2WeightClass", UNSIGNED),
    (
        "openTypeHeadLowestRecPPEM",
        "openTypeHeadLowestRecPPEM",
        UNSIGNED,
    ),
    (
        "openTypeGaspRangeRecords",
        "a rangeMaxPPEM of openTypeGaspRangeRecords",
        UNSIGNED,
    ),
    ("openTypeOS2Panose", "a number of openTypeOS2Panose", BYTE),
];

/// Lists of bit numbers, with the last bit the font has.
const BITS: &[(&str, f64)] = &[
    ("openTypeHeadFlags", 15.0),
    ("openTypeOS2Selection", 15.0),
    ("openTypeOS2Type", 15.0),
    ("openTypeOS2UnicodeRanges", 127.0),
    ("openTypeOS2CodePageRanges", 63.0),
];

/// The problems of one master, or of one glyph in it.
struct Report<'a> {
    master: usize,
    glyph: Option<&'a str>,
    out: &'a mut Vec<Problem>,
}

impl Report<'_> {
    fn add(&mut self, problem: String, fix: &str) {
        self.out.push(Problem {
            master: self.master,
            glyph: self.glyph.map(str::to_owned),
            problem,
            fix: fix.into(),
        });
    }

    /// Reports `value` unless it fits.
    fn check(&mut self, what: &str, value: f64, range: &RangeInclusive<f64>) {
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
        self.add(problem, "Change it to a number in that range");
    }

    /// Reports a place outside what a font can hold.
    fn place(&mut self, what: &str, (x, y): (f64, f64)) {
        let problem = format!(
            "{what} at ({}, {}), but a font can only hold {} to {}",
            shown(x),
            shown(y),
            SIGNED.start(),
            SIGNED.end()
        );
        self.add(problem, "Move what lies outside, or scale the glyph down");
    }
}

/// The numbers that do not fit.
pub fn numbers(project: &Project) -> Vec<Problem> {
    let mut out = Vec::new();
    for (master, data) in project.masters.iter().enumerate() {
        let Some(font) = &data.font else { continue };
        let mut report = Report {
            master,
            glyph: None,
            out: &mut out,
        };
        metrics(font, &mut report);
        for (first, second, value) in &font.kerning {
            let what = format!("the kerning of {first:?} and {second:?}");
            report.check(&what, *value, &SIGNED);
        }
    }
    let default = project.default.and_then(|index| {
        let font = project.masters.get(index)?.font.as_ref()?;
        Some((index, font))
    });
    if let Some((master, font)) = default {
        let mut report = Report {
            master,
            glyph: None,
            out: &mut out,
        };
        default_only(font, &mut report);
    }
    // fontc writes vertical metrics only then.
    let vertical = default.is_some_and(|(_, font)| {
        [
            "openTypeVheaVertTypoAscender",
            "openTypeVheaVertTypoDescender",
            "openTypeVheaVertTypoLineGap",
        ]
        .iter()
        .all(|key| font.info.contains_key(*key))
    });
    for (master, name, glyph) in project.glyph_layers() {
        let mut report = Report {
            master,
            glyph: Some(name),
            out: &mut out,
        };
        glyph_numbers(glyph, vertical, &mut report);
    }
    for master in 0..project.masters.len() {
        reaches(project, master, &mut out);
    }
    out
}

/// Whether the number still has its value after fontc rounds it into `range`. NaN is in no
/// range.
fn fits(value: f64, range: &RangeInclusive<f64>) -> bool {
    range.contains(&(value + 0.5).floor())
}

fn place_fits((x, y): (f64, f64)) -> bool {
    fits(x, &SIGNED) && fits(y, &SIGNED)
}

/// A number for a message: not 300 digits of it.
fn shown(value: f64) -> String {
    if value.abs() < 1e15 {
        value.to_string()
    } else {
        format!("{value:e}")
    }
}

fn metrics(font: &FontData, report: &mut Report) {
    let all = (METRICS.iter().map(|key| (*key, SIGNED))).chain([
        ("openTypeOS2WinAscent", UNSIGNED),
        ("openTypeOS2WinDescent", UNSIGNED),
        ("unitsPerEm", EM_SIZE),
    ]);
    for (key, range) in all {
        for value in font.info.get(key).into_iter().flatten() {
            report.check(key, *value, &range);
        }
    }
}

fn default_only(font: &FontData, report: &mut Report) {
    for (key, what, range) in DEFAULT_ONLY {
        for value in font.info.get(*key).into_iter().flatten() {
            report.check(what, *value, range);
        }
    }
    for (key, last) in BITS {
        let bits = font.info.get(*key).into_iter().flatten();
        for bit in bits.filter(|bit| !(0.0..=*last).contains(*bit)) {
            report.add(
                format!("{key} names the bit {bit}, but its last bit is {last}"),
                "Remove this bit from the list",
            );
        }
    }
}

/// The glyph's own numbers in one master.
fn glyph_numbers(glyph: &Glyph, vertical: bool, report: &mut Report) {
    report.check("the advance width", glyph.width, &UNSIGNED);
    if vertical {
        report.check("the advance height", glyph.height, &UNSIGNED);
        if let Some(y) = glyph.vertical_origin {
            report.check("the vertical origin", y, &SIGNED);
        }
    }
    let points = glyph.points.iter().copied();
    let bad: Vec<(f64, f64)> = points.filter(|point| !place_fits(*point)).collect();
    match bad.as_slice() {
        [] => {}
        [point] => report.place("it has a point", *point),
        [first, ..] => {
            let what = format!("it has {} points too far out, the first", bad.len());
            report.place(&what, *first);
        }
    }
    for (name, at) in &glyph.anchors {
        if !place_fits(*at) {
            let name = name.as_ref().map(|name| format!(" {name:?}"));
            let what = format!("it has the anchor{}", name.unwrap_or_default());
            report.place(&what, *at);
        }
    }
    for (base, transform) in &glyph.components {
        if !place_fits(offset(transform)) {
            report.place(&format!("it has the component {base:?}"), offset(transform));
        }
    }
    for (base, transform) in &glyph.components {
        if !linear_part(transform).all(f64::is_finite) {
            report.add(
                format!("the scale of its component {base:?} holds a number that is not finite"),
                "Remove the component and add it again",
            );
        }
    }
}

fn linear_part(transform: &Affine) -> impl Iterator<Item = f64> {
    transform.as_coeffs().into_iter().take(4)
}

fn offset(transform: &Affine) -> (f64, f64) {
    transform.translation().into()
}

/// What a glyph covers in one master, with its components written out.
#[derive(Clone, Copy)]
pub(crate) enum Reach {
    Empty,
    Box(Rect),
    /// It does not fit, or is part of a loop: reported elsewhere.
    Bad,
}

/// What each glyph of [`Project::glyphs`] covers in a master. Reports glyphs whose numbers fit
/// one by one, but not the outline as a whole: with its components written out (a scaled or
/// moved component that lands too far out), or from one side to the other. A glyph that uses a
/// reported one is not reported again.
///
/// ponytail: a rotated component counts with the box around its rotated box, which is larger
/// than its outline. That refuses a font only if the outline is already past two thirds of the
/// range; the largest em is half of it.
pub(crate) fn reaches(project: &Project, master: usize, out: &mut Vec<Problem>) -> Vec<Reach> {
    let glyphs = |master: usize| project.masters.get(master).map(|m| &m.glyphs);
    let inside = |rect: &Rect| place_fits((rect.x0, rect.y0)) && place_fits((rect.x1, rect.y1));
    let components = &project.components;
    let mut reaches = vec![Reach::Bad; components.nodes.len()];
    for &index in &components.order {
        let Some(name) = project.glyphs.name(index) else {
            continue;
        };
        // A master may leave out a base glyph: fontc then interpolates it.
        let own = glyphs(master).and_then(|glyphs| glyphs.get(name));
        let Some(glyph) = own.or_else(|| glyphs(project.default?)?.get(name)) else {
            continue;
        };
        if components.extents[index].looped {
            continue;
        }
        let mut whole: Option<Rect> = None;
        let mut add = |rect: Rect| whole = Some(whole.map_or(rect, |w| w.union(rect)));
        for &(x, y) in &glyph.points {
            add(Rect::new(x, y, x, y));
        }
        let mut bad = false;
        for (base, transform) in &glyph.components {
            let base = project.glyphs.index(base);
            match base.map_or(Reach::Empty, |base| reaches[base]) {
                Reach::Empty => {}
                Reach::Box(rect) => add(transform.transform_rect_bbox(rect)),
                Reach::Bad => bad = true,
            }
        }
        reaches[index] = match whole {
            _ if bad => Reach::Bad,
            None => Reach::Empty,
            Some(rect) if inside(&rect) && spans_fit(&rect) => Reach::Box(rect),
            Some(rect) => {
                // Its own numbers have a finding of their own.
                if own.is_some() && own_numbers_fit(glyph) {
                    let (problem, fix) = too_far(&rect, inside(&rect));
                    let glyph = Some(name);
                    Report { master, glyph, out }.add(problem, fix);
                }
                Reach::Bad
            }
        };
    }
    reaches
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
    let offsets = glyph.components.iter().map(|(_, t)| offset(t));
    glyph.points.iter().copied().chain(offsets).all(place_fits)
        && glyph
            .components
            .iter()
            .flat_map(|(_, t)| linear_part(t))
            .all(f64::is_finite)
}
