//! Instances of real families. They need the corpus (`cargo xtask corpus fetch`), so they are
//! ignored by default.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use tf_interp::{check_compatibility, instance};
use tf_model::{Dimension, Font, Instance, PointKind};

const SOURCE_SANS: &str = "source-sans-upright/Upright/SourceSans3VF-Upright.designspace";

fn load(path: &str) -> Font {
    let cache = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/.cache");
    tf_io::load_designspace(&cache.join(path)).unwrap().0
}

#[test]
#[ignore = "needs the corpus: cargo xtask corpus fetch"]
fn every_instance_of_the_corpus_families_builds() {
    for (path, instances, glyphs) in [
        (SOURCE_SANS, 7, 2492),
        ("exo-2/Exo2-Italic.designspace", 9, 1031),
        ("exo-2/Exo2.designspace", 9, 1032),
    ] {
        let font = load(path);
        let all = font.designspace().unwrap().instances.clone();
        assert_eq!(all.len(), instances, "{path}");
        for wanted in all {
            let made = instance(&font, &wanted).unwrap();
            assert_eq!(made.glyphs().len(), glyphs, "{path}");
            let source = made.source(made.default_source()).unwrap();
            assert_eq!(source.font_info.style_name(), wanted.stylename.as_deref());
            // Real masters leave no component without its glyph, rules included.
            assert_eq!(made.warnings(), [], "{path}");
        }
    }
}

#[test]
#[ignore = "needs the corpus: cargo xtask corpus fetch"]
fn source_sans_glyphs_match_the_fonttools_instancer() {
    let font = load(SOURCE_SANS);
    assert!(!check_compatibility(&font).is_empty(), "anchors differ");
    let light = Instance {
        location: vec![Dimension {
            name: "weight".into(),
            uservalue: Some(300.0),
            ..Dimension::default()
        }],
        ..Instance::default()
    };
    let made = instance(&font, &light).unwrap();

    let mut lines = include_str!("data/source-sans-light.txt").lines().skip(1);
    let mut contours = [].iter();
    let mut compared = 0;
    for line in &mut lines {
        if let Some(header) = line.strip_prefix("glyph ") {
            assert!(contours.next().is_none(), "contours left before {header}");
            let (name, width) = header.split_once(' ').unwrap();
            let id = made.glyphs().id_of(name).unwrap();
            let layer = &made.glyph(id).unwrap().layers[&made.default_layer()];
            close(layer.width, width);
            contours = layer.contours.iter();
            continue;
        }
        let points = &contours.next().unwrap().points;
        let on_curve = |p: &tf_model::Point| p.kind != PointKind::OffCurve;
        let start = points.iter().position(on_curve).unwrap();
        let expected: Vec<&str> = line.split(' ').collect();
        assert_eq!(points.len(), expected.len());
        for (point, expected) in points.iter().cycle().skip(start).zip(expected) {
            let (x, y) = expected.split_once(',').unwrap();
            close(point.x, x);
            close(point.y, y);
            compared += 1;
        }
    }
    assert!(contours.next().is_none());
    assert!(compared > 100, "{compared} points");
}

/// Equal to within one unit after rounding.
#[track_caller]
fn close(found: f64, expected: &str) {
    let expected: f64 = expected.parse().unwrap();
    let apart = (found.round() - expected.round()).abs();
    assert!(apart <= 1.0, "{found} is not {expected}");
}
