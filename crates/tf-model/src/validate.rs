//! Invariant checks used at the [`Font`](crate::Font) boundary, and the warnings a valid font
//! can still produce.

use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::Arc;

use crate::{
    ContourError, Designspace, Dimension, FontInfo, GlyphId, GlyphLayer, Guideline, Identifier,
    LayerId, LibDict, LibValue, Line, ModelError, Name, OBJECT_LIBS_KEY, ObjectOwner, Point,
    PointKind, Source, SourceId, SubsetValue, Transform, ValueError, keys,
};

/// Checks that XML 1.0 can hold `text` (its `Char` rule). UFO files are XML: with any other
/// character in them, other programs cannot read the file.
pub fn check_text(text: &str) -> Result<(), ValueError> {
    // Surrogates, the other excluded range, are not `char`s.
    let forbidden = |c: &char| {
        matches!(c, '\0'..='\x1f' | '\u{fffe}' | '\u{ffff}') && !matches!(c, '\t' | '\n' | '\r')
    };
    match text.chars().find(forbidden) {
        Some(character) => Err(ValueError::ForbiddenCharacter(character)),
        None => Ok(()),
    }
}

/// `text` with Windows line ends (`\r\n`) as line feeds, which is how a UFO's `features.fea`
/// is written. Every `\r` right before a line feed goes, so a second pass changes nothing;
/// one that stands alone stays.
pub fn line_feeds(text: &str) -> Cow<'_, str> {
    if !text.contains("\r\n") {
        return Cow::Borrowed(text);
    }
    let lines = text.split_inclusive('\n');
    let line_feed = |line: &str| match line.strip_suffix('\n') {
        Some(line) => format!("{}\n", line.trim_end_matches('\r')),
        None => line.to_owned(),
    };
    Cow::Owned(lines.map(line_feed).collect())
}

/// Checks that a number is neither NaN nor infinite. A NaN also makes a font differ from
/// itself, so it would always look changed.
pub fn check_finite(value: f64) -> Result<(), ValueError> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(ValueError::NotFinite)
    }
}

/// Checks the size of the em square: a finite number above 0. The range OpenType allows (16 to
/// 16,384) is a rule for exported fonts, not for sources.
pub fn check_units_per_em(value: f64) -> Result<(), ValueError> {
    check_finite(value)?;
    if value > 0.0 {
        Ok(())
    } else {
        Err(ValueError::NotPositive)
    }
}

/// Checks every number in a lib value, at any depth.
pub(crate) fn check_lib_value(value: &LibValue) -> Result<(), ValueError> {
    match value {
        LibValue::Real(number) => check_finite(*number),
        LibValue::Array(items) => items.iter().try_for_each(check_lib_value),
        LibValue::Dict(dict) => check_lib_numbers(dict),
        _ => Ok(()),
    }
}

/// Checks every number in a lib.
pub(crate) fn check_lib_numbers(lib: &LibDict) -> Result<(), ValueError> {
    lib.values().try_for_each(check_lib_value)
}

fn check_transform(t: &Transform) -> Result<(), ValueError> {
    let values = [
        t.x_scale, t.xy_scale, t.yx_scale, t.y_scale, t.x_offset, t.y_offset,
    ];
    values.into_iter().try_for_each(check_finite)
}

fn check_guideline(guideline: &Guideline) -> Result<(), ValueError> {
    match guideline.line {
        Line::Vertical(at) | Line::Horizontal(at) => check_finite(at),
        Line::Angle { x, y, degrees } => [x, y, degrees].into_iter().try_for_each(check_finite),
    }
}

/// Checks every number of a glyph layer; the error says what holds the bad one.
fn check_layer_numbers(data: &GlyphLayer) -> Result<(), (&'static str, ValueError)> {
    let at = |what| move |reason| (what, reason);
    check_finite(data.width).map_err(at("width"))?;
    check_finite(data.height).map_err(at("height"))?;
    for contour in &data.contours {
        for p in &contour.points {
            check_finite(p.x).map_err(at("a coordinate of a point"))?;
            check_finite(p.y).map_err(at("a coordinate of a point"))?;
        }
    }
    for component in &data.components {
        check_transform(&component.transform)
            .map_err(at("a number in the transform of a component"))?;
    }
    for anchor in &data.anchors {
        check_finite(anchor.x).map_err(at("a coordinate of an anchor"))?;
        check_finite(anchor.y).map_err(at("a coordinate of an anchor"))?;
    }
    for guideline in &data.guidelines {
        check_guideline(guideline).map_err(at("a number of a guideline"))?;
    }
    if let Some(image) = &data.image {
        check_transform(&image.transform).map_err(at("a number in the transform of the image"))?;
    }
    check_lib_numbers(&data.lib).map_err(at("a number in the lib"))?;
    let libs = objects(data).filter_map(|(_, lib)| lib.as_ref());
    for lib in libs {
        check_lib_numbers(lib).map_err(at("a number in the lib of an object"))?;
    }
    Ok(())
}

