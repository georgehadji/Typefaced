//! Cubic source outlines for the OTF transplant: every glyph of a UFO's default layer,
//! components decomposed through their transforms, keyed by the glyph name fontc
//! writes into the font.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

use kurbo::{Affine, BezPath};
use norad::{Contour, DataRequest, Font, Glyph, Layer, Plist, PointType};

use crate::CompileError;

/// Deeper component nesting is refused (it would only come from a broken source).
const MAX_COMPONENT_DEPTH: usize = 64;
/// The most path elements one decomposed glyph may hold: components that reuse each
/// other can multiply an outline exponentially. A charstring (at most 65535 bytes, and
/// about 2 or more per element) could not hold many more anyway.
const MAX_ELEMENTS: usize = 1 << 16;
const NOTDEF: &str = ".notdef";

/// Decomposed cubic outlines by glyph name. Every component is replaced by its base
/// glyph's contours, transformed (contours reversed when the transform mirrors), so no
/// seac accents or components reach the CFF writer.
#[derive(Debug, Clone, Default)]
pub struct SourceOutlines {
    paths: HashMap<String, BezPath>,
}

impl SourceOutlines {
    /// Reads every glyph of the UFO's default layer. Glyphs are keyed by the names
    /// fontc gives them with its default options: the `public.postscriptNames`
    /// production names (characters other than `A–Z a–z 0–9 . _` removed), unless the
    /// lib sets `com.github.googlei18n.ufo2ft.useProductionNames` to false.
    pub fn from_ufo(ufo: &Path) -> Result<Self, CompileError> {
        let request = DataRequest::none().default_layer(true).lib(true);
        let font = Font::load_requested_data(ufo, request)?;
        Self::from_font(&font)
    }

    fn from_font(font: &Font) -> Result<Self, CompileError> {
        let layer = font.default_layer();
        let rename = production_names(&font.lib);
        let skipped = skipped_glyphs(&font.lib);
        let mut decomposer = Decomposer {
            layer,
            done: HashMap::new(),
            active: Vec::new(),
        };
        let mut outlines = HashMap::new();
        for glyph in layer.iter() {
            outlines.insert(glyph.name().as_str(), decomposer.outline(glyph)?);
        }
        // fontc leaves these glyphs out of the font (they stay component bases).
        outlines.retain(|name, _| !skipped.contains(*name));
        let order = glyph_order(&font.lib, outlines.keys().copied().collect());
        let names = final_names(&order, rename.as_ref());
        let paths = names
            .into_iter()
            .zip(order)
            .filter_map(|(name, glyph)| Some((name, outlines.remove(glyph)?)))
            .collect();
        Ok(Self { paths })
    }

    /// The outline of the glyph with this (production) name.
    pub fn get(&self, name: &str) -> Option<&BezPath> {
        self.paths.get(name)
    }

    /// Every glyph name and outline, in no particular order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &BezPath)> {
        self.paths.iter().map(|(name, path)| (name.as_str(), path))
    }
}

/// Outlines from another source than a UFO: (glyph name, decomposed cubic outline).
impl FromIterator<(String, BezPath)> for SourceOutlines {
    fn from_iter<I: IntoIterator<Item = (String, BezPath)>>(iter: I) -> Self {
        Self {
            paths: iter.into_iter().collect(),
        }
    }
}

/// The rename map fontc applies (ufo2fontir `postscript_names`, fontbe `post`).
fn production_names(lib: &Plist) -> Option<HashMap<String, String>> {
    let wanted = lib
        .get("com.github.googlei18n.ufo2ft.useProductionNames")
        .and_then(|v| v.as_boolean())
        .unwrap_or(true);
    let names = lib.get("public.postscriptNames")?.as_dictionary()?;
    wanted.then(|| {
        names
            .iter()
            .filter_map(|(glyph, ps)| Some((glyph.clone(), ps.as_string()?.to_owned())))
            .collect()
    })
}

/// The glyphs in the order of the font: `.notdef` (made by fontc when the source has none),
/// those `public.glyphOrder` lists, then the rest by name.
fn glyph_order<'a>(lib: &'a Plist, mut left: BTreeSet<&'a str>) -> Vec<&'a str> {
    left.remove(NOTDEF);
    let mut order = vec![NOTDEF];
    let listed = lib.get("public.glyphOrder").and_then(|v| v.as_array());
    let listed = listed.into_iter().flatten().filter_map(|v| v.as_string());
    order.extend(listed.filter(|name| left.remove(name)));
    order.extend(left);
    order
}

