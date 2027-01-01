//! Contour direction by nesting.

use kurbo::{BezPath, ParamCurve, Shape};
use tf_model::Font;

use crate::outline::{reversed, to_path};
use crate::{Changed, OpError, edit_layers};

/// Which way contours run. In both, counters run against the contour around them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// Outer contours counter-clockwise.
    PostScript,
    /// Outer contours clockwise.
    TrueType,
}

/// Gives every contour its direction: outer ones as `direction` says, those inside them the
/// other way round, and so on inwards. The first point of a contour stays the first.
///
/// Only for outlines without overlaps ([`remove_overlaps`](crate::remove_overlaps)): a contour
/// inside another becomes a counter even if both were filled. Open contours and contours
/// without an area stay as they are, and so do components.
pub fn set_direction(font: &Font, direction: Direction) -> Result<Changed, OpError> {
    edit_layers(font, |_, _, layer| {
        let shapes: Vec<_> = layer
            .contours
            .iter()
            .map(|contour| {
                let closed = Some(contour).filter(|c| c.is_closed());
                Outline::new(to_path(closed))
            })
            .collect();
        let mut new = layer.clone();
        for (contour, shape) in new.contours.iter_mut().zip(&shapes) {
            let depth = shapes.iter().filter(|other| other.contains(shape)).count();
            let outer = depth % 2 == 0;
            let counter_clockwise = outer == (direction == Direction::PostScript);
            if shape.area != 0.0 && (shape.area > 0.0) != counter_clockwise {
                *contour = reversed(contour);
            }
        }
        Ok(Some(new))
    })
}

struct Outline {
    path: BezPath,
    /// Positive when counter-clockwise.
    area: f64,
}

impl Outline {
    fn new(path: BezPath) -> Self {
        let area = path.area();
        Self { path, area }
    }

    /// Whether `inner` lies inside this outline. The two do not cross but may touch, so the
    /// middles of most of its segments decide.
    fn contains(&self, inner: &Self) -> bool {
        if self.area.abs() <= inner.area.abs() {
            return false;
        }
        let (mut inside, mut all) = (0, 0);
        for segment in inner.path.segments() {
            all += 1;
            inside += usize::from(self.path.winding(segment.eval(0.5)) != 0);
        }
        2 * inside > all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fonts::{get, id, layer, one_layer, square};
    use tf_model::{Contour, Point, PointKind};

    fn areas(contours: &[Contour]) -> Vec<f64> {
        contours.iter().map(|c| to_path([c]).area()).collect()
    }

    fn directed(contours: Vec<Contour>, direction: Direction) -> Vec<f64> {
        let font = one_layer(vec![("a", layer(contours, vec![]))]);
        areas(&get(&set_direction(&font, direction).unwrap().font, "a").contours)
    }

    #[test]
    fn outer_contours_and_counters_alternate_inwards() {
        // A ring with an island that has a hole, and a square beside it; counters first and
        // directions mixed.
        let contours = vec![
            square(10.0, 10.0, 80.0),
            reversed(&square(0.0, 0.0, 100.0)),
            square(20.0, 20.0, 50.0),
            square(30.0, 30.0, 10.0),
            reversed(&square(200.0, 0.0, 10.0)),
        ];
        let expected = [-6400.0, 10000.0, 2500.0, -100.0, 100.0];
        assert_eq!(directed(contours.clone(), Direction::PostScript), expected);
        assert_eq!(
            directed(contours, Direction::TrueType),
            expected.map(|area| -area)
        );
    }

    #[test]
    fn contours_that_touch_are_told_apart() {
        // Two counters share a corner with the outline or with each other; a square touches
        // the outline from outside along half a side.
        let contours = vec![
            square(0.0, 0.0, 100.0),
            square(0.0, 0.0, 50.0),
            square(50.0, 50.0, 20.0),
            square(100.0, 0.0, 50.0),
        ];
        assert_eq!(
            directed(contours, Direction::PostScript),
            [10000.0, -2500.0, -400.0, 2500.0]
        );
    }

    #[test]
    fn right_open_and_flat_contours_stay() {
        let p = |x, y, kind| Point::new(x, y, kind);
        let open = Contour::new(vec![
            p(0.0, 0.0, PointKind::Move),
            p(0.0, 9.0, PointKind::Line),
            p(9.0, 9.0, PointKind::Line),
        ]);
        let flat = Contour::new(vec![
            p(0.0, 0.0, PointKind::Line),
            p(9.0, 0.0, PointKind::Line),
        ]);
        let wrong = reversed(&square(0.0, 0.0, 10.0));
        let font = one_layer(vec![
            ("a", layer(vec![square(0.0, 0.0, 10.0)], vec![])),
            ("b", layer(vec![open, flat], vec![])),
            ("c", layer(vec![wrong], vec![])),
        ]);
        let out = set_direction(&font, Direction::PostScript).unwrap();
        assert_eq!(out.glyphs, [id(&font, "c")]);
        assert_eq!(get(&out.font, "c").contours, [square(0.0, 0.0, 10.0)]);
    }
}