/// Checks the numbers of a designspace.
pub(crate) fn check_designspace(designspace: &Designspace) -> Result<(), ModelError> {
    let at = |what: String| {
        move |reason| ModelError::InvalidValue {
            place: format!("the designspace, a number of {what}"),
            reason,
        }
    };
    let all = |values: &[Option<f64>]| {
        let mut values = values.iter().flatten();
        values.try_for_each(|value| check_finite(*value))
    };
    let location = |location: &[Dimension]| {
        let mut dimensions = location.iter();
        dimensions.try_for_each(|d| all(&[d.uservalue, d.xvalue, d.yvalue]))
    };
    let name = |name: &Option<String>| name.clone().unwrap_or_default();
    all(&[Some(f64::from(designspace.format))]).map_err(at("the format".into()))?;
    for axis in &designspace.axes {
        let points = axis.map.iter().flatten();
        let values = axis.values.iter().flatten().copied();
        let numbers: Vec<Option<f64>> = points
            .flat_map(|point| [point.input, point.output])
            .chain(values)
            .chain([axis.default])
            .map(Some)
            .chain([axis.minimum, axis.maximum])
            .chain(axis.axis_labels.iter().flat_map(|label| {
                let range = [label.user_minimum, label.user_maximum];
                [Some(label.user_value), label.linked_user_value]
                    .into_iter()
                    .chain(range)
            }))
            .collect();
        all(&numbers).map_err(at(format!("axis {}", axis.name)))?;
    }
    for mapping in designspace.axis_mappings.iter().flat_map(|m| &m.mappings) {
        location(&mapping.input).map_err(at("a mapping".into()))?;
        location(&mapping.output).map_err(at("a mapping".into()))?;
    }
    for label in &designspace.location_labels {
        location(&label.location).map_err(at(format!("label {}", label.name)))?;
    }
    for font in &designspace.variable_fonts {
        let place = format!("variable font {}", font.name);
        for subset in &font.axis_subsets {
            let numbers = match subset.value {
                SubsetValue::Range {
                    minimum,
                    default,
                    maximum,
                } => [minimum, default, maximum],
                SubsetValue::Discrete(value) => [Some(value), None, None],
            };
            all(&numbers).map_err(at(place.clone()))?;
        }
        check_lib_numbers(&font.lib).map_err(at(place))?;
    }
    for rule in &designspace.rules.rules {
        let conditions = rule.condition_sets.iter().flat_map(|set| &set.conditions);
        for condition in conditions {
            all(&[condition.minimum, condition.maximum])
                .map_err(at(format!("rule {}", name(&rule.name))))?;
        }
    }
    for master in &designspace.masters {
        location(&master.location).map_err(at(format!("source {}", master.filename)))?;
    }
    for instance in &designspace.instances {
        let place = format!("instance {}", name(&instance.name));
        location(&instance.location).map_err(at(place.clone()))?;
        check_lib_numbers(&instance.lib).map_err(at(place))?;
    }
    check_lib_numbers(&designspace.lib).map_err(at("the lib".into()))
}

/// The texts of a source that XML cannot hold, with the first character it cannot.
pub(crate) fn source_texts(source: &Source) -> Vec<(String, char)> {
    let mut found = Vec::new();
    for (key, value) in &source.font_info.fields {
        forbidden(key, "fontinfo.plist, a key", &mut found);
        forbidden_in_lib(value, &format!("fontinfo.plist, {key}"), &mut found);
    }
    for guideline in source.font_info.guidelines.iter().flatten() {
        forbidden_in_object(
            &guideline.name,
            &guideline.lib,
            "fontinfo.plist, a guideline",
            &mut found,
        );
    }
    forbidden_in_dict(&source.lib, "lib.plist", &mut found);
    for group in source.groups.keys() {
        forbidden(group, "the name of a group", &mut found);
    }
    forbidden(&source.features, "features.fea", &mut found);
    for layer in &source.layers {
        forbidden(&layer.name, "the name of a layer", &mut found);
        let place = format!("the lib of layer {:?}", layer.name.as_str());
        forbidden_in_dict(&layer.lib, &place, &mut found);
    }
    found
}

