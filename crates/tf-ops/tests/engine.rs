//! Overlap removal and the whole preparation with the real engine, `Checked<Linesweeper>`, on
//! the case set of `tf-boolean`, measured with that crate's scanline oracle.

// Clippy allows unwraps in `#[test]` functions only, not in their helpers.
#![allow(clippy::unwrap_used)]

#[allow(dead_code)]
#[path = "../../tf-boolean/tests/common/mod.rs"]
mod common;

use std::sync::Arc;

use common::{cases, oracle};
use kurbo::{BezPath, PathEl};
use tf_boolean::{Checked, Linesweeper};
use tf_geometry::BooleanError;
use tf_model::{
    Component, Contour, Font, Glyph, GlyphLayer, LayerId, Name, Point, PointKind, Source, SourceId,
    SourceLayer, Transform,
};
use tf_ops::{
    ComponentPolicy, Direction, OpError, decompose, remove_overlaps, round, set_direction,
};

const ENGINE: Checked<Linesweeper> = Checked(Linesweeper);

/// A font with these glyphs, named `g0`, `g1` and so on.
fn font(layers: Vec<GlyphLayer>) -> Font {
    let name = |s: &str| Name::new(s).unwrap();
    let source = Source::new(SourceLayer::new(LayerId(0), name("public.default")));
    let mut font = Font::new(SourceId(0), source).unwrap();
    for (i, layer) in layers.into_iter().enumerate() {
        let mut glyph = Glyph::new(name(&format!("g{i}")));
        glyph.layers.insert(LayerId(0), Arc::new(layer));
        font.insert_glyph(Arc::new(glyph)).unwrap();
    }
    font
}

fn layers(font: &Font) -> Vec<&GlyphLayer> {
    let glyphs = font.glyphs().iter();
    glyphs
        .map(|(_, glyph)| &*glyph.layers[&LayerId(0)])
        .collect()
}

/// The closed contours of a case; the end point that repeats the start is dropped.
fn contours(path: &BezPath) -> Vec<Contour> {
    let mut all: Vec<Contour> = Vec::new();
    let point = |p: &kurbo::Point, kind| Point::new(p.x, p.y, kind);
    for el in path.elements() {
        let new = match el {
            PathEl::MoveTo(p) => {
                all.push(Contour::new(vec![point(p, PointKind::Line)]));
                continue;
            }
            PathEl::LineTo(p) => vec![point(p, PointKind::Line)],
            PathEl::CurveTo(a, b, p) => vec![
                point(a, PointKind::OffCurve),
                point(b, PointKind::OffCurve),
                point(p, PointKind::Curve),
            ],
            PathEl::QuadTo(a, p) => {
                vec![point(a, PointKind::OffCurve), point(p, PointKind::QCurve)]
            }
            PathEl::ClosePath => continue,
        };
        all.last_mut().unwrap().points.extend(new);
    }
    for contour in &mut all {
        let (first, last) = (&contour.points[0], contour.points.last().unwrap());
        if contour.points.len() > 1 && (first.x, first.y) == (last.x, last.y) {
            contour.points[0].kind = last.kind;
            contour.points.pop();
        }
    }
    all
}

/// The path of contours made of lines and cubic curves.
fn path(contours: &[Contour]) -> BezPath {
    let mut path = BezPath::new();
    for contour in contours {
        let mut points = contour.points.clone();
        points.push(points[0].clone());
        path.move_to((points[0].x, points[0].y));
        let mut offs = Vec::new();
        for p in &points[1..] {
            match (p.kind, offs.as_slice()) {
                (PointKind::OffCurve, _) => {
                    offs.push((p.x, p.y));
                    continue;
                }
                (_, []) => path.line_to((p.x, p.y)),
                (PointKind::Curve, [a, b]) => path.curve_to(*a, *b, (p.x, p.y)),
                other => panic!("unexpected segment {other:?}"),
            }
            offs.clear();
        }
        path.close_path();
    }
    path
}

fn square(x: f64, y: f64, size: f64) -> Vec<Contour> {
    contours(&cases::rect(x, y, x + size, y + size))
}

#[test]
fn the_boolean_cases_keep_their_area_and_lose_their_overlaps() {
    let mut cases = cases::synthetic();
    cases.extend(cases::fixtures().unwrap());
    let before = font(
        cases
            .iter()
            .map(|case| GlyphLayer {
                contours: contours(&case.path),
                ..GlyphLayer::default()
            })
            .collect(),
    );

    let removed = remove_overlaps(&before, &ENGINE).unwrap();
    let after = set_direction(&removed.font, Direction::PostScript).unwrap();

    let mut kept = 0;
    for (i, (case, layer)) in cases.iter().zip(layers(&after.font)).enumerate() {
        let result = oracle::compare(&case.path, &path(&layer.contours));
        let scale = result.reference_area.max(1.0);
        assert!(
            result.xor_area / scale < 1e-3,
            "{}: the filled area changed",
            case.name
        );
        assert!(
            result.overlap_area / scale < 1e-3,
            "{}: overlaps are left",
            case.name
        );
        assert!(
            result.mixed_winding_area() / scale < 1e-3,
            "{}: wrong direction",
            case.name
        );
        kept += usize::from(layers(&before)[i].contours == layers(&removed.font)[i].contours);
    }
    // Most cases overlap; the ones that do not must come back untouched.
    assert!(kept >= 4 && kept < cases.len() / 2, "{kept} untouched");
}

#[test]
fn a_font_is_prepared_end_to_end() {
    let component = |base: &str, x_scale, x_offset, y_offset| Component {
        base: Name::new(base).unwrap(),
        transform: Transform {
            x_scale,
            x_offset,
            y_offset,
            ..Transform::default()
        },
        identifier: None,
        lib: None,
    };
    let composite = |components| GlyphLayer {
        components,
        ..GlyphLayer::default()
    };
    let mut plain = composite(vec![]);
    plain.contours = square(0.2, 0.0, 100.0);
    let font = font(vec![
        plain,
        // Apart: stays a composite. Crossing and mirrored: becomes one contour.
        composite(vec![
            component("g0", 1.0, 0.0, 0.0),
            component("g0", 1.0, 0.0, 150.4),
        ]),
        composite(vec![
            component("g0", 1.0, 0.0, 0.0),
            component("g0", -1.0, 150.0, 50.0),
        ]),
    ]);

    let font = decompose(&font, ComponentPolicy::DecomposeNested)
        .unwrap()
        .font;
    let font = remove_overlaps(&font, &ENGINE).unwrap().font;
    let font = round(&font).unwrap().font;
    let font = set_direction(&font, Direction::PostScript).unwrap().font;

    let layers = layers(&font);
    assert_eq!(layers[1].components[1].transform.y_offset, 150.0);
    assert!(layers[2].components.is_empty());
    assert_eq!(layers[2].contours.len(), 1);
    let area = kurbo::Shape::area(&path(&layers[2].contours));
    assert_eq!(area, 2.0 * 10_000.0 - 50.0 * 50.0);
}

#[test]
fn an_open_contour_is_refused_by_name() {
    let mut open = square(0.0, 0.0, 10.0);
    open[0].points[0].kind = PointKind::Move;
    let font = font(vec![GlyphLayer {
        contours: open,
        ..GlyphLayer::default()
    }]);
    assert_eq!(
        remove_overlaps(&font, &ENGINE),
        Err(OpError::Boolean {
            glyph: Name::new("g0").unwrap(),
            reason: BooleanError::OpenContour,
        })
    );
}
