//! How far the result of a boolean operation is from the right one: [`boolean_deviation`],
//! the check behind every boolean result that the app uses (ADR-0008).
//!
//! Inputs and output are flattened and cut by horizontal scanlines. Between two edges of a
//! scanline every winding number is constant, so the inputs say exactly whether that stretch
//! must be filled, whatever engine made the output.

use kurbo::{BezPath, Line, ParamCurveNearest, PathEl, Point};

use crate::boolean::BooleanOp;

/// Flattening tolerance, in font units.
const FLATTEN_TOLERANCE: f64 = 0.01;

/// Scanlines over the height of the inputs and the output. Measured on 10,000 results of an
/// engine with known faults (2027-01-01): 1,612 were wrong by more than half a unit, and 256
/// lines found every one; 64 missed 10 and 16 missed 89, though none wrong by over 5 units
/// with 64 or more.
const SCANLINES: usize = 256;

/// Wrong stretches up to this wide, in font units, do not count. An engine may move an edge
/// a little, and its flattened edges never lie exactly on those of the input.
const SLIVER: f64 = 0.2;

/// The largest distance, in font units, between an input edge and a place where `output`
/// differs from `op` applied to `a` and `b` under the non-zero rule. 0 when nothing differs.
///
/// The output must also have no overlaps and be wound counter-clockwise: where the result is
/// filled its winding number must be 1, and elsewhere 0.
///
/// An engine that moves edges slightly gives a small value, and a lost or extra piece a large
/// one. Differences thinner than 0.2 unit, or between two of the 256 scanlines, are not seen.
/// A coordinate that is not finite, anywhere, gives infinity.
pub fn boolean_deviation(op: BooleanOp, a: &BezPath, b: &BezPath, output: &BezPath) -> f64 {
    let paths = [a, b, output];
    if !paths.iter().all(|path| path.is_finite()) {
        // Flattening a path that is not finite may not come to an end.
        return f64::INFINITY;
    }
    let lines = paths.map(flatten);
    let input = || lines[0].iter().chain(&lines[1]);
    let mut edges: Vec<Edge> = lines
        .iter()
        .enumerate()
        .flat_map(|(path, lines)| lines.iter().filter_map(move |&l| Edge::new(path, l)))
        .collect();
    edges.sort_by(|a, b| a.bottom.y.total_cmp(&b.bottom.y));
    let Some(bottom) = edges.first().map(|edge| edge.bottom.y) else {
        return 0.0;
    };
    let top = edges.iter().fold(bottom, |top, edge| top.max(edge.top));

    let mut worst = 0.0_f64;
    let mut upcoming = edges.iter().peekable();
    let mut active: Vec<&Edge> = Vec::new();
    for i in 0..SCANLINES {
        let y = bottom + (i as f64 + 0.5) / SCANLINES as f64 * (top - bottom);
        while let Some(edge) = upcoming.next_if(|edge| edge.bottom.y <= y) {
            active.push(edge);
        }
        active.retain(|edge| edge.top > y);
        active.sort_by(|a, b| a.x_at(y).total_cmp(&b.x_at(y)));
        let mut winding = [0; 3];
        for pair in active.windows(2) {
            winding[pair[0].path] += pair[0].direction;
            let (left, right) = (pair[0].x_at(y), pair[1].x_at(y));
            let filled = op.fills(winding[0] != 0, winding[1] != 0);
            if right - left > SLIVER && winding[2] != i32::from(filled) {
                let middle = Point::new(0.5 * (left + right), y);
                let to_input = input()
                    .map(|line| line.nearest(middle, 1e-6).distance_sq)
                    .fold(f64::INFINITY, f64::min);
                worst = worst.max(to_input.sqrt());
            }
        }
    }
    worst
}

/// A flattened edge that is not horizontal.
struct Edge {
    /// Index of its path: `a`, `b` or the output.
    path: usize,
    bottom: Point,
    top: f64,
    /// Change of x per unit of y.
    slope: f64,
    /// What crossing it to the right adds to the winding number: 1 for a downward edge, so
    /// that the inside of a counter-clockwise contour (y up) has winding number 1.
    direction: i32,
}

