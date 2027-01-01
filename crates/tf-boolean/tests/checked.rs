//! The engine as the app uses it, `Checked<Linesweeper>`, on the shapes that broke
//! linesweeper 0.4.0 and on seeded random ones, each result measured with the scanline
//! oracle, which shares no code with the check inside the engine.

// Each test target uses only part of the shared module.
#[allow(dead_code)]
mod common;

use common::{cases, oracle};
use kurbo::{BezPath, Point, Shape};
use tf_boolean::{Checked, Linesweeper};
use tf_geometry::{BooleanEngine, BooleanError, BooleanOp, boolean_deviation};

const ENGINE: Checked<Linesweeper> = Checked(Linesweeper);

fn path(svg: &str) -> BezPath {
    BezPath::from_svg(svg).unwrap_or_else(|e| panic!("{svg}: {e}"))
}

/// Panics unless `output` fills what the non-zero rule fills of `input`, counter-clockwise
/// and without overlaps. The allowed area is a band of 0.01 unit along the input.
fn assert_overlaps_removed(input: &BezPath, output: &BezPath) {
    let c = oracle::compare(input, output);
    let allowed = 0.01 * input.perimeter(0.1) + 1.0;
    let wrong = c.xor_area + c.overlap_area + c.negative_area;
    assert!(
        wrong <= allowed,
        "{} gives {}: {c:?}",
        input.to_svg(),
        output.to_svg()
    );
}

/// Self-crossing curves and polygons that came back with a piece missing or extra.
#[test]
fn shapes_that_came_back_wrong_are_right() {
    for svg in [
        "M200,900 C0,0 600,400 600,100 Z",
        "M200,600 L0,0 L500,300 L500,600 L100,100 L300,200 L400,0 Z",
    ] {
        let input = path(svg);
        // The patched library is right by itself, so its points are kept.
        let output = Linesweeper.remove_overlap(&input).unwrap();
        assert_overlaps_removed(&input, &output);
        assert_eq!(ENGINE.remove_overlap(&input), Ok(output));
    }
}

/// Without the patch the sweep never ended on this outline.
#[test]
fn an_outline_that_never_ended_gives_a_result() {
    let input = path(
        "M100,400 Q150,300,200,200 Q150,300,100,400 L200,400 Q0,400,400,0 Z \
         M0,0 C400,400,100,0,100,400 L200,400 Z",
    );
    let raw = Linesweeper.remove_overlap(&input);
    assert_eq!(raw, Err(BooleanError::Unreliable));
    assert_overlaps_removed(&input, &ENGINE.remove_overlap(&input).unwrap());
}

/// The library still panics on this outline.
#[test]
fn an_outline_the_library_panics_on_gives_a_result() {
    let input = path(
        "M150,50 C150,150 150,250 200,200 C350,400 300,200 200,250 L200,400 Q150,400 100,400 Z",
    );
    let raw = Linesweeper.remove_overlap(&input);
    assert_eq!(raw, Err(BooleanError::Unreliable));
    assert_overlaps_removed(&input, &ENGINE.remove_overlap(&input).unwrap());
}

/// An edge of this outline comes back up to 0.24 unit off, and right with x and y swapped.
#[test]
fn an_edge_that_is_a_little_off_is_put_right() {
    let input = path(
        "M875,875 C375,875 0,875 1000,875 C125,875 625,125 750,125 L375,0 \
         C0,0 1000,625 875,875 C500,625 1000,625 500,625 Z",
    );
    let deviation =
        |output: &BezPath| boolean_deviation(BooleanOp::Union, &input, &BezPath::new(), output);
    let raw = Linesweeper.remove_overlap(&input).unwrap();
    assert!(deviation(&raw) > 0.2, "{}", deviation(&raw));
    let checked = ENGINE.remove_overlap(&input).unwrap();
    assert!(deviation(&checked) < 0.01, "{}", deviation(&checked));
    assert_overlaps_removed(&input, &checked);
}

/// Without the patch the walk along the result's contours never ended on this pair.
#[test]
fn a_difference_that_never_ended_gives_a_result() {
    let a = path("M350,50 C350,100 350,250 150,150 L250,150 Q100,0 150,50 Z");
    let b = path(
        "M150,100 Q100,150 50,0 C150,400 150,150 400,0 C400,400 200,100 350,150 \
         C400,250 0,300 150,400 C350,0 300,250 0,50 Z \
         M100,100 Q400,100 400,50 L200,100 Q150,300 0,250 L400,200 L400,50 Z",
    );
    let difference = ENGINE.difference(&a, &b).unwrap();
    let (area, intersection) = (
        |path: &BezPath| oracle::compare(path, &BezPath::new()).reference_area,
        ENGINE.intersection(&a, &b).unwrap(),
    );
    let (whole, parts) = (area(&a), area(&difference) + area(&intersection));
    assert!((whole - parts).abs() < 10.0, "{whole} != {parts}");
}

/// The check raises no false alarm: on real and special outlines the result is the
/// library's own, point for point.
fn assert_unchanged(cases: &[cases::Case]) {
    for case in cases {
        let raw = Linesweeper.remove_overlap(&case.path);
        assert!(raw.is_ok(), "{}: {raw:?}", case.name);
        assert_eq!(ENGINE.remove_overlap(&case.path), raw, "{}", case.name);
    }
}

#[test]
fn right_results_are_not_touched() {
    assert_unchanged(&cases::synthetic());
    assert_unchanged(&cases::fixtures().unwrap());
}

#[test]
#[ignore = "needs the corpus: cargo xtask corpus fetch"]
fn right_results_on_the_corpus_are_not_touched() {
    assert_unchanged(&cases::corpus().unwrap());
}

/// A closed contour of up to five cubics or lines with random integer points, from a
/// xorshift generator. Most cross themselves several times.
fn random_contour(state: &mut u64) -> BezPath {
    let mut next = |limit: u64| {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *state % limit
    };
    let segments = 2 + next(4);
    let coarse = next(2) == 0;
    let mut point = || {
        // Points on a coarse grid often coincide.
        let (cells, size) = if coarse { (9, 125.0) } else { (1001, 1.0) };
        Point::new(next(cells) as f64 * size, next(cells) as f64 * size)
    };
    let mut path = BezPath::new();
    path.move_to(point());
    for i in 0..segments {
        if i % 3 == 2 {
            path.line_to(point());
        } else {
            path.curve_to(point(), point(), point());
        }
    }
    path.close_path();
    path
}

fn check_random(count: usize) {
    let mut state = 0x9e37_79b9_7f4a_7c15;
    for _ in 0..count {
        let input = random_contour(&mut state);
        match ENGINE.remove_overlap(&input) {
            Ok(output) => assert_overlaps_removed(&input, &output),
            Err(e) => panic!("{}: {e}", input.to_svg()),
        }
    }
}

#[test]
fn random_self_crossing_contours_come_back_right() {
    check_random(200);
}

#[test]
#[ignore = "slow: run it with --release on a linesweeper upgrade"]
fn many_random_self_crossing_contours_come_back_right() {
    check_random(20_000);
}
