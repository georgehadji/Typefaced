//! [`Checked`]: a `BooleanEngine` around another one that never returns a wrong outline
//! (ADR-0008).

use std::borrow::Cow;

use kurbo::{Affine, BezPath, CubicBez, Line, ParamCurve, PathEl, PathSeg, Point, QuadBez};
use tf_geometry::{BooleanEngine, BooleanError, BooleanOp, boolean_deviation};

/// The largest deviation, in font units, of an accepted result. Measured with the patched
/// linesweeper on 1,200,000 random shapes (2027-01-01): all but 35 results stay under it,
/// most under 0.01. Coordinates are rounded to whole units in the end.
const TOLERANCE: f64 = 0.1;

/// A way to hand the input to the engine. All of them fill the same area.
struct Form {
    input: fn(&BezPath) -> Cow<'_, BezPath>,
    output: fn(BezPath) -> BezPath,
}

/// The forms in the order in which they are tried. The input as it is comes first.
///
/// A sweep goes up the y axis and is least exact where curves are almost level, so x and y
/// swapped makes other places hard: it solved all 35 of the shapes above. Short curves are
/// easier too. Quarters solved 32 of the 35, at the price of extra points, so they come last.
const FORMS: [Form; 3] = [
    Form {
        input: |path| Cow::Borrowed(path),
        output: |path| path,
    },
    Form {
        input: |path| Cow::Owned(transposed(path)),
        output: |path| transposed(&path),
    },
    Form {
        input: |path| Cow::Owned(quartered(path)),
        output: |path| path,
    },
];

/// Compares every result of `E` with its input, and returns only a result that matches: that
/// of the first of [`FORMS`] that gives one, else [`BooleanError::Unreliable`].
///
/// No threads and no clock, so a result is the same on every machine.
#[derive(Debug, Default, Clone, Copy)]
pub struct Checked<E>(pub E);

impl<E: BooleanEngine> BooleanEngine for Checked<E> {
    fn remove_overlap(&self, path: &BezPath) -> Result<BezPath, BooleanError> {
        let none = BezPath::new();
        first_match(BooleanOp::Union, path, &none, |path, _| {
            self.0.remove_overlap(path)
        })
    }

    fn union(&self, a: &BezPath, b: &BezPath) -> Result<BezPath, BooleanError> {
        first_match(BooleanOp::Union, a, b, |a, b| self.0.union(a, b))
    }

    fn intersection(&self, a: &BezPath, b: &BezPath) -> Result<BezPath, BooleanError> {
        first_match(BooleanOp::Intersection, a, b, |a, b| {
            self.0.intersection(a, b)
        })
    }

    fn difference(&self, a: &BezPath, b: &BezPath) -> Result<BezPath, BooleanError> {
        first_match(BooleanOp::Difference, a, b, |a, b| self.0.difference(a, b))
    }
}

/// The first result of `run`, which must do `op`, that matches `a` and `b`.
fn first_match(
    op: BooleanOp,
    a: &BezPath,
    b: &BezPath,
    run: impl Fn(&BezPath, &BezPath) -> Result<BezPath, BooleanError>,
) -> Result<BezPath, BooleanError> {
    for form in FORMS {
        match run(&(form.input)(a), &(form.input)(b)).map(form.output) {
            Ok(output) if boolean_deviation(op, a, b, &output) <= TOLERANCE => return Ok(output),
            Ok(_) | Err(BooleanError::Unreliable) => {}
            // What is wrong with the input is wrong in every form.
            Err(e) => return Err(e),
        }
    }
    Err(BooleanError::Unreliable)
}

/// `path` with x and y swapped. That is a mirror image, so every contour is reversed too and
/// keeps its winding direction. Doing it twice gives the same outline back.
fn transposed(path: &BezPath) -> BezPath {
    let mut path = path.reverse_subpaths();
    path.apply_affine(Affine::new([0.0, 1.0, 1.0, 0.0, 0.0, 0.0]));
    path
}