/// As [`source_texts`], for one layer of the glyph `name`.
pub(crate) fn glyph_layer_texts(name: &Name, data: &GlyphLayer) -> Vec<(String, char)> {
    let mut found = Vec::new();
    forbidden(name, "the name", &mut found);
    if let Some(note) = &data.note {
        forbidden(note, "the note", &mut found);
    }
    for contour in &data.contours {
        forbidden_in_object(&None, &contour.lib, "a contour", &mut found);
        for point in &contour.points {
            forbidden_in_object(&point.name, &point.lib, "a point", &mut found);
        }
    }
    for component in &data.components {
        forbidden_in_object(&None, &component.lib, "a component", &mut found);
    }
    for anchor in &data.anchors {
        forbidden_in_object(&anchor.name, &anchor.lib, "an anchor", &mut found);
    }
    for guideline in &data.guidelines {
        forbidden_in_object(&guideline.name, &guideline.lib, "a guideline", &mut found);
    }
    if let Some(image) = &data.image {
        forbidden(&image.file_name, "the image", &mut found);
    }
    forbidden_in_dict(&data.lib, "the lib", &mut found);
    found
}

fn forbidden(text: &str, place: &str, found: &mut Vec<(String, char)>) {
    if let Err(ValueError::ForbiddenCharacter(character)) = check_text(text) {
        found.push((place.to_owned(), character));
    }
}

fn forbidden_in_object(
    name: &Option<Name>,
    lib: &Option<Arc<LibDict>>,
    place: &str,
    found: &mut Vec<(String, char)>,
) {
    if let Some(name) = name {
        forbidden(name, place, found);
    }
    if let Some(lib) = lib {
        forbidden_in_dict(lib, place, found);
    }
}

fn forbidden_in_dict(dict: &LibDict, place: &str, found: &mut Vec<(String, char)>) {
    for (key, value) in dict {
        forbidden(key, place, found);
        forbidden_in_lib(value, place, found);
    }
}

fn forbidden_in_lib(value: &LibValue, place: &str, found: &mut Vec<(String, char)>) {
    match value {
        LibValue::String(text) => forbidden(text, place, found),
        LibValue::Array(items) => {
            for item in items {
                forbidden_in_lib(item, place, found);
            }
        }
        LibValue::Dict(dict) => forbidden_in_dict(dict, place, found),
        _ => {}
    }
}

/// What can hold an identifier and a lib.
type Object<'a> = (&'a Option<Identifier>, &'a Option<Arc<LibDict>>);

fn objects(data: &GlyphLayer) -> impl Iterator<Item = Object<'_>> {
    data.contours
        .iter()
        .flat_map(|c| {
            std::iter::once((&c.identifier, &c.lib))
                .chain(c.points.iter().map(|p| (&p.identifier, &p.lib)))
        })
        .chain(data.components.iter().map(|c| (&c.identifier, &c.lib)))
        .chain(data.anchors.iter().map(|a| (&a.identifier, &a.lib)))
        .chain(data.guidelines.iter().map(|g| (&g.identifier, &g.lib)))
}

/// Checks a contour's point sequence against the UFO rules, as norad 0.19.2 does on load:
/// `move` only first; no `line` after an off-curve; at most two off-curves before a `curve`
/// (any number before a `qcurve`); in a closed contour trailing off-curves wrap around to the
/// start; an open contour cannot end with off-curves. Also refused: empty contours and smooth
/// off-curves, which norad never produces.
pub fn check_contour(points: &[Point]) -> Result<(), ContourError> {
    let first = points.first().ok_or(ContourError::Empty)?;
    let mut off_curves = 0usize;
    for (index, point) in points.iter().enumerate() {
        match point.kind {
            PointKind::Move if index > 0 => return Err(ContourError::UnexpectedMove { index }),
            PointKind::Move => {}
            PointKind::Line if off_curves > 0 => {
                return Err(ContourError::PointAfterOffCurve { index });
            }
            PointKind::Line => {}
            PointKind::OffCurve if point.smooth => {
                return Err(ContourError::SmoothOffCurve { index });
            }
            PointKind::OffCurve => off_curves += 1,
            PointKind::QCurve => off_curves = 0,
            PointKind::Curve if off_curves > 2 => {
                return Err(ContourError::TooManyOffCurves { index });
            }
            PointKind::Curve => off_curves = 0,
        }
    }
    if off_curves == 0 {
        return Ok(());
    }
    if first.kind == PointKind::Move {
        return Err(ContourError::TrailingOffCurves);
    }
    // Closed contour: the trailing off-curves continue at the start. All off-curves is valid.
    for (index, point) in points.iter().enumerate() {
        match point.kind {
            PointKind::OffCurve => off_curves += 1,
            PointKind::QCurve => break,
            PointKind::Curve if off_curves > 2 => {
                return Err(ContourError::TooManyOffCurves { index });
            }
            PointKind::Curve => break,
            // A closed contour has no `move`, so only `line` reaches this arm.
            PointKind::Line | PointKind::Move => {
                return Err(ContourError::PointAfterOffCurve { index });
            }
        }
    }
    Ok(())
}