/// The names in the font of the glyphs in `order`. A name that is taken gets a number, which
/// follows from the order (fontbe `post`).
fn final_names(order: &[&str], rename: Option<&HashMap<String, String>>) -> Vec<String> {
    let Some(rename) = rename else {
        return order.iter().map(|name| (*name).to_owned()).collect();
    };
    // For each name given so far, the number to try next.
    let mut next: HashMap<String, usize> = HashMap::new();
    let mut names = Vec::with_capacity(order.len());
    for glyph in order {
        let mut name = rename.get(*glyph).map_or(*glyph, String::as_str).to_owned();
        name.retain(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_');
        if let Some(&(mut number)) = next.get(&name) {
            while next.contains_key(&format!("{name}.{number}")) {
                number += 1;
            }
            next.insert(name.clone(), number + 1);
            name = format!("{name}.{number}");
        }
        next.insert(name.clone(), 1);
        names.push(name);
    }
    names
}

/// The glyphs fontc leaves out of the font (`public.skipExportGlyphs`).
fn skipped_glyphs(lib: &Plist) -> HashSet<String> {
    lib.get("public.skipExportGlyphs")
        .and_then(|v| v.as_array())
        .map(|names| {
            names
                .iter()
                .filter_map(|n| Some(n.as_string()?.to_owned()))
                .collect()
        })
        .unwrap_or_default()
}

/// Decomposes glyphs once each: a base used by many composites is not redone.
struct Decomposer<'a> {
    layer: &'a Layer,
    done: HashMap<&'a str, BezPath>,
    /// The glyphs being decomposed, outermost first: a repeat is a cycle.
    active: Vec<&'a str>,
}

impl<'a> Decomposer<'a> {
    /// The glyph's contours followed by its components' outlines, recursively.
    fn outline(&mut self, glyph: &'a Glyph) -> Result<BezPath, CompileError> {
        let name = glyph.name().as_str();
        if let Some(path) = self.done.get(name) {
            return Ok(path.clone());
        }
        let error = |reason: String| CompileError::Outline {
            glyph: name.to_owned(),
            reason,
        };
        if self.active.contains(&name) || self.active.len() > MAX_COMPONENT_DEPTH {
            return Err(error("components nest too deeply or form a cycle".into()));
        }
        self.active.push(name);
        let mut path = BezPath::new();
        for contour in &glyph.contours {
            path.extend(contour_path(contour).map_err(error)?);
        }
        for component in &glyph.components {
            let base_name = component.base.as_str();
            let base = self
                .layer
                .get_glyph(base_name)
                .ok_or_else(|| error(format!("component base {base_name:?} is missing")))?;
            let transform = Affine::from(component.transform);
            let outline = transform * self.outline(base)?;
            // A mirroring transform reverses the direction; flip it back (as fontc does).
            if transform.determinant() < 0.0 {
                path.extend(outline.reverse_subpaths());
            } else {
                path.extend(outline);
            }
            if path.elements().len() > MAX_ELEMENTS {
                return Err(error(format!(
                    "the decomposed outline has more than {MAX_ELEMENTS} elements"
                )));
            }
        }
        self.active.pop();
        self.done.insert(name, path.clone());
        Ok(path)
    }
}

