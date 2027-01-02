//! Components into contours, and components of components into plain ones.

use kurbo::{Affine, Rect, Shape};
use tf_model::{Component, Contour, Font, Glyph, GlyphId, GlyphLayer, LayerId};

use crate::outline::{affine, placed, to_path, transform};
use crate::{Changed, OpError, edit_layers, export_layers};

/// Deeper nesting is refused: it would only come from a broken source.
const MAX_DEPTH: usize = 64;
/// The most points and components one glyph may expand to. Components that reuse each other
/// can multiply an outline exponentially; no glyph in a font holds this many points.
const MAX_SIZE: usize = 1 << 16;

/// Which components [`decompose`] replaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComponentPolicy {
    /// None.
    Keep,
    /// Components of components: afterwards no component names a glyph that has components.
    /// A component whose base has contours and components turns into both.
    DecomposeNested,
    /// Those of glyphs that also have contours.
    DecomposeMixed,
    /// All (the CFF flavour: no `seac`, ADR-0007).
    DecomposeAll,
}

/// Replaces components as `policy` says. The drawing stays the same; contours that a
/// transform mirrors are reversed, so that they keep their direction.
///
/// A glyph changes in all its layers or in none, so masters stay compatible. A component whose
/// base glyph does not exist is an error only where it would have to be replaced.
pub fn decompose(font: &Font, policy: ComponentPolicy) -> Result<Changed, OpError> {
    let all = policy != ComponentPolicy::DecomposeNested;
    let composites = Composites::of(font);
    edit_layers(font, |glyph, id, layer| {
        let wanted = match policy {
            ComponentPolicy::Keep => false,
            ComponentPolicy::DecomposeNested => composites.any_layer(glyph, |layer| {
                let mut bases = layer.components.iter().map(|c| c.base.as_str());
                bases.any(|base| composites.contains(font.glyphs().id_of(base)))
            }),
            ComponentPolicy::DecomposeMixed => composites.any_layer(glyph, |layer| {
                !layer.contours.is_empty() && !layer.components.is_empty()
            }),
            ComponentPolicy::DecomposeAll => true,
        };
        if !wanted || layer.components.is_empty() {
            return Ok(None);
        }
        let mut expansion = Expansion::new(font, &composites, glyph, id, all);
        for component in &layer.components {
            expansion.add(component, Affine::IDENTITY)?;
        }
        let mut new = layer.clone();
        new.contours.extend(expansion.contours);
        new.components = expansion.components;
        Ok(Some(new))
    })
}

/// The contours that `component` of `glyph` draws in `layer`.
pub fn drawn(
    font: &Font,
    composites: &Composites,
    glyph: &Glyph,
    layer: LayerId,
    component: &Component,
) -> Result<Vec<Contour>, OpError> {
    let mut expansion = Expansion::new(font, composites, glyph, layer, true);
    expansion.add(component, Affine::IDENTITY)?;
    Ok(expansion.contours)
}

/// The box around the curves that `layer` of `glyph` draws, components included; `None` if it
/// draws nothing.
pub fn layer_bounds(font: &Font, glyph: &Glyph, layer: LayerId) -> Result<Option<Rect>, OpError> {
    let Some(data) = glyph.layers.get(&layer) else {
        return Ok(None);
    };
    // Only asked when some components stay, and here none do.
    let composites = Composites {
        layers: Default::default(),
        glyphs: Default::default(),
    };
    let mut expansion = Expansion::new(font, &composites, glyph, layer, true);
    for component in &data.components {
        expansion.add(component, Affine::IDENTITY)?;
    }
    let path = to_path(data.contours.iter().chain(&expansion.contours));
    Ok((!path.is_empty()).then(|| path.bounding_box()))
}

/// The glyphs with components in a layer that reaches a font.
pub struct Composites {
    layers: std::collections::BTreeSet<LayerId>,
    glyphs: std::collections::BTreeSet<GlyphId>,
}

impl Composites {
    pub fn of(font: &Font) -> Self {
        let mut composites = Self {
            layers: export_layers(font),
            glyphs: Default::default(),
        };
        composites.glyphs = font
            .glyphs()
            .iter()
            .filter(|(_, glyph)| composites.any_layer(glyph, |l| !l.components.is_empty()))
            .map(|(id, _)| id)
            .collect();
        composites
    }

