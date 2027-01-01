//! Overlap removal through a [`BooleanEngine`].

use kurbo::{BezPath, Rect, Shape};
use tf_geometry::{BooleanEngine, BooleanError};
use tf_model::{Font, GlyphLayer};

use crate::decompose::{Composites, drawn};
use crate::outline::{from_path, to_path};
use crate::{Changed, OpError, edit_layers};

/// Areas this close, in square font units, count as equal, and smaller overlaps of components
/// as none: coordinates are rounded to whole units in the end.
const AREA: f64 = 0.5;
/// Boxes whose sides are this close, in font units, count as equal.
const SIDE: f64 = 0.5;

/// Removes the overlaps of every glyph, for static fonts.
///
/// Contours are merged within a glyph. A glyph whose components overlap each other or its
/// contours is decomposed first; other components stay, and their bases are cleaned on their
/// own. A glyph without overlaps keeps its contours exactly. One with overlaps gets those of
/// the engine: new plain points, without names, identifiers and smooth marks.
///
/// Pass an engine that checks its results (`tf_boolean::Checked`). When it refuses an outline,
/// for example an open contour, the error names the glyph.
pub fn remove_overlaps<E: BooleanEngine>(font: &Font, engine: &E) -> Result<Changed, OpError> {
    let composites = Composites::of(font);
    edit_layers(font, |glyph, id, layer| {
        let mut contours = layer.contours.clone();
        let mut pieces = vec![to_path(&contours)];
        let mut flat = Vec::new();
        for component in &layer.components {
            let drawn = drawn(font, &composites, glyph, id, component)?;
            pieces.push(to_path(&drawn));
            flat.extend(drawn);
        }
        let decomposed = any_overlap(&pieces, engine);
        if decomposed {
            contours.extend(flat);
        }
        let path = to_path(&contours);
        if !path.is_empty() {
            let clean = engine
                .remove_overlap(&path)
                .map_err(|reason| OpError::Boolean {
                    glyph: glyph.name.clone(),
                    reason,
                })?;
            if !same_contours(&path, &clean) {
                contours = from_path(&clean);
            }
        }
        Ok(Some(GlyphLayer {
            contours,
            components: if decomposed {
                Vec::new()
            } else {
                layer.components.clone()
            },
            ..layer.clone()
        }))
    })
}

/// Whether two of the pieces share an area. An engine that cannot tell counts as yes: the
/// pieces then go through overlap removal together, which reports what is wrong.
fn any_overlap(pieces: &[BezPath], engine: &impl BooleanEngine) -> bool {
    let boxes: Vec<Rect> = pieces.iter().map(Shape::bounding_box).collect();
    (0..pieces.len()).any(|a| {
        (0..a).any(|b| {
            let (one, other) = (&pieces[a], &pieces[b]);
            !one.is_empty()
                && !other.is_empty()
                && boxes[a].intersect(boxes[b]).area() > AREA
                && shares_area(engine.intersection(one, other))
        })
    })
}

fn shares_area(intersection: Result<BezPath, BooleanError>) -> bool {
    intersection.map_or(true, |path| path.area().abs() > AREA)
}

/// Whether overlap removal found nothing to do: `clean` has the contours of `path`, and no
/// area of `path` is covered twice or in both directions.
fn same_contours(path: &BezPath, clean: &BezPath) -> bool {
    let mut rest = measured(path);
    let covered: f64 = rest.iter().map(|(area, _)| area).sum();
    let clean = measured(clean);
    let filled: f64 = clean.iter().map(|(area, _)| area).sum();
    rest.len() == clean.len()
        && (covered.abs() - filled.abs()).abs() < AREA
        && clean.iter().all(|(area, bounds)| {
            let found = rest.iter().position(|(other, other_bounds)| {
                (area.abs() - other.abs()).abs() < AREA && close(bounds, other_bounds)
            });
            found.map(|i| rest.swap_remove(i)).is_some()
        })
}

/// The signed area and the box of every contour.
fn measured(path: &BezPath) -> Vec<(f64, Rect)> {
    path.elements()
        .split_inclusive(|el| matches!(el, kurbo::PathEl::ClosePath))
        .map(|contour| (contour.area(), contour.bounding_box()))
        .collect()
}