/// `path` with each segment, the closing lines too, cut into four. The points of `path` stay
/// exactly where they are.
fn quartered(path: &BezPath) -> BezPath {
    let mut out = BezPath::new();
    let (mut start, mut last) = (Point::ZERO, Point::ZERO);
    for el in path {
        let segment = match el {
            PathEl::MoveTo(to) => {
                out.push(el);
                (start, last) = (to, to);
                continue;
            }
            PathEl::LineTo(to) => PathSeg::Line(Line::new(last, to)),
            PathEl::QuadTo(c, to) => PathSeg::Quad(QuadBez::new(last, c, to)),
            PathEl::CurveTo(c0, c1, to) => PathSeg::Cubic(CubicBez::new(last, c0, c1, to)),
            PathEl::ClosePath => PathSeg::Line(Line::new(last, start)),
        };
        last = segment.end();
        let closes = el == PathEl::ClosePath;
        if !closes || segment.start() != last {
            let quarter = |from: f64| segment.subsegment(from..from + 0.25).as_path_el();
            out.extend([quarter(0.0), quarter(0.25), quarter(0.5)]);
            if !closes {
                out.push(ending_at(quarter(0.75), last));
            }
        }
        if closes {
            out.close_path();
        }
    }
    out
}

/// `el` with its end point replaced: cutting a curve computes it, which may round.
fn ending_at(el: PathEl, end: Point) -> PathEl {
    match el {
        PathEl::MoveTo(_) => PathEl::MoveTo(end),
        PathEl::LineTo(_) => PathEl::LineTo(end),
        PathEl::QuadTo(c, _) => PathEl::QuadTo(c, end),
        PathEl::CurveTo(c0, c1, _) => PathEl::CurveTo(c0, c1, end),
        PathEl::ClosePath => PathEl::ClosePath,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::{Circle, Rect, Shape};
    use std::sync::Mutex;

    type Outcome = Result<BezPath, BooleanError>;

    /// An engine that gives prepared answers, one per call, and keeps what it was asked.
    struct Script {
        answers: Mutex<Vec<Outcome>>,
        calls: Mutex<Vec<(&'static str, BezPath, BezPath)>>,
    }

    impl Script {
        fn new(answers: impl IntoIterator<Item = Outcome>) -> Checked<Self> {
            let mut answers: Vec<Outcome> = answers.into_iter().collect();
            answers.reverse();
            Checked(Self {
                answers: Mutex::new(answers),
                calls: Mutex::default(),
            })
        }

        fn answer(&self, name: &'static str, a: &BezPath, b: &BezPath) -> Outcome {
            let call = (name, a.clone(), b.clone());
            self.calls.lock().unwrap().push(call);
            self.answers.lock().unwrap().pop().unwrap()
        }
    }

    impl BooleanEngine for Script {
        fn remove_overlap(&self, path: &BezPath) -> Outcome {
            self.answer("remove overlap", path, &BezPath::new())
        }
        fn union(&self, a: &BezPath, b: &BezPath) -> Outcome {
            self.answer("union", a, b)
        }
        fn intersection(&self, a: &BezPath, b: &BezPath) -> Outcome {
            self.answer("intersection", a, b)
        }
        fn difference(&self, a: &BezPath, b: &BezPath) -> Outcome {
            self.answer("difference", a, b)
        }
    }

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> BezPath {
        Rect::new(x0, y0, x1, y1).to_path(0.0)
    }

    fn calls(engine: Checked<Script>) -> Vec<(&'static str, BezPath, BezPath)> {
        engine.0.calls.into_inner().unwrap()
    }

    type Op = fn(&Checked<Script>, &BezPath, &BezPath) -> Outcome;

    /// Every operation with its name and its right result for the squares of [`squares`].
    fn operations() -> [(&'static str, Op, BezPath); 4] {
        [
            (
                "remove overlap",
                |e, a, _| e.remove_overlap(a),
                rect(0.0, 0.0, 100.0, 100.0),
            ),
            (
                "union",
                |e, a, b| e.union(a, b),
                rect(0.0, 0.0, 150.0, 100.0),
            ),
            (
                "intersection",
                |e, a, b| e.intersection(a, b),
                rect(50.0, 0.0, 100.0, 100.0),
            ),
            (
                "difference",
                |e, a, b| e.difference(a, b),
                rect(0.0, 0.0, 50.0, 100.0),
            ),
        ]
    }

    fn squares() -> (BezPath, BezPath) {
        (rect(0.0, 0.0, 100.0, 100.0), rect(50.0, 0.0, 150.0, 100.0))
    }

    #[test]
    fn a_right_result_comes_back_after_one_call_with_the_input_as_it_is() {
        let (a, b) = squares();
        for (name, run, right) in operations() {
            let engine = Script::new([Ok(right.clone())]);
            assert_eq!(run(&engine, &a, &b), Ok(right), "{name}");
            let second = if name == "remove overlap" {
                BezPath::new()
            } else {
                b.clone()
            };
            assert_eq!(calls(engine), [(name, a.clone(), second)]);
        }
    }

    #[test]
    fn a_wrong_or_unreliable_result_is_tried_again_with_x_and_y_swapped_then_in_quarters() {
        let (a, b) = squares();
        let wrong = rect(0.0, 0.0, 70.0, 100.0);
        for (name, run, right) in operations() {
            for bad in [Ok(wrong.clone()), Err(BooleanError::Unreliable)] {
                let engine = Script::new([bad.clone(), Ok(transposed(&right))]);
                let output = run(&engine, &a, &b).unwrap();
                assert_eq!(output.bounding_box(), right.bounding_box(), "{name}");
                assert_eq!(output.area(), right.area(), "{name}");
                assert_eq!(calls(engine)[1].1, transposed(&a));

                let engine = Script::new([bad.clone(), bad, Ok(right.clone())]);
                assert_eq!(run(&engine, &a, &b), Ok(right.clone()), "{name}");
                let calls = calls(engine);
                assert_eq!(calls.len(), 3, "{name}");
                assert_eq!((calls[2].0, &calls[2].1), (name, &quartered(&a)));
            }
        }
    }

    #[test]
    fn a_result_that_never_matches_is_an_error() {
        let (a, b) = squares();
        let wrong = rect(0.0, 0.0, 70.0, 100.0);
        for (name, run, _) in operations() {
            for last in [Ok(wrong.clone()), Err(BooleanError::Unreliable)] {
                let engine = Script::new([Ok(wrong.clone()), Ok(wrong.clone()), last]);
                let outcome = run(&engine, &a, &b);
                assert_eq!(outcome, Err(BooleanError::Unreliable), "{name}");
            }
        }
    }

    #[test]
    fn a_fault_of_the_input_is_reported_at_once() {
        let (a, b) = squares();
        for error in [
            BooleanError::NonFinite,
            BooleanError::OpenContour,
            BooleanError::OutOfRange,
        ] {
            for (name, run, _) in operations() {
                let engine = Script::new([Err(error)]);
                assert_eq!(run(&engine, &a, &b), Err(error), "{name}");
                assert_eq!(calls(engine).len(), 1, "{name}");
            }
        }
    }

    #[test]
    fn swapping_x_and_y_keeps_the_winding_direction() {
        let mut path = BezPath::new();
        path.move_to((10.0, 0.0));
        path.quad_to((90.0, 30.0), (110.0, 10.0));
        path.curve_to((60.0, 99.0), (50.0, 80.0), (20.0, 70.0));
        path.close_path();
        let swapped = transposed(&path);
        let bounds = path.bounding_box();
        assert_eq!(
            swapped.bounding_box(),
            Rect::new(bounds.y0, bounds.x0, bounds.y1, bounds.x1)
        );
        assert!((swapped.area() - path.area()).abs() < 1e-9);
        assert_eq!(transposed(&BezPath::new()), BezPath::new());
    }

    #[test]
    fn quarters_keep_every_point_and_the_area() {
        let mut path = Circle::new((0.1, 0.2), 300.3).to_path(0.1);
        path.move_to((10.1, 10.0));
        path.quad_to((90.0, 33.3), (110.7, 10.0));
        path.line_to((60.0, 99.9));
        path.close_path();
        path.extend(rect(0.0, 0.0, 30.0, 30.0));
        let quarters = quartered(&path);
        let ends = |path: &BezPath| {
            path.iter()
                .filter_map(|el| el.end_point())
                .collect::<Vec<_>>()
        };
        let (before, after) = (ends(&path), ends(&quarters));
        assert!(before.iter().all(|p| after.contains(p)), "{quarters:?}");
        // The closing line of the triangle and of the square are cut too; the circle's is
        // empty.
        let segments = |path: &BezPath| path.segments().filter(|s| s.start() != s.end()).count();
        assert_eq!(segments(&quarters), 4 * segments(&path));
        assert!((quarters.area() - path.area()).abs() < 1e-6);
        assert_eq!(quartered(&BezPath::new()), BezPath::new());
    }
}