/// Checks one glyph layer: valid contours, finite numbers, unique code points and identifiers,
/// no reserved key in its lib.
pub fn check_glyph_layer(
    glyph: &Name,
    layer: LayerId,
    data: &GlyphLayer,
) -> Result<(), ModelError> {
    check_lib(&data.lib)?;
    for (contour, c) in data.contours.iter().enumerate() {
        check_contour(&c.points).map_err(|reason| ModelError::InvalidContour {
            glyph: glyph.clone(),
            layer,
            contour,
            reason,
        })?;
    }
    let mut seen = HashSet::new();
    if let Some(&codepoint) = data.codepoints.iter().find(|&&c| !seen.insert(c)) {
        return Err(ModelError::DuplicateCodepoint {
            glyph: glyph.clone(),
            layer,
            codepoint,
        });
    }
    let owner = || ObjectOwner::GlyphLayer {
        glyph: glyph.clone(),
        layer,
    };
    check_layer_numbers(data).map_err(|(what, reason)| ModelError::InvalidValue {
        place: format!("{}, {what}", owner()),
        reason,
    })?;
    check_objects(objects(data), owner)
}

/// Checks a source's font info: no `guidelines` key in `fields`, finite numbers, and the
/// guidelines follow the object rules (unique identifiers, a lib only with an identifier).
pub fn check_font_info(source: SourceId, info: &FontInfo) -> Result<(), ModelError> {
    if info.fields.contains_key(keys::GUIDELINES) {
        return Err(ModelError::ReservedKey(keys::GUIDELINES.to_owned()));
    }
    let owner = || ObjectOwner::FontInfo(source);
    let invalid = |what: &str, reason| ModelError::InvalidValue {
        place: format!("{}, {what}", owner()),
        reason,
    };
    for (key, value) in &info.fields {
        check_lib_value(value).map_err(|reason| invalid(key, reason))?;
    }
    for guideline in info.guidelines.iter().flatten() {
        check_guideline(guideline).map_err(|reason| invalid("a number of a guideline", reason))?;
        if let Some(lib) = &guideline.lib {
            check_lib_numbers(lib)
                .map_err(|reason| invalid("a number in the lib of a guideline", reason))?;
        }
    }
    let objects = info
        .guidelines
        .iter()
        .flatten()
        .map(|g| (&g.identifier, &g.lib));
    check_objects(objects, owner)
}

/// The identified objects of one owner: identifiers are unique, and an object with a lib has
/// an identifier (norad keys object libs by it).
fn check_objects<'a>(
    objects: impl Iterator<Item = Object<'a>>,
    owner: impl Fn() -> ObjectOwner,
) -> Result<(), ModelError> {
    let mut seen = HashSet::new();
    for (identifier, lib) in objects {
        match identifier {
            Some(identifier) if !seen.insert(identifier) => {
                return Err(ModelError::DuplicateIdentifier {
                    owner: owner(),
                    identifier: identifier.clone(),
                });
            }
            None if lib.is_some() => {
                return Err(ModelError::ObjectLibWithoutIdentifier { owner: owner() });
            }
            _ => {}
        }
    }
    Ok(())
}

/// Refuses `public.objectLibs` in a font or glyph lib (norad refuses to save it).
pub fn check_lib(lib: &LibDict) -> Result<(), ModelError> {
    if lib.contains_key(OBJECT_LIBS_KEY) {
        return Err(ModelError::ReservedKey(OBJECT_LIBS_KEY.to_owned()));
    }
    Ok(())
}