impl Edge {
    fn new(path: usize, line: Line) -> Option<Self> {
        let (bottom, top, direction) = match line.p0.y.total_cmp(&line.p1.y) {
            std::cmp::Ordering::Less => (line.p0, line.p1, -1),
            std::cmp::Ordering::Greater => (line.p1, line.p0, 1),
            std::cmp::Ordering::Equal => return None,
        };
        Some(Self {
            path,
            bottom,
            top: top.y,
            slope: (top.x - bottom.x) / (top.y - bottom.y),
            direction,
        })
    }

    fn x_at(&self, y: f64) -> f64 {
        self.bottom.x + (y - self.bottom.y) * self.slope
    }
}

/// The lines of `path`, flattened. Every contour is closed, as when it is filled.
fn flatten(path: &BezPath) -> Vec<Line> {
    let mut lines = Vec::new();
    let (mut start, mut last) = (Point::ZERO, Point::ZERO);
    kurbo::flatten(path, FLATTEN_TOLERANCE, |el| {
        let to = match el {
            PathEl::MoveTo(to) => {
                lines.push(Line::new(last, start));
                start = to;
                last = to;
                return;
            }
            PathEl::LineTo(to) => to,
            // `flatten` gives no curves.
            PathEl::ClosePath | PathEl::QuadTo(..) | PathEl::CurveTo(..) => start,
        };
        lines.push(Line::new(last, to));
        last = to;
    });
    lines.push(Line::new(last, start));
    lines.retain(|line| line.p0 != line.p1);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::{Circle, Rect, Shape};
    use proptest::prelude::*;

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> BezPath {
        Rect::new(x0, y0, x1, y1).to_path(0.0)
    }

    fn join(paths: &[BezPath]) -> BezPath {
        paths.iter().flat_map(|path| path.iter()).collect()
    }

    fn union_deviation(a: &BezPath, output: &BezPath) -> f64 {
        boolean_deviation(BooleanOp::Union, a, &BezPath::new(), output)
    }

    #[test]
    fn a_right_result_has_no_deviation() {
        let (a, b) = (rect(0.0, 0.0, 100.0, 100.0), rect(50.0, 0.0, 150.0, 100.0));
        for (op, output) in [
            (BooleanOp::Union, rect(0.0, 0.0, 150.0, 100.0)),
            (BooleanOp::Intersection, rect(50.0, 0.0, 100.0, 100.0)),
            (BooleanOp::Difference, rect(0.0, 0.0, 50.0, 100.0)),
        ] {
            assert_eq!(boolean_deviation(op, &a, &b, &output), 0.0, "{op:?}");
            // The direction of the inputs does not matter under the non-zero rule.
            let clockwise = a.reverse_subpaths();
            assert_eq!(boolean_deviation(op, &clockwise, &b, &output), 0.0);
        }
        let empty = BezPath::new();
        assert_eq!(union_deviation(&empty, &empty), 0.0);
    }

    #[test]
    fn a_lost_or_extra_piece_counts_with_its_distance_from_the_input() {
        let (a, b) = (rect(0.0, 0.0, 100.0, 100.0), rect(200.0, 0.0, 300.0, 100.0));
        let op = BooleanOp::Union;
        // The middle of a lost square of 100 units is about 50 units from its edges.
        let lost = boolean_deviation(op, &a, &b, &a);
        assert!((49.0..=50.0).contains(&lost), "{lost}");
        assert_eq!(boolean_deviation(op, &a, &b, &BezPath::new()), lost);
        let extra = join(&[a.clone(), b.clone(), rect(140.0, 0.0, 160.0, 100.0)]);
        let extra = boolean_deviation(op, &a, &b, &extra);
        assert!((extra - 50.0).abs() < 1e-9, "{extra}");
    }

    #[test]
    fn overlaps_clockwise_fill_and_filled_counters_are_wrong() {
        let two = join(&[rect(0.0, 0.0, 100.0, 100.0), rect(40.0, 0.0, 150.0, 100.0)]);
        assert!(union_deviation(&two, &two) > 25.0);
        let square = rect(0.0, 0.0, 100.0, 100.0);
        assert!(union_deviation(&square, &square.reverse_subpaths()) > 45.0);
        let counter = rect(20.0, 20.0, 80.0, 80.0).reverse_subpaths();
        let ring = join(&[square.clone(), counter]);
        assert_eq!(union_deviation(&ring, &ring), 0.0);
        assert!(union_deviation(&ring, &square) > 25.0);
    }

    #[test]
    fn slightly_moved_edges_count_little() {
        let circle = |radius| Circle::new((300.0, 300.0), radius).to_path(0.01);
        let moved = union_deviation(&circle(250.0), &circle(250.05));
        assert!(moved < 0.1, "{moved}");
        let moved = union_deviation(&circle(250.0), &circle(253.0));
        assert!((1.5..=3.0).contains(&moved), "{moved}");
    }

    #[test]
    fn open_contours_are_closed_as_when_they_are_filled() {
        let open = |points: &[(f64, f64)]| {
            let mut path = BezPath::new();
            path.move_to(points[0]);
            points[1..].iter().for_each(|&p| path.line_to(p));
            path
        };
        let left = open(&[(0.0, 0.0), (50.0, 0.0), (50.0, 100.0), (0.0, 100.0)]);
        let right = open(&[(80.0, 0.0), (99.0, 0.0), (99.0, 100.0), (80.0, 100.0)]);
        let closed = join(&[rect(0.0, 0.0, 50.0, 100.0), rect(80.0, 0.0, 99.0, 100.0)]);
        assert_eq!(union_deviation(&join(&[left, right]), &closed), 0.0);
    }

    #[test]
    fn coordinates_that_are_not_finite_never_match() {
        let good = rect(0.0, 0.0, 1.0, 1.0);
        for bad in [f64::NAN, f64::INFINITY] {
            let bad = join(&[good.clone(), rect(0.0, 0.0, bad, 1.0)]);
            let op = BooleanOp::Union;
            for [a, b, output] in [
                [&bad, &good, &good],
                [&good, &bad, &good],
                [&good, &good, &bad],
            ] {
                assert_eq!(boolean_deviation(op, a, b, output), f64::INFINITY);
            }
        }
    }

    proptest! {
        /// Rectangles on a coarse grid, whose exact result is the union of whole grid cells.
        #[test]
        fn grid_cells_give_the_exact_operation(
            a in prop::collection::vec((0..8i32, 0..8i32, 1..5i32, 1..5i32), 0..4),
            b in prop::collection::vec((0..8i32, 0..8i32, 1..5i32, 1..5i32), 0..4),
            changed in (0..12i32, 0..12i32),
        ) {
            let inside = |rects: &[(i32, i32, i32, i32)], x: i32, y: i32| {
                rects.iter().any(|&(x0, y0, w, h)| (x0..x0 + w).contains(&x) && (y0..y0 + h).contains(&y))
            };
            let path = |rects: &[(i32, i32, i32, i32)]| join(&rects.iter().map(|&(x, y, w, h)| {
                rect(f64::from(10 * x), f64::from(10 * y), f64::from(10 * (x + w)), f64::from(10 * (y + h)))
            }).collect::<Vec<_>>());
            let (path_a, path_b) = (path(&a), path(&b));
            for op in [BooleanOp::Union, BooleanOp::Intersection, BooleanOp::Difference] {
                let fills = |x, y| op.fills(inside(&a, x, y), inside(&b, x, y));
                let cells = |flip: Option<(i32, i32)>| path(&(0..12)
                    .flat_map(|x| (0..12).map(move |y| (x, y)))
                    .filter(|&(x, y)| fills(x, y) != (flip == Some((x, y))))
                    .map(|(x, y)| (x, y, 1, 1))
                    .collect::<Vec<_>>());
                prop_assert_eq!(boolean_deviation(op, &path_a, &path_b, &cells(None)), 0.0);
                // One cell too many or too few is always seen, if there is any input.
                if !(a.is_empty() && b.is_empty()) {
                    let wrong = boolean_deviation(op, &path_a, &path_b, &cells(Some(changed)));
                    prop_assert!(wrong > 4.0, "{:?}: {}", op, wrong);
                }
            }
        }
    }
}
