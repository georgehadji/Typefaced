//! Contours as curves: to and from `kurbo` paths, reversed, and placed by a transform.

use kurbo::{Affine, BezPath, PathEl, Point as Position};
use tf_model::{Contour, Point, PointKind, Transform};

/// An end this close to the start, in font units, is the start.
const CLOSED: f64 = 1e-6;

pub fn affine(t: &Transform) -> Affine {
    Affine::new([
        t.x_scale, t.xy_scale, t.yx_scale, t.y_scale, t.x_offset, t.y_offset,
    ])
}

pub fn transform(a: Affine) -> Transform {
    let [x_scale, xy_scale, yx_scale, y_scale, x_offset, y_offset] = a.as_coeffs();
    Transform {
        x_scale,
        xy_scale,
        yx_scale,
        y_scale,
        x_offset,
        y_offset,
    }
}

/// The contour moved by `by`, without identifiers and libs (they belong to the glyph it comes
/// from). A mirrored contour is reversed, so that it keeps its direction.
pub fn placed(contour: &Contour, by: Affine) -> Contour {
    let points = contour.points.iter().map(|p| {
        let at = by * Position::new(p.x, p.y);
        Point {
            x: at.x,
            y: at.y,
            identifier: None,
            lib: None,
            ..p.clone()
        }
    });
    let contour = Contour::new(points.collect());
    if by.determinant() < 0.0 {
        reversed(&contour)
    } else {
        contour
    }
}

/// The same outline in the other direction. A closed contour keeps its first point.
///
/// A point's kind says which segment ends there, so each on-curve point takes the kind of the
/// next one: the segment between the two now ends at the earlier point.
pub fn reversed(contour: &Contour) -> Contour {
    let mut out = contour.clone();
    let is_on = |p: &&Point| p.kind != PointKind::OffCurve;
    // Going backwards, `next` is the on-curve point after the current one; the contour is
    // cyclic, so the first is the one after the last. In an open contour that is its `move`.
    let mut next = contour.points.iter().find(is_on).map(|p| p.kind);
    for point in out.points.iter_mut().rev() {
        if point.kind != PointKind::OffCurve {
            let own = point.kind;
            point.kind = next.unwrap_or(own);
            next = Some(own);
        }
    }
    out.points.reverse();
    if contour.is_closed() {
        out.points.rotate_right(1);
    }
    out
}

/// The contours as one path. A contour of one point draws nothing and is left out; an open
/// one is not closed, so that a boolean engine refuses it.
pub fn to_path<'a>(contours: impl IntoIterator<Item = &'a Contour>) -> BezPath {
    let mut path = BezPath::new();
    for contour in contours.into_iter().filter(|c| c.points.len() > 1) {
        add_contour(contour, &mut path);
    }
    path
}

fn add_contour(contour: &Contour, path: &mut BezPath) {
    let points = &contour.points;
    let at = |p: &Point| Position::new(p.x, p.y);
    let start = points.iter().position(|p| p.kind != PointKind::OffCurve);
    // A closed contour of off-curve points only: start halfway between the last and the first.
    let (first, rest, end) = match (start, points.as_slice()) {
        (Some(i), _) => (at(&points[i]), i + 1, points[i].kind),
        (None, [a, .., b]) => (at(a).midpoint(at(b)), 0, PointKind::QCurve),
        (None, _) => return,
    };
    path.move_to(first);
    let mut offs: Vec<Position> = Vec::new();
    let closed = contour.is_closed();
    let count = points.len() - usize::from(start.is_some());
    for point in points.iter().cycle().skip(rest).take(count) {
        if point.kind == PointKind::OffCurve {
            offs.push(at(point));
        } else {
            add_segment(path, &mut offs, at(point), point.kind);
        }
    }
    if closed {
        if !offs.is_empty() {
            add_segment(path, &mut offs, first, end);
        }
        path.close_path();
    }
}

/// The segment to `to`, after the off-curve points `offs`, which it empties.
fn add_segment(path: &mut BezPath, offs: &mut Vec<Position>, to: Position, kind: PointKind) {
    match (offs.as_slice(), kind) {
        ([], _) => path.line_to(to),
        ([a, b], PointKind::Curve) => path.curve_to(*a, *b, to),
        // One off-curve point is a quadratic curve for both kinds. Between several, TrueType
        // implies an on-curve point halfway.
        (offs, _) => {
            for pair in offs.windows(2) {
                path.quad_to(pair[0], pair[0].midpoint(pair[1]));
            }
            if let Some(last) = offs.last() {
                path.quad_to(*last, to);
            }
        }
    }
    offs.clear();
}

/// The closed contours of a path, with plain points.
pub fn from_path(path: &BezPath) -> Vec<Contour> {
    let mut contours: Vec<Vec<Point>> = Vec::new();
    for el in path.elements() {
        let (offs, to, kind): (&[Position], _, _) = match el {
            PathEl::MoveTo(p) => {
                contours.push(vec![Point::new(p.x, p.y, PointKind::Line)]);
                continue;
            }
            PathEl::LineTo(p) => (&[], p, PointKind::Line),
            PathEl::QuadTo(a, p) => (&[*a], p, PointKind::QCurve),
            PathEl::CurveTo(a, b, p) => (&[*a, *b], p, PointKind::Curve),
            PathEl::ClosePath => continue,
        };
        if let Some(points) = contours.last_mut() {
            points.extend(
                offs.iter()
                    .map(|o| Point::new(o.x, o.y, PointKind::OffCurve)),
            );
            points.push(Point::new(to.x, to.y, kind));
        }
    }
    contours.into_iter().map(closed).collect()
}