    fn any_layer(&self, glyph: &Glyph, test: impl Fn(&GlyphLayer) -> bool) -> bool {
        let mut layers = glyph.layers.iter();
        layers.any(|(id, layer)| self.layers.contains(id) && test(layer))
    }

    fn contains(&self, glyph: Option<GlyphId>) -> bool {
        glyph.is_some_and(|id| self.glyphs.contains(&id))
    }
}

/// What the components of one glyph layer turn into.
struct Expansion<'a> {
    font: &'a Font,
    composites: &'a Composites,
    glyph: &'a Glyph,
    layer: LayerId,
    /// Whether components of plain glyphs are replaced too.
    all: bool,
    /// The glyphs being expanded, outermost first: a repeat is a cycle.
    active: Vec<&'a str>,
    size: usize,
    contours: Vec<Contour>,
    components: Vec<Component>,
}

impl<'a> Expansion<'a> {
    fn new(
        font: &'a Font,
        composites: &'a Composites,
        glyph: &'a Glyph,
        layer: LayerId,
        all: bool,
    ) -> Self {
        Self {
            font,
            composites,
            glyph,
            layer,
            all,
            active: vec![glyph.name.as_str()],
            size: 0,
            contours: Vec::new(),
            components: Vec::new(),
        }
    }

    /// Adds `component`, which sits in a glyph that is itself placed by `outer`.
    fn add(&mut self, component: &'a Component, outer: Affine) -> Result<(), OpError> {
        self.grow(1)?;
        let name = component.base.as_str();
        let id = self.font.glyphs().id_of(name);
        let place = outer * affine(&component.transform);
        if !self.all && !self.composites.contains(id) {
            self.components.push(if self.active.len() == 1 {
                component.clone()
            } else {
                Component {
                    base: component.base.clone(),
                    transform: transform(place),
                    identifier: None,
                    lib: None,
                }
            });
            return Ok(());
        }
        if self.active.contains(&name) || self.active.len() > MAX_DEPTH {
            return Err(OpError::ComponentCycle {
                glyph: self.glyph.name.clone(),
            });
        }
        let base = id
            .and_then(|id| self.font.glyph(id)?.layers.get(&self.layer))
            .ok_or_else(|| OpError::MissingBase {
                glyph: self.glyph.name.clone(),
                layer: self.layer,
                base: component.base.clone(),
            })?;
        self.grow(base.contours.iter().map(|c| c.points.len()).sum())?;
        let contours = base.contours.iter().map(|c| placed(c, place));
        self.contours.extend(contours);
        self.active.push(name);
        for inner in &base.components {
            self.add(inner, place)?;
        }
        self.active.pop();
        Ok(())
    }