fn close(a: &Rect, b: &Rect) -> bool {
    let sides = [a.x0 - b.x0, a.y0 - b.y0, a.x1 - b.x1, a.y1 - b.y1];
    sides.iter().all(|d| d.abs() < SIDE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fonts::{component, get, id, layer, mirror, name, one_layer, shift, square};
    use tf_model::{Contour, Point, PointKind};

    /// Works on boxes: overlap removal gives the box around everything when it is told to
    /// merge, and the intersection is that of the boxes.
    struct Boxes {
        merge: bool,
    }

    impl BooleanEngine for Boxes {
        fn remove_overlap(&self, path: &BezPath) -> Result<BezPath, BooleanError> {
            Ok(if self.merge {
                path.bounding_box().to_path(0.1)
            } else {
                path.clone()
            })
        }
        fn union(&self, _: &BezPath, _: &BezPath) -> Result<BezPath, BooleanError> {
            Err(BooleanError::Unreliable)
        }
        fn intersection(&self, a: &BezPath, b: &BezPath) -> Result<BezPath, BooleanError> {
            let both = a.bounding_box().intersect(b.bounding_box());
            Ok(both.to_path(0.1))
        }
        fn difference(&self, _: &BezPath, _: &BezPath) -> Result<BezPath, BooleanError> {
            Err(BooleanError::Unreliable)
        }
    }

    /// Refuses everything.
    struct Refuses;

    impl BooleanEngine for Refuses {
        fn remove_overlap(&self, _: &BezPath) -> Result<BezPath, BooleanError> {
            Err(BooleanError::Unreliable)
        }
        fn union(&self, _: &BezPath, _: &BezPath) -> Result<BezPath, BooleanError> {
            Err(BooleanError::Unreliable)
        }
        fn intersection(&self, _: &BezPath, _: &BezPath) -> Result<BezPath, BooleanError> {
            Err(BooleanError::Unreliable)
        }
        fn difference(&self, _: &BezPath, _: &BezPath) -> Result<BezPath, BooleanError> {
            Err(BooleanError::Unreliable)
        }
    }

    #[test]
    fn overlapping_contours_are_merged() {
        let font = one_layer(vec![
            (
                "a",
                layer(vec![square(0.0, 0.0, 10.0), square(5.0, 0.0, 10.0)], vec![]),
            ),
            ("space", layer(vec![], vec![])),
        ]);
        let out = remove_overlaps(&font, &Boxes { merge: true }).unwrap();
        assert_eq!(out.glyphs, [id(&font, "a")]);
        let a = get(&out.font, "a");
        assert_eq!(a.contours.len(), 1);
        assert_eq!(to_path(&a.contours).area(), 150.0);
    }

    #[test]
    fn a_glyph_without_overlaps_keeps_its_contours_exactly() {
        let mut contour = square(0.0, 0.0, 10.0);
        contour.points[1].name = Some(name("corner"));
        let font = one_layer(vec![("a", layer(vec![contour], vec![]))]);
        let out = remove_overlaps(&font, &Boxes { merge: true }).unwrap();
        assert!(out.glyphs.is_empty());
        assert_eq!(out.font, font);
    }

    #[test]
    fn overlapping_components_are_decomposed_and_others_stay() {
        let uses = |x| {
            vec![
                component("a", shift(0.0, 0.0)),
                component("a", shift(x, 0.0)),
            ]
        };
        let font = one_layer(vec![
            ("a", layer(vec![square(0.0, 0.0, 10.0)], vec![])),
            ("apart", layer(vec![], uses(50.0))),
            ("touching", layer(vec![], uses(10.0))),
            ("crossing", layer(vec![], uses(5.0))),
            (
                "over-contour",
                layer(
                    vec![square(-5.0, 0.0, 10.0)],
                    vec![component("a", mirror())],
                ),
            ),
            ("beside", layer(vec![square(90.0, 0.0, 10.0)], uses(50.0))),
        ]);
        let out = remove_overlaps(&font, &Boxes { merge: false }).unwrap();
        assert_eq!(
            out.glyphs,
            [id(&font, "crossing"), id(&font, "over-contour")]
        );
        for glyph in ["crossing", "over-contour"] {
            let layer = get(&out.font, glyph);
            assert_eq!((layer.contours.len(), layer.components.len()), (2, 0));
        }
    }

    #[test]
    fn what_the_engine_refuses_names_the_glyph() {
        let a = || ("a", layer(vec![square(0.0, 0.0, 10.0)], vec![]));
        let font = one_layer(vec![a()]);
        let error = remove_overlaps(&font, &Refuses).unwrap_err();
        assert_eq!(
            error,
            OpError::Boolean {
                glyph: name("a"),
                reason: BooleanError::Unreliable
            }
        );
        assert_eq!(
            error.to_string(),
            "glyph a: the shapes could not be combined reliably"
        );
        // Only the composite is refused where its components cannot be compared.
        let twice = vec![component("a", shift(0.0, 0.0)); 2];
        let pieces = [
            to_path([&square(0.0, 0.0, 9.0)]),
            to_path([&square(1.0, 0.0, 9.0)]),
        ];
        assert!(any_overlap(&pieces, &Refuses));
        let font = one_layer(vec![("b", layer(vec![], twice))]);
        assert!(matches!(
            remove_overlaps(&font, &Refuses),
            Err(OpError::MissingBase { .. })
        ));
    }

    #[test]
    fn stray_points_do_not_reach_the_engine() {
        let point = Contour::new(vec![Point::new(3.0, 3.0, PointKind::Move)]);
        let font = one_layer(vec![("a", layer(vec![point], vec![]))]);
        assert!(remove_overlaps(&font, &Refuses).unwrap().glyphs.is_empty());
    }

    #[test]
    fn area_covered_twice_or_both_ways_is_an_overlap() {
        let path = |contours: &[Contour]| to_path(contours);
        let (big, other) = (square(0.0, 0.0, 100.0), square(200.0, 0.0, 100.0));
        let back = crate::outline::reversed(&other);
        let clean = path(&[big.clone(), other.clone()]);
        assert!(same_contours(&clean, &clean));
        assert!(!same_contours(&path(&[big.clone(), back]), &clean));
        assert!(!same_contours(
            &path(&[big.clone(), big.clone()]),
            &to_path([&big])
        ));
        assert!(!same_contours(&path(&[big.clone(), big]), &clean));
    }
}