fn contour_path(contour: &Contour) -> Result<BezPath, String> {
    if !contour.is_closed() {
        return Err("open contour: CFF closes every contour".into());
    }
    // norad turns such a contour (valid in TrueType) into a bare move: it would vanish.
    if !contour.points.is_empty() && contour.points.iter().all(|p| p.typ == PointType::OffCurve) {
        return Err("a contour without on-curve points is not supported".into());
    }
    contour.to_kurbo().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::Point;
    use norad::{AffineTransform, Component, Contour, ContourPoint, Name, PointType};

    fn point(x: f64, y: f64, typ: PointType) -> ContourPoint {
        ContourPoint::new(x, y, typ, false, None, None)
    }

    /// A closed triangle, counter-clockwise.
    fn triangle() -> Contour {
        Contour::new(
            vec![
                point(0.0, 0.0, PointType::Line),
                point(100.0, 0.0, PointType::Line),
                point(50.0, 100.0, PointType::Line),
            ],
            None,
        )
    }

    fn glyph(name: &str, contours: Vec<Contour>, components: Vec<Component>) -> Glyph {
        let mut glyph = Glyph::new(name);
        glyph.contours = contours;
        glyph.components = components;
        glyph
    }

    fn component(base: &str, transform: AffineTransform) -> Component {
        Component::new(Name::new(base).unwrap(), transform, None)
    }

    fn font(glyphs: Vec<Glyph>) -> Font {
        let mut font = Font::new();
        for glyph in glyphs {
            font.default_layer_mut().insert_glyph(glyph);
        }
        font
    }

    fn translate(x: f64, y: f64) -> AffineTransform {
        AffineTransform {
            x_offset: x,
            y_offset: y,
            ..AffineTransform::default()
        }
    }

    fn signed_area(path: &BezPath) -> f64 {
        kurbo::Shape::area(path)
    }

    #[test]
    fn a_component_is_its_base_moved_by_the_offset() {
        let font = font(vec![
            glyph("base", vec![triangle()], vec![]),
            glyph(
                "composite",
                vec![],
                vec![component("base", translate(10.0, 20.0))],
            ),
        ]);

        let outlines = SourceOutlines::from_font(&font).unwrap();

        let base = outlines.get("base").unwrap();
        let composite = outlines.get("composite").unwrap();
        assert_eq!(Affine::translate((10.0, 20.0)) * base, *composite);
    }

    #[test]
    fn nested_components_are_decomposed_through_both_transforms() {
        let scale = AffineTransform {
            x_scale: 2.0,
            y_scale: 2.0,
            ..AffineTransform::default()
        };
        let font = font(vec![
            glyph("base", vec![triangle()], vec![]),
            glyph("middle", vec![], vec![component("base", scale)]),
            glyph(
                "top",
                vec![triangle()],
                vec![component("middle", translate(5.0, 0.0))],
            ),
        ]);

        let outlines = SourceOutlines::from_font(&font).unwrap();

        let top = outlines.get("top").unwrap();
        let points: Vec<Point> = top
            .elements()
            .iter()
            .filter_map(|el| el.end_point())
            .collect();
        // Own contour first, then the component: (50, 100) scaled by 2, moved by 5.
        assert_eq!(points.len(), 8);
        assert!(points.contains(&Point::new(105.0, 200.0)));
    }

    #[test]
    fn a_mirroring_component_keeps_the_contour_direction() {
        let mirror = AffineTransform {
            x_scale: -1.0,
            ..AffineTransform::default()
        };
        let font = font(vec![
            glyph("base", vec![triangle()], vec![]),
            glyph("mirrored", vec![], vec![component("base", mirror)]),
        ]);

        let outlines = SourceOutlines::from_font(&font).unwrap();

        // Mirroring alone flips the sign of the signed area; reversing flips it back.
        let base_area = signed_area(outlines.get("base").unwrap());
        let mirrored_area = signed_area(outlines.get("mirrored").unwrap());
        assert_ne!(base_area, 0.0);
        assert_eq!(mirrored_area, base_area);
    }

    #[test]
    fn production_names_are_applied_and_cleaned_like_fontc() {
        let mut font = font(vec![
            glyph("Delta", vec![triangle()], vec![]),
            glyph("a-b", vec![], vec![]),
            glyph("kept", vec![], vec![]),
        ]);
        let mut names = Plist::new();
        names.insert("Delta".into(), "uni0394".into());
        names.insert("a-b".into(), "a-b".into());
        font.lib
            .insert("public.postscriptNames".into(), names.into());

        let outlines = SourceOutlines::from_font(&font).unwrap();

        let mut keys: Vec<&str> = outlines.iter().map(|(name, _)| name).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["ab", "kept", "uni0394"]);
    }

    #[test]
    fn production_names_can_be_turned_off() {
        let mut font = font(vec![glyph("Delta", vec![], vec![])]);
        let mut names = Plist::new();
        names.insert("Delta".into(), "uni0394".into());
        font.lib
            .insert("public.postscriptNames".into(), names.into());
        font.lib.insert(
            "com.github.googlei18n.ufo2ft.useProductionNames".into(),
            false.into(),
        );

        let outlines = SourceOutlines::from_font(&font).unwrap();

        assert!(outlines.get("Delta").is_some());
    }

    #[test]
    fn a_production_name_that_is_taken_gets_a_number_in_glyph_order() {
        let mut font = font(vec![
            glyph("a", vec![triangle()], vec![]),
            glyph("b", vec![], vec![]),
            glyph("same.1", vec![], vec![]),
        ]);
        let mut names = Plist::new();
        names.insert("a".into(), "same".into());
        names.insert("b".into(), "same".into());
        let order = ["same.1", "gone", "b"].map(plist::Value::from);
        font.lib
            .insert("public.glyphOrder".into(), order.to_vec().into());
        font.lib
            .insert("public.postscriptNames".into(), names.into());

        let outlines = SourceOutlines::from_font(&font).unwrap();

        // `b` comes first, and `same.1` is taken.
        assert_eq!(outlines.iter().count(), 3);
        assert!(outlines.get("same").unwrap().elements().is_empty());
        assert!(!outlines.get("same.2").unwrap().elements().is_empty());
    }

    fn outline_error(glyphs: Vec<Glyph>) -> String {
        match SourceOutlines::from_font(&font(glyphs)) {
            Err(err @ CompileError::Outline { .. }) => err.to_string(),
            other => format!("expected an outline error, got {other:?}"),
        }
    }

    #[test]
    fn a_missing_component_base_is_an_error() {
        let message = outline_error(vec![glyph(
            "a",
            vec![],
            vec![component("nowhere", translate(0.0, 0.0))],
        )]);

        assert!(message.contains("\"nowhere\" is missing"), "{message}");
    }

    #[test]
    fn a_component_cycle_is_an_error() {
        let message = outline_error(vec![
            glyph("a", vec![], vec![component("b", translate(0.0, 0.0))]),
            glyph("b", vec![], vec![component("a", translate(0.0, 0.0))]),
        ]);

        assert!(message.contains("cycle"), "{message}");
    }

    #[test]
    fn an_open_contour_is_an_error() {
        let open = Contour::new(
            vec![
                point(0.0, 0.0, PointType::Move),
                point(10.0, 0.0, PointType::Line),
            ],
            None,
        );

        let message = outline_error(vec![glyph("a", vec![open], vec![])]);

        assert!(message.contains("open contour"), "{message}");
    }

    #[test]
    fn components_that_multiply_beyond_the_element_limit_are_an_error() {
        // g1 uses g0 twice, g2 uses g1 twice…: g24 would hold 2^24 triangles.
        let mut glyphs = vec![glyph("g0", vec![triangle()], vec![])];
        for i in 1..=24 {
            let base = format!("g{}", i - 1);
            glyphs.push(glyph(
                &format!("g{i}"),
                vec![],
                vec![
                    component(&base, translate(0.0, 0.0)),
                    component(&base, translate(1.0, 0.0)),
                ],
            ));
        }

        let message = outline_error(glyphs);

        assert!(message.contains("elements"), "{message}");
    }

    #[test]
    fn a_contour_without_on_curve_points_is_an_error() {
        // A valid TrueType-style quadratic contour that norad turns into a bare move.
        let off_curve_only = Contour::new(
            vec![
                point(0.0, 0.0, PointType::OffCurve),
                point(100.0, 0.0, PointType::OffCurve),
                point(100.0, 100.0, PointType::OffCurve),
            ],
            None,
        );

        let message = outline_error(vec![glyph("o", vec![off_curve_only], vec![])]);

        assert!(message.contains("on-curve"), "{message}");
    }

    #[test]
    fn glyphs_fontc_does_not_export_are_bases_but_not_outlines() {
        let mut font = font(vec![
            glyph("a.draft", vec![triangle()], vec![]),
            glyph("a", vec![], vec![component("a.draft", translate(0.0, 0.0))]),
        ]);
        let mut names = Plist::new();
        names.insert("a.draft".into(), "a".into());
        font.lib
            .insert("public.postscriptNames".into(), names.into());
        font.lib.insert(
            "public.skipExportGlyphs".into(),
            vec!["a.draft".into()].into(),
        );

        let outlines = SourceOutlines::from_font(&font).unwrap();

        let keys: Vec<&str> = outlines.iter().map(|(name, _)| name).collect();
        assert_eq!(keys, ["a"]);
        assert_ne!(signed_area(outlines.get("a").unwrap()), 0.0);
    }

    #[test]
    fn a_contour_norad_cannot_convert_is_an_error() {
        let bad = Contour::new(vec![point(0.0, 0.0, PointType::Curve)], None);

        let message = outline_error(vec![glyph("a", vec![bad], vec![])]);

        assert!(message.starts_with("glyph \"a\""), "{message}");
    }
}