/// Closes a contour: a last point that is back at the start becomes the start.
fn closed(mut points: Vec<Point>) -> Contour {
    if let [first, .., last] = points.as_mut_slice()
        && (first.x - last.x).hypot(first.y - last.y) < CLOSED
    {
        first.kind = last.kind;
        points.pop();
    }
    Contour::new(points)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fonts::{coords, square};
    use PointKind::{Curve, Line, Move, OffCurve, QCurve};
    use kurbo::Shape;
    use proptest::prelude::*;
    use tf_model::{check_contour, testing};

    fn contour(points: &[(f64, f64, PointKind)]) -> Contour {
        Contour::new(
            points
                .iter()
                .map(|&(x, y, k)| Point::new(x, y, k))
                .collect(),
        )
    }

    fn kinds(contour: &Contour) -> Vec<PointKind> {
        contour.points.iter().map(|p| p.kind).collect()
    }

    #[test]
    fn a_closed_contour_is_reversed_around_its_first_point() {
        let c = contour(&[
            (0.0, 0.0, Line),
            (10.0, 0.0, Line),
            (20.0, 0.0, OffCurve),
            (20.0, 10.0, OffCurve),
            (10.0, 20.0, Curve),
        ]);
        let r = reversed(&c);
        assert_eq!(
            coords(&r),
            [
                (0.0, 0.0),
                (10.0, 20.0),
                (20.0, 10.0),
                (20.0, 0.0),
                (10.0, 0.0)
            ]
        );
        assert_eq!(kinds(&r), [Line, Line, OffCurve, OffCurve, Curve]);
    }

    #[test]
    fn an_open_contour_is_reversed_end_to_end() {
        let c = contour(&[
            (0.0, 0.0, Move),
            (5.0, 5.0, OffCurve),
            (10.0, 0.0, QCurve),
            (20.0, 0.0, Line),
        ]);
        let r = reversed(&c);
        assert_eq!(
            coords(&r),
            [(20.0, 0.0), (10.0, 0.0), (5.0, 5.0), (0.0, 0.0)]
        );
        assert_eq!(kinds(&r), [Move, Line, OffCurve, QCurve]);
    }

    #[test]
    fn off_curve_points_imply_points_halfway() {
        let c = contour(&[
            (0.0, 0.0, OffCurve),
            (10.0, 0.0, OffCurve),
            (10.0, 10.0, OffCurve),
            (0.0, 10.0, OffCurve),
        ]);
        let path = to_path([&c]);
        assert_eq!(path.elements()[0], PathEl::MoveTo((0.0, 5.0).into()));
        assert_eq!(
            path.elements()[1],
            PathEl::QuadTo((0.0, 0.0).into(), (5.0, 0.0).into())
        );
        assert_eq!(path.elements().len(), 6);
    }

    #[test]
    fn single_points_are_left_out_and_open_contours_stay_open() {
        let point = contour(&[(0.0, 0.0, Move)]);
        let open = contour(&[(0.0, 0.0, Move), (9.0, 0.0, Line)]);
        assert!(to_path([&point, &contour(&[(0.0, 0.0, OffCurve)])]).is_empty());
        assert_eq!(to_path([&open]).elements().len(), 2);
    }

    #[test]
    fn a_path_that_does_not_return_to_its_start_closes_with_a_line() {
        let back = to_path([&square(0.0, 0.0, 10.0)]);
        assert_eq!(from_path(&back), [square(0.0, 0.0, 10.0)]);
        let mut returns = BezPath::new();
        returns.move_to((0.0, 0.0));
        returns.line_to((10.0, 0.0));
        returns.quad_to((10.0, 10.0), (0.0, 0.0));
        returns.close_path();
        let c = from_path(&returns);
        assert_eq!(kinds(&c[0]), [QCurve, Line, OffCurve]);
    }

    proptest! {
        #[test]
        fn reversing_keeps_the_outline(c in testing::contour()) {
            let r = reversed(&c);
            prop_assert!(check_contour(&r.points).is_ok());
            prop_assert_eq!(c.is_closed(), r.is_closed());
            if c.is_closed() {
                let (area, back) = (to_path([&c]).area(), to_path([&r]).area());
                prop_assert!((area + back).abs() < 1e-3, "{} {}", area, back);
            }
            prop_assert_eq!(reversed(&r), c);
        }

        #[test]
        fn a_path_and_its_contours_draw_the_same(c in testing::contour()) {
            prop_assume!(c.is_closed());
            let path = to_path([&c]);
            let back = from_path(&path);
            for c in &back {
                prop_assert!(check_contour(&c.points).is_ok());
            }
            prop_assert!((path.area() - to_path(&back).area()).abs() < 1e-3);
        }
    }
}