/// Something in a font that a user probably wants to know about: legal in a UFO, or wrong
/// there but no reason to refuse the file.
#[derive(Clone, Debug, PartialEq)]
pub enum Warning {
    /// A component names a glyph the font does not have.
    DanglingComponent {
        glyph: GlyphId,
        layer: LayerId,
        base: Name,
    },
    /// A text holds a character that XML cannot ([`check_text`]): other programs may not open
    /// the file. `place` names the text, `character` is the first such character in it.
    ForbiddenCharacter { place: String, character: char },
    /// The em size at `place` is not above 0 ([`check_units_per_em`]): no font can be exported.
    UnitsPerEm { place: String, value: f64 },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Anchor, Component, Contour, Guideline, LibValue, Line, Transform};
    use PointKind::{Curve, Line as L, Move, OffCurve as Off, QCurve};

    fn contour(kinds: &[PointKind]) -> Vec<Point> {
        kinds
            .iter()
            .enumerate()
            .map(|(i, &kind)| Point::new(i as f64, 0.0, kind))
            .collect()
    }

    fn check(kinds: &[PointKind]) -> Result<(), ContourError> {
        check_contour(&contour(kinds))
    }

    #[test]
    fn accepts_valid_sequences() {
        let valid: &[&[PointKind]] = &[
            &[Move],                          // a lone move (open, one point)
            &[Move, L, L],                    // open polyline
            &[L, L, L],                       // closed polygon
            &[L, Off, Off, Curve],            // cubic
            &[L, Off, Curve],                 // one off-curve: quadratic
            &[L, Curve],                      // no off-curve: straight
            &[L, Off, Off, Off, Off, QCurve], // any number before a qcurve
            &[Off, Off, Off, Off],            // all off-curve (TrueType)
            &[Off, Curve, L, Off],            // wraps: two off-curves before the curve
            &[Off, QCurve, L, Off, Off, Off], // wraps into a qcurve: no limit
            &[Move, Off, Off, Curve],         // open cubic
        ];
        for kinds in valid {
            assert_eq!(check(kinds), Ok(()), "{kinds:?}");
        }
    }

    #[test]
    fn refuses_each_norad_error() {
        assert_eq!(check(&[]), Err(ContourError::Empty));
        assert_eq!(
            check(&[L, Move]),
            Err(ContourError::UnexpectedMove { index: 1 })
        );
        assert_eq!(
            check(&[L, Off, L]),
            Err(ContourError::PointAfterOffCurve { index: 2 })
        );
        assert_eq!(
            check(&[L, Off, Off, Off, Curve]),
            Err(ContourError::TooManyOffCurves { index: 4 })
        );
        assert_eq!(check(&[Move, L, Off]), Err(ContourError::TrailingOffCurves));
        // Wrap-around: two trailing plus one leading off-curve before the first curve.
        assert_eq!(
            check(&[Off, Curve, L, Off, Off]),
            Err(ContourError::TooManyOffCurves { index: 1 })
        );
        // Wrap-around into a line.
        assert_eq!(
            check(&[L, Curve, Off]),
            Err(ContourError::PointAfterOffCurve { index: 0 })
        );
        let mut smooth = contour(&[L, Off, Curve]);
        smooth[1].smooth = true;
        assert_eq!(
            check_contour(&smooth),
            Err(ContourError::SmoothOffCurve { index: 1 })
        );
    }

    #[test]
    fn line_ends_are_line_feeds() {
        for (text, expected) in [
            ("", ""),
            ("a\nb\n", "a\nb\n"),
            ("a\r\nb\r\n", "a\nb\n"),
            ("\r\r\na\r\r\r\n\n", "\na\n\n"),
            // Alone it is part of the text: dropping it could join two lines.
            ("# a\rb\r", "# a\rb\r"),
            ("\r\n\r", "\n\r"),
        ] {
            assert_eq!(line_feeds(text), expected, "{text:?}");
            assert_eq!(line_feeds(expected), expected, "{text:?}");
        }
    }

    #[test]
    fn texts_hold_only_what_xml_can() {
        for character in ('\0'..='\x1f').chain(['\u{fffe}', '\u{ffff}']) {
            let allowed = matches!(character, '\t' | '\n' | '\r');
            let expected = if allowed {
                Ok(())
            } else {
                Err(ValueError::ForbiddenCharacter(character))
            };
            assert_eq!(check_text(&format!("a{character}b")), expected);
        }
        // The neighbours of the forbidden ranges, and the other noncharacters.
        assert_eq!(
            check_text(" \u{7f}\u{80}\u{d7ff}\u{e000}\u{fdd0}\u{fffd}\u{10000}\u{1fffe}\u{10ffff}"),
            Ok(())
        );
        assert_eq!(check_text(""), Ok(()));
        // The first one is named.
        assert_eq!(
            check_text("a\u{fffe}\u{1}").unwrap_err().to_string(),
            "holds the character U+FFFE, which XML files cannot store"
        );
    }

    #[test]
    fn the_em_size_is_finite_and_above_zero() {
        for value in [0.5, 1.0, 1000.0, 16_385.0, f64::MIN_POSITIVE] {
            assert_eq!(check_units_per_em(value), Ok(()));
        }
        for value in [0.0, -0.0, -1.0] {
            assert_eq!(check_units_per_em(value), Err(ValueError::NotPositive));
        }
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(check_finite(value), Err(ValueError::NotFinite));
            assert_eq!(check_units_per_em(value), Err(ValueError::NotFinite));
        }
    }

    fn layer_with(f: impl FnOnce(&mut GlyphLayer)) -> GlyphLayer {
        let mut layer = GlyphLayer::default();
        f(&mut layer);
        layer
    }

    fn id(s: &str) -> Option<Identifier> {
        Some(Identifier::new(s).unwrap())
    }

    #[test]
    fn glyph_layers_need_valid_contours_and_unique_codepoints_and_identifiers() {
        let glyph = Name::new("A").unwrap();
        let ok = layer_with(|l| {
            l.codepoints = ['A', 'a'].into_iter().collect();
            l.contours.push(Contour::new(contour(&[L, L, L])));
        });
        assert_eq!(check_glyph_layer(&glyph, LayerId(0), &ok), Ok(()));

        let bad_contour = layer_with(|l| {
            l.contours.push(Contour::new(contour(&[L, L])));
            l.contours.push(Contour::new(Vec::new()));
        });
        assert_eq!(
            check_glyph_layer(&glyph, LayerId(0), &bad_contour),
            Err(ModelError::InvalidContour {
                glyph: glyph.clone(),
                layer: LayerId(0),
                contour: 1,
                reason: ContourError::Empty
            })
        );

        let twice = layer_with(|l| l.codepoints = ['A', 'A'].into_iter().collect());
        assert_eq!(
            check_glyph_layer(&glyph, LayerId(2), &twice),
            Err(ModelError::DuplicateCodepoint {
                glyph: glyph.clone(),
                layer: LayerId(2),
                codepoint: 'A'
            })
        );

        // Identifiers are unique across every object of one layer (norad refuses duplicates
        // when it reads the .glif back).
        let duplicate_ids = layer_with(|l| {
            let mut c = Contour::new(contour(&[L, L, L]));
            c.points[2].identifier = id("x");
            l.contours.push(c);
            l.anchors.push(Anchor {
                x: 0.0,
                y: 0.0,
                name: None,
                color: None,
                identifier: id("x"),
                lib: None,
            });
        });
        assert_eq!(
            check_glyph_layer(&glyph, LayerId(0), &duplicate_ids),
            Err(ModelError::DuplicateIdentifier {
                owner: ObjectOwner::GlyphLayer {
                    glyph: glyph.clone(),
                    layer: LayerId(0)
                },
                identifier: Identifier::new("x").unwrap()
            })
        );

        let all_kinds_unique = layer_with(|l| {
            let mut c = Contour::new(contour(&[L, L, L]));
            c.identifier = id("c");
            l.contours.push(c);
            l.components.push(Component {
                base: Name::new("B").unwrap(),
                transform: Transform::default(),
                identifier: id("k"),
                lib: None,
            });
            l.guidelines.push(Guideline {
                line: Line::Vertical(0.0),
                name: None,
                color: None,
                identifier: id("g"),
                lib: None,
            });
        });
        assert_eq!(
            check_glyph_layer(&glyph, LayerId(0), &all_kinds_unique),
            Ok(())
        );
    }

    #[test]
    fn libs_cannot_hold_the_object_libs_key() {
        let mut lib = LibDict::new();
        lib.insert("com.example".into(), LibValue::Boolean(true));
        assert_eq!(check_lib(&lib), Ok(()));
        lib.insert(OBJECT_LIBS_KEY.into(), LibValue::Dict(LibDict::new()));
        assert_eq!(
            check_lib(&lib),
            Err(ModelError::ReservedKey(OBJECT_LIBS_KEY.into()))
        );
        let glyph = Name::new("A").unwrap();
        let layer = layer_with(|l| l.lib = Arc::new(lib.clone()));
        assert!(check_glyph_layer(&glyph, LayerId(0), &layer).is_err());
    }

    fn object_lib() -> Option<Arc<LibDict>> {
        let mut lib = LibDict::new();
        lib.insert("com.example.mark".into(), LibValue::Boolean(true));
        Some(Arc::new(lib))
    }

    fn guideline(identifier: Option<Identifier>, lib: Option<Arc<LibDict>>) -> Guideline {
        Guideline {
            line: Line::Horizontal(0.0),
            name: None,
            color: None,
            identifier,
            lib,
        }
    }

    /// norad saves object libs keyed by identifier and unwraps it, so every object with a lib
    /// needs an identifier. Checked for each object kind.
    #[test]
    fn object_libs_need_an_identifier() {
        let glyph = Name::new("A").unwrap();
        let owner = ObjectOwner::GlyphLayer {
            glyph: glyph.clone(),
            layer: LayerId(0),
        };
        let refused = |layer: GlyphLayer| {
            assert_eq!(
                check_glyph_layer(&glyph, LayerId(0), &layer),
                Err(ModelError::ObjectLibWithoutIdentifier {
                    owner: owner.clone()
                })
            );
        };
        refused(layer_with(|l| {
            let mut c = Contour::new(contour(&[L, L, L]));
            c.lib = object_lib();
            l.contours.push(c);
        }));
        refused(layer_with(|l| {
            let mut c = Contour::new(contour(&[L, L, L]));
            c.points[1].lib = object_lib();
            l.contours.push(c);
        }));
        refused(layer_with(|l| {
            l.components.push(Component {
                base: Name::new("B").unwrap(),
                transform: Transform::default(),
                identifier: None,
                lib: object_lib(),
            });
        }));
        refused(layer_with(|l| {
            l.anchors.push(Anchor {
                x: 0.0,
                y: 0.0,
                name: None,
                color: None,
                identifier: None,
                lib: object_lib(),
            });
        }));
        refused(layer_with(|l| {
            l.guidelines.push(guideline(None, object_lib()))
        }));
        // With an identifier, the lib is fine.
        let ok = layer_with(|l| l.guidelines.push(guideline(id("g"), object_lib())));
        assert_eq!(check_glyph_layer(&glyph, LayerId(0), &ok), Ok(()));
    }

    /// norad's `FontInfo::validate` refuses duplicate guideline identifiers on save.
    #[test]
    fn font_info_guidelines_need_unique_identifiers_and_ids_for_libs() {
        let owner = ObjectOwner::FontInfo(SourceId(3));
        let with = |guidelines: Vec<Guideline>| FontInfo {
            guidelines: Some(guidelines),
            ..FontInfo::default()
        };
        assert_eq!(check_font_info(SourceId(3), &FontInfo::default()), Ok(()));
        assert_eq!(
            check_font_info(
                SourceId(3),
                &with(vec![
                    guideline(id("a"), object_lib()),
                    guideline(None, None)
                ])
            ),
            Ok(())
        );
        assert_eq!(
            check_font_info(
                SourceId(3),
                &with(vec![guideline(id("a"), None), guideline(id("a"), None)])
            ),
            Err(ModelError::DuplicateIdentifier {
                owner: owner.clone(),
                identifier: Identifier::new("a").unwrap()
            })
        );
        assert_eq!(
            check_font_info(SourceId(3), &with(vec![guideline(None, object_lib())])),
            Err(ModelError::ObjectLibWithoutIdentifier { owner })
        );
        let mut reserved = FontInfo::default();
        reserved
            .fields
            .insert(crate::keys::GUIDELINES.into(), LibValue::Array(Vec::new()));
        assert_eq!(
            check_font_info(SourceId(3), &reserved),
            Err(ModelError::ReservedKey(crate::keys::GUIDELINES.into()))
        );
    }

    fn lib_with(value: f64) -> Arc<LibDict> {
        let list = LibValue::Array(vec![LibValue::Integer(1), LibValue::Real(value)]);
        let nested = LibDict::from_iter([("list".to_owned(), list)]);
        Arc::new(LibDict::from_iter([(
            "a".to_owned(),
            LibValue::Dict(nested),
        )]))
    }

    fn vertical(at: f64) -> Guideline {
        Guideline {
            line: Line::Vertical(at),
            name: None,
            color: None,
            identifier: None,
            lib: None,
        }
    }

    fn moved_by(dy: f64) -> Transform {
        Transform {
            y_offset: dy,
            ..Transform::default()
        }
    }

    /// Every place of a glyph layer that holds a number, each with its name in the error.
    #[test]
    fn glyph_layers_hold_finite_numbers_only() {
        type Put = fn(&mut GlyphLayer, f64);
        let places: [(&str, Put); 13] = [
            ("width", |l, v| l.width = v),
            ("height", |l, v| l.height = v),
            ("a coordinate of a point", |l, v| {
                l.contours.push(Contour::new(vec![Point::new(v, 0.0, L)]));
            }),
            ("a coordinate of a point", |l, v| {
                l.contours.push(Contour::new(vec![Point::new(0.0, v, L)]));
            }),
            ("a number in the transform of a component", |l, v| {
                l.components.push(Component {
                    base: Name::new("B").unwrap(),
                    transform: moved_by(v),
                    identifier: None,
                    lib: None,
                });
            }),
            ("a coordinate of an anchor", |l, v| {
                l.anchors.push(Anchor {
                    x: 0.0,
                    y: v,
                    name: None,
                    color: None,
                    identifier: None,
                    lib: None,
                });
            }),
            ("a number of a guideline", |l, v| {
                l.guidelines.push(vertical(v))
            }),
            ("a number of a guideline", |l, v| {
                let line = Line::Horizontal(v);
                l.guidelines.push(Guideline {
                    line,
                    ..vertical(0.0)
                });
            }),
            ("a number of a guideline", |l, v| {
                let (x, y, degrees) = (0.0, 0.0, v);
                let line = Line::Angle { x, y, degrees };
                l.guidelines.push(Guideline {
                    line,
                    ..vertical(0.0)
                });
            }),
            ("a number in the transform of the image", |l, v| {
                l.image = Some(crate::Image {
                    file_name: "a.png".into(),
                    color: None,
                    transform: moved_by(v),
                });
            }),
            ("a number in the lib", |l, v| l.lib = lib_with(v)),
            ("a number in the lib of an object", |l, v| {
                let (identifier, lib) = (id("g"), Some(lib_with(v)));
                l.guidelines.push(Guideline {
                    identifier,
                    lib,
                    ..vertical(0.0)
                });
            }),
            ("a number in the lib of an object", |l, v| {
                let mut contour = Contour::new(vec![Point::new(0.0, 0.0, L)]);
                contour.points[0].identifier = id("p");
                contour.points[0].lib = Some(lib_with(v));
                l.contours.push(contour);
            }),
        ];
        let glyph = Name::new("A").unwrap();
        for (place, put) in places {
            let check =
                |value| check_glyph_layer(&glyph, LayerId(1), &layer_with(|l| put(l, value)));
            assert_eq!(check(1.5), Ok(()), "{place}");
            for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
                let message = check(value).unwrap_err().to_string();
                let end = format!(", {place} must be a finite number");
                assert!(message.ends_with(&end), "{message}");
                assert!(message.contains('A'), "{message}");
            }
        }
    }

    #[test]
    fn font_info_holds_finite_numbers_only() {
        type Put = fn(&mut FontInfo, f64);
        let places: [(&str, Put); 4] = [
            ("ascender", |i, v| {
                i.fields.insert("ascender".into(), LibValue::Real(v));
            }),
            ("postscriptBlueValues", |i, v| {
                let list = LibValue::Array(vec![LibValue::Real(0.0), LibValue::Real(v)]);
                i.fields.insert("postscriptBlueValues".into(), list);
            }),
            ("a number of a guideline", |i, v| {
                i.guidelines = Some(vec![vertical(v)])
            }),
            ("a number in the lib of a guideline", |i, v| {
                let (identifier, lib) = (id("g"), Some(lib_with(v)));
                i.guidelines = Some(vec![Guideline {
                    identifier,
                    lib,
                    ..vertical(0.0)
                }]);
            }),
        ];
        for (place, put) in places {
            let check = |value| {
                let mut info = FontInfo::default();
                put(&mut info, value);
                check_font_info(SourceId(0), &info)
            };
            assert_eq!(check(-12.5), Ok(()), "{place}");
            for value in [f64::NAN, f64::INFINITY] {
                let message = check(value).unwrap_err().to_string();
                let end = format!(", {place} must be a finite number");
                assert!(message.ends_with(&end), "{message}");
            }
        }
    }
}