    fn grow(&mut self, by: usize) -> Result<(), OpError> {
        self.size += by;
        if self.size > MAX_SIZE {
            return Err(OpError::TooLarge {
                glyph: self.glyph.name.clone(),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::ComponentPolicy::*;
    use super::*;
    use crate::test_fonts::{
        component, coords, font, get, id, layer, mirror, name, one_layer, scale, shift, square,
    };
    use tf_model::{Identifier, Transform};

    fn area(layer: &GlyphLayer) -> f64 {
        to_path(&layer.contours).area()
    }

    /// `a` is plain, `b` holds `a`, `c` holds `b` and `a`, `d` has a contour and `b`, and `e`
    /// holds `d`.
    fn family() -> Font {
        one_layer(vec![
            ("a", layer(vec![square(0.0, 0.0, 10.0)], vec![])),
            ("b", layer(vec![], vec![component("a", shift(100.0, 0.0))])),
            (
                "c",
                layer(
                    vec![],
                    vec![component("b", scale(2.0)), component("a", shift(0.0, 7.0))],
                ),
            ),
            (
                "d",
                layer(
                    vec![square(0.0, 50.0, 5.0)],
                    vec![component("b", shift(1.0, 1.0))],
                ),
            ),
            ("e", layer(vec![], vec![component("d", mirror())])),
        ])
    }

    fn changed(policy: ComponentPolicy) -> (Font, Vec<String>) {
        let out = decompose(&family(), policy).unwrap();
        let names = out.glyphs.iter().map(|&id| out.font.glyph(id).unwrap());
        let names = names.map(|g| g.name.as_str().to_owned()).collect();
        (out.font, names)
    }

    #[test]
    fn the_bounds_of_a_layer_cover_its_contours_and_placed_components() {
        let font = one_layer(vec![
            ("a", layer(vec![square(0.0, 0.0, 10.0)], vec![])),
            (
                "b",
                layer(
                    vec![square(-5.0, 0.0, 5.0)],
                    vec![component("a", shift(100.0, 20.0))],
                ),
            ),
            ("space", layer(vec![], vec![])),
            (
                "loop",
                layer(vec![], vec![component("loop", shift(0.0, 0.0))]),
            ),
        ]);
        let bounds =
            |n: &str, layer| layer_bounds(&font, font.glyph(id(&font, n)).unwrap(), LayerId(layer));
        assert_eq!(
            bounds("b", 0).unwrap(),
            Some(Rect::new(-5.0, 0.0, 110.0, 30.0))
        );
        assert_eq!(bounds("space", 0).unwrap(), None);
        assert_eq!(bounds("b", 9).unwrap(), None);
        assert!(matches!(
            bounds("loop", 0),
            Err(OpError::ComponentCycle { .. })
        ));
    }

    #[test]
    fn keep_changes_nothing() {
        let (font, names) = changed(Keep);
        assert!(names.is_empty());
        assert_eq!(font, family());
    }

    #[test]
    fn nested_components_become_components_of_plain_glyphs() {
        let (font, names) = changed(DecomposeNested);
        assert_eq!(names, ["c", "d", "e"]);
        let scaled = Transform {
            x_offset: 200.0,
            ..scale(2.0)
        };
        assert_eq!(
            get(&font, "c").components,
            [component("a", scaled), component("a", shift(0.0, 7.0))]
        );
        assert!(get(&font, "c").contours.is_empty());
        assert_eq!(
            get(&font, "d").components,
            [component("a", shift(101.0, 1.0))]
        );
        assert_eq!(get(&font, "d").contours.len(), 1);
        // The base `d` has a contour of its own, which has to move along.
        let e = get(&font, "e");
        assert_eq!((e.contours.len(), e.components.len()), (1, 1));
        assert_eq!(e.components[0].transform.x_scale, -1.0);
        assert_eq!(e.components[0].transform.x_offset, -101.0);
    }

    #[test]
    fn mixed_glyphs_become_contours() {
        let (font, names) = changed(DecomposeMixed);
        assert_eq!(names, ["d"]);
        let d = get(&font, "d");
        assert!(d.components.is_empty());
        assert_eq!(coords(&d.contours[0])[0], (0.0, 50.0));
        assert_eq!(coords(&d.contours[1])[0], (101.0, 1.0));
    }

    #[test]
    fn everything_becomes_contours_through_every_transform() {
        let (font, names) = changed(DecomposeAll);
        assert_eq!(names, ["b", "c", "d", "e"]);
        let c = get(&font, "c");
        assert_eq!(coords(&c.contours[0])[2], (220.0, 20.0));
        assert_eq!(area(c), 500.0);
        // Mirrored, but still counter-clockwise.
        let e = get(&font, "e");
        assert_eq!(area(e), 125.0);
        assert_eq!(coords(&e.contours[1])[0], (-101.0, 1.0));
        assert!(
            font.glyphs()
                .iter()
                .all(|(_, g)| g.layers.values().all(|l| l.components.is_empty()))
        );
    }

    #[test]
    fn a_double_mirror_does_not_reverse() {
        let font = one_layer(vec![
            ("a", layer(vec![square(1.0, 1.0, 10.0)], vec![])),
            ("b", layer(vec![], vec![component("a", mirror())])),
            ("c", layer(vec![], vec![component("b", mirror())])),
        ]);
        let out = decompose(&font, DecomposeAll).unwrap().font;
        assert_eq!(get(&out, "c").contours, [square(1.0, 1.0, 10.0)]);
    }

    #[test]
    fn identifiers_stay_with_their_glyph() {
        let ident = |s: &str| Some(Identifier::new(s).unwrap());
        let mut contour = square(0.0, 0.0, 10.0);
        contour.identifier = ident("contour");
        contour.points[0].identifier = ident("point");
        contour.points[0].name = Some(name("corner"));
        let mut own = component("a", shift(0.0, 0.0));
        own.identifier = ident("own");
        let font = one_layer(vec![
            ("a", layer(vec![contour], vec![])),
            (
                "b",
                layer(
                    vec![],
                    vec![own.clone(), own.clone()].into_iter().take(1).collect(),
                ),
            ),
            (
                "c",
                layer(vec![], vec![component("b", shift(1.0, 0.0)), own]),
            ),
        ]);
        let all = decompose(&font, DecomposeAll).unwrap().font;
        let c = get(&all, "c");
        assert_eq!(c.contours.len(), 2);
        assert_eq!(c.contours[0].identifier, None);
        assert_eq!(c.contours[0].points[0].identifier, None);
        assert_eq!(c.contours[0].points[0].name, Some(name("corner")));
        let nested = decompose(&font, DecomposeNested).unwrap().font;
        let c = get(&nested, "c");
        assert_eq!(c.components[0].identifier, None);
        assert_eq!(c.components[1].identifier, ident("own"));
    }

    #[test]
    fn a_cycle_is_refused() {
        let font = one_layer(vec![
            (
                "a",
                layer(vec![square(0.0, 0.0, 1.0)], vec![component("b", mirror())]),
            ),
            ("b", layer(vec![], vec![component("a", mirror())])),
        ]);
        for policy in [DecomposeNested, DecomposeMixed, DecomposeAll] {
            assert_eq!(
                decompose(&font, policy),
                Err(OpError::ComponentCycle { glyph: name("a") })
            );
        }
        assert!(decompose(&font, Keep).is_ok());
    }

    #[test]
    fn a_missing_base_is_an_error_only_where_it_is_needed() {
        let font = one_layer(vec![(
            "a",
            layer(vec![], vec![component("none", mirror())]),
        )]);
        assert!(decompose(&font, DecomposeNested).unwrap().glyphs.is_empty());
        let error = decompose(&font, DecomposeAll).unwrap_err();
        assert_eq!(
            error.to_string(),
            "glyph a, LayerId#0: the component base none is missing"
        );
    }

    #[test]
    fn components_that_multiply_are_refused() {
        // Each glyph holds the one before twice: 2^40 components, also without any point.
        for contours in [vec![], vec![square(0.0, 0.0, 1.0)]] {
            let mut glyphs = vec![("g0".to_owned(), layer(contours, vec![]))];
            for i in 1..=40 {
                let base = component(&format!("g{}", i - 1), shift(1.0, 0.0));
                glyphs.push((format!("g{i}"), layer(vec![], vec![base.clone(), base])));
            }
            let font = one_layer(glyphs);
            for policy in [DecomposeNested, DecomposeAll] {
                let error = decompose(&font, policy).unwrap_err();
                assert!(matches!(error, OpError::TooLarge { .. }), "{error}");
            }
        }
    }

    #[test]
    fn a_coordinate_that_overflows_is_an_error() {
        let font = one_layer(vec![
            ("a", layer(vec![square(1e300, 0.0, 1.0)], vec![])),
            ("b", layer(vec![], vec![component("a", scale(1e300))])),
        ]);
        let error = decompose(&font, DecomposeAll).unwrap_err();
        assert!(matches!(error, OpError::Model(_)), "{error}");
    }

    #[test]
    fn masters_change_together() {
        // `b` is mixed in the first master only; `base` is a composite in the second only.
        let plain = || layer(vec![square(0.0, 0.0, 10.0)], vec![]);
        let uses = |base| layer(vec![], vec![component(base, shift(5.0, 0.0))]);
        let mut mixed = uses("a");
        mixed.contours.push(square(50.0, 0.0, 10.0));
        let font = font(
            2,
            vec![
                ("a".into(), vec![plain(), plain()]),
                ("b".into(), vec![mixed, uses("a")]),
                ("base".into(), vec![plain(), uses("a")]),
                ("c".into(), vec![uses("base"), uses("base")]),
            ],
        );
        let second = |f: &Font, n| f.glyph(id(f, n)).unwrap().layers[&LayerId(1)].clone();
        let out = decompose(&font, DecomposeMixed).unwrap().font;
        assert!(get(&out, "b").components.is_empty());
        assert!(second(&out, "b").components.is_empty());
        let out = decompose(&font, DecomposeNested).unwrap().font;
        assert_eq!(get(&out, "c").contours.len(), 1);
        assert_eq!(
            second(&out, "c").components,
            [component("a", shift(10.0, 0.0))]
        );
    }
}
