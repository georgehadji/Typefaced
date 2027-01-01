//! Glyph instances of small designspaces built in the test, and the property that an instance
//! at a master's location is that master.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use proptest::prelude::*;
use tf_interp::{Incompatibility, InterpError, Mismatch, check_compatibility, instance_glyphs};
use tf_model::{
    Anchor, Axis, AxisMapping, Component, Contour, Designspace, Dimension, Font, Glyph, GlyphId,
    GlyphLayer, LayerId, Master, Name, Point, PointKind, Source, SourceId, SourceLayer, Transform,
};

const AXES: [&str; 2] = ["Weight", "Width"];

fn name(s: &str) -> Name {
    Name::new(s).unwrap()
}

/// Design coordinates, in the order of [`AXES`].
fn at(values: &[f64]) -> Vec<Dimension> {
    let axes = AXES.iter().zip(values);
    axes.map(|(axis, value)| Dimension {
        name: (*axis).into(),
        xvalue: Some(*value),
        ..Dimension::default()
    })
    .collect()
}

/// One source per master location and two axes of -100, 0, 100. `glyphs` gives each glyph's
/// layer in every master; `None` where the master lacks the glyph.
fn font(locations: &[&[f64]], glyphs: &[(&str, Vec<Option<GlyphLayer>>)]) -> Font {
    let source = |i: usize| {
        let layer = LayerId(u32::try_from(i).unwrap());
        Source::new(SourceLayer::new(layer, name("public.default")))
    };
    let id = |i: usize| SourceId(u32::try_from(i).unwrap());
    let mut font = Font::new(id(0), source(0)).unwrap();
    for i in 1..locations.len() {
        font.add_source(id(i), source(i)).unwrap();
    }
    let axis = |axis: &str| Axis {
        name: axis.into(),
        minimum: Some(-100.0),
        maximum: Some(100.0),
        ..Axis::default()
    };
    let masters = locations.iter().enumerate().map(|(i, location)| Master {
        name: None,
        familyname: None,
        stylename: None,
        filename: format!("{i}.ufo"),
        source: id(i),
        layer: None,
        localised_family_names: Vec::new(),
        location: at(location),
    });
    font.set_designspace(Some(Designspace {
        axes: AXES.into_iter().map(axis).collect(),
        masters: masters.collect(),
        ..Designspace::default()
    }))
    .unwrap();
    for (glyph_name, layers) in glyphs {
        let mut glyph = Glyph::new(name(glyph_name));
        for (i, layer) in layers.iter().enumerate() {
            if let Some(layer) = layer {
                let id = LayerId(u32::try_from(i).unwrap());
                glyph.layers.insert(id, Arc::new(layer.clone()));
            }
        }
        font.insert_glyph(Arc::new(glyph)).unwrap();
    }
    font
}

fn edit_designspace(font: &mut Font, edit: impl FnOnce(&mut Designspace)) {
    let mut designspace = (**font.designspace().unwrap()).clone();
    edit(&mut designspace);
    font.set_designspace(Some(designspace)).unwrap();
}

/// A glyph in which every number is `v`.
fn glyph(v: f64) -> GlyphLayer {
    let kinds = [
        PointKind::Line,
        PointKind::OffCurve,
        PointKind::OffCurve,
        PointKind::Curve,
    ];
    let anchor = |anchor: &str| Anchor {
        x: v,
        y: v,
        name: Some(name(anchor)),
        color: None,
        identifier: None,
        lib: None,
    };
    GlyphLayer {
        width: v,
        height: v,
        contours: vec![Contour::new(
            kinds.map(|kind| Point::new(v, v, kind)).to_vec(),
        )],
        components: vec![Component {
            base: name("base"),
            transform: Transform {
                x_scale: v,
                xy_scale: v,
                yx_scale: v,
                y_scale: v,
                x_offset: v,
                y_offset: v,
            },
            identifier: None,
            lib: None,
        }],
        anchors: vec![anchor("top"), anchor("bottom")],
        ..GlyphLayer::default()
    }
}

fn instance(font: &Font, values: &[f64]) -> GlyphLayer {
    let mut glyphs = instance_glyphs(font, &at(values)).unwrap();
    assert_eq!(glyphs.len(), 1);
    glyphs.remove(0).1
}

#[test]
fn halfway_between_two_masters_every_number_is_the_midpoint() {
    let font = font(
        &[&[0.0, 0.0], &[100.0, 0.0]],
        &[("A", vec![Some(glyph(10.0)), Some(glyph(30.0))])],
    );
    assert_eq!(instance(&font, &[50.0]), glyph(20.0));
}

#[test]
fn an_avar_map_moves_the_instance() {
    let mut font = font(
        &[&[0.0], &[100.0]],
        &[("A", vec![Some(glyph(0.0)), Some(glyph(200.0))])],
    );
    edit_designspace(&mut font, |designspace| {
        let weight = &mut designspace.axes[0];
        (weight.minimum, weight.default) = (Some(400.0), 400.0);
        weight.maximum = Some(700.0);
        let map = [(400.0, 0.0), (500.0, 20.0), (700.0, 100.0)];
        let points = map.map(|(input, output)| AxisMapping { input, output });
        weight.map = Some(points.to_vec());
    });
    let user = Dimension {
        name: "Weight".into(),
        uservalue: Some(600.0),
        ..Dimension::default()
    };
    // User 600 is halfway from 500 to 700: design 60, so 60 % of the way to the bold.
    let glyphs = instance_glyphs(&font, &[user]).unwrap();
    assert_eq!(glyphs[0].1, glyph(120.0));
}

#[test]
fn a_master_off_the_corner_matches_the_spec_formula() {
    let values = [0.0, 100.0, 40.0, 400.0];
    let font = font(
        &[&[0.0, 0.0], &[100.0, 0.0], &[0.0, 100.0], &[50.0, 100.0]],
        &[("A", values.map(|v| Some(glyph(v))).to_vec())],
    );
    // Deltas: 100 (weight), 40 (width), and 400 - 0.5 * 100 - 40 = 310 for the last master,
    // whose region is 0..0.5..1 by 0..1..1.
    let expected = |x: f64, y: f64| {
        let last = if x < 0.5 { x / 0.5 } else { (1.0 - x) / 0.5 } * y;
        100.0 * x + 40.0 * y + 310.0 * last
    };
    for (x, y) in [(0.25, 0.5), (0.75, 1.0), (1.0, 1.0), (0.5, 0.25)] {
        let found = instance(&font, &[x * 100.0, y * 100.0]).width;
        assert!((found - expected(x, y)).abs() < 1e-9, "{x}, {y}: {found}");
    }
}

#[test]
fn a_sparse_glyph_interpolates_over_the_masters_that_have_it() {
    let font = font(
        &[&[0.0], &[50.0], &[100.0]],
        &[
            ("all", [0.0, 80.0, 100.0].map(|v| Some(glyph(v))).to_vec()),
            ("sparse", vec![Some(glyph(0.0)), None, Some(glyph(100.0))]),
            ("no default", vec![None, Some(glyph(0.0)), Some(glyph(0.0))]),
        ],
    );
    let glyphs = instance_glyphs(&font, &at(&[50.0])).unwrap();
    let widths: Vec<(GlyphId, f64)> = glyphs.iter().map(|(id, l)| (*id, l.width)).collect();
    assert_eq!(widths, [(GlyphId(0), 80.0), (GlyphId(1), 50.0)]);
}

#[test]
fn a_master_can_be_a_layer_of_another_masters_source() {
    let mut font = font(&[&[0.0]], &[]);
    let mut source = (**font.source(SourceId(0)).unwrap()).clone();
    source
        .layers
        .push(SourceLayer::new(LayerId(9), name("bold")));
    font.replace_source(SourceId(0), Arc::new(source)).unwrap();
    edit_designspace(&mut font, |designspace| {
        let bold = Master {
            layer: Some(LayerId(9)),
            location: at(&[100.0]),
            ..designspace.masters[0].clone()
        };
        designspace.masters.push(bold);
    });
    let mut a = Glyph::new(name("A"));
    a.layers.insert(LayerId(0), Arc::new(glyph(0.0)));
    a.layers.insert(LayerId(9), Arc::new(glyph(10.0)));
    font.insert_glyph(Arc::new(a)).unwrap();
    assert_eq!(instance(&font, &[50.0]), glyph(5.0));
}

#[test]
fn closed_contours_line_up_at_their_first_on_curve_point() {
    let contour = |v: f64| {
        let mut layer = glyph(v);
        for (i, point) in layer.contours[0].points.iter_mut().enumerate() {
            point.x += f64::from(u8::try_from(i).unwrap());
        }
        layer
    };
    // The bold is stored from the off-curves that end the regular's contour.
    let mut regular = contour(0.0);
    regular.contours[0].points.rotate_left(3);
    let mut bold = contour(10.0);
    bold.contours[0].points.rotate_left(1);
    let font = font(
        &[&[0.0], &[100.0]],
        &[("A", vec![Some(regular), Some(bold)])],
    );
    assert!(check_compatibility(&font).is_empty());
    let found = instance(&font, &[50.0]);
    let xs = found.contours[0].points.iter().map(|p| p.x);
    // The regular starts at its curve point (3), the bold at its first on-curve, also 3.
    assert_eq!(xs.collect::<Vec<_>>(), [8.0, 5.0, 6.0, 7.0]);
}

#[test]
fn anchors_match_by_name_over_the_masters_that_have_them() {
    let anchors = |v: f64, names: &[&str]| {
        let mut layer = glyph(v);
        let template = layer.anchors[0].clone();
        let named = names.iter().map(|n| Anchor {
            name: Some(name(n)),
            ..template.clone()
        });
        layer.anchors = named.collect();
        layer
    };
    let mut regular = anchors(0.0, &["top", "twice", "twice", "bottom"]);
    regular.codepoints.push('A');
    regular.anchors[2].x = 10.0;
    let middle = anchors(80.0, &["bottom"]);
    let mut bold = anchors(100.0, &["twice", "bottom", "extra", "top", "twice"]);
    bold.anchors[4].x = 30.0;
    let font = font(
        &[&[0.0], &[50.0], &[100.0]],
        &[("A", vec![Some(regular), Some(middle), Some(bold)])],
    );
    let found = instance(&font, &[50.0]);
    let anchors: Vec<(&str, f64)> = found
        .anchors
        .iter()
        .map(|a| (a.name.as_ref().unwrap().as_str(), a.x))
        .collect();
    assert_eq!(
        anchors,
        [
            ("top", 50.0),
            ("twice", 50.0),
            ("twice", 20.0),
            ("bottom", 80.0)
        ]
    );
    // What does not interpolate comes from the default master.
    assert_eq!(found.codepoints[..], ['A']);
}

#[test]
fn every_incompatibility_is_listed_and_refused() {
    let mut other = glyph(0.0);
    other.components[0].base = name("other");
    other.anchors.pop();
    other.contours.push(other.contours[0].clone());
    let mut points = glyph(0.0);
    points.anchors.pop();
    points.contours[0].points.drain(1..);
    let mut kinds = glyph(0.0);
    kinds.contours[0].points[3].kind = PointKind::QCurve;
    let mut reordered = glyph(0.0);
    reordered.anchors.reverse();
    let font = font(
        &[&[0.0], &[50.0], &[100.0]],
        &[
            ("good", vec![Some(glyph(0.0)), None, Some(reordered)]),
            ("bad", vec![Some(glyph(0.0)), Some(points), Some(other)]),
            ("kinds", vec![Some(glyph(0.0)), None, Some(kinds)]),
        ],
    );
    let bad = |glyph: u32, glyph_name: &str, master, reason| Incompatibility {
        glyph: GlyphId(glyph),
        name: name(glyph_name),
        master,
        reason,
    };
    let points = Mismatch::PointCount {
        contour: 0,
        expected: 4,
        found: 1,
    };
    let contours = Mismatch::ContourCount {
        expected: 1,
        found: 2,
    };
    let all = [
        bad(1, "bad", 1, points),
        bad(1, "bad", 1, Mismatch::Anchors),
        bad(1, "bad", 2, contours),
        bad(1, "bad", 2, Mismatch::Components),
        bad(1, "bad", 2, Mismatch::Anchors),
        bad(2, "kinds", 2, Mismatch::PointTypes { contour: 0 }),
    ];
    assert_eq!(check_compatibility(&font), all);
    let messages: Vec<String> = all.iter().map(ToString::to_string).collect();
    assert_eq!(
        messages,
        [
            "glyph \"bad\", master 1: contour 0 has a different number of points (1, not 4)",
            "glyph \"bad\", master 1: other anchor names",
            "glyph \"bad\", master 2: a different number of contours (2, not 1)",
            "glyph \"bad\", master 2: other component glyphs",
            "glyph \"bad\", master 2: other anchor names",
            "glyph \"kinds\", master 2: contour 0 has other point types",
        ]
    );
    assert_eq!(
        instance_glyphs(&font, &at(&[10.0])),
        Err(InterpError::Incompatible(all[0].clone()))
    );
}

#[test]
fn bad_locations_and_designspaces_are_refused() {
    let glyphs = [("A", vec![Some(glyph(0.0)), Some(glyph(1.0))])];
    let mut font = font(&[&[0.0], &[100.0]], &glyphs);
    assert_eq!(
        instance_glyphs(&font, &at(&[101.0])),
        Err(InterpError::OutOfRange {
            axis: "Weight".into()
        })
    );
    edit_designspace(&mut font, |d| d.masters[1].location = at(&[0.0]));
    assert_eq!(
        instance_glyphs(&font, &[]),
        Err(InterpError::DuplicateLocation)
    );
    edit_designspace(&mut font, |d| {
        d.masters[0].location = at(&[1.0]);
        d.masters[1].location = at(&[2.0]);
    });
    assert_eq!(
        instance_glyphs(&font, &[]),
        Err(InterpError::NoDefaultMaster)
    );
    font.set_designspace(None).unwrap();
    assert_eq!(instance_glyphs(&font, &[]), Err(InterpError::NoDesignspace));
    assert!(check_compatibility(&font).is_empty());
}

/// The same glyph with every coordinate moved by the next of `offsets`.
fn moved(layer: &GlyphLayer, offsets: &[i16]) -> GlyphLayer {
    let mut offsets = offsets.iter().cycle().map(|o| f64::from(*o) / 7.0);
    let mut next = || offsets.next().unwrap();
    let mut layer = layer.clone();
    layer.width += next();
    layer.height += next();
    for point in layer.contours.iter_mut().flat_map(|c| &mut c.points) {
        point.x += next();
        point.y += next();
    }
    for anchor in &mut layer.anchors {
        anchor.x += next();
        anchor.y += next();
    }
    for component in &mut layer.components {
        component.transform.x_scale += next();
        component.transform.y_offset += next();
    }
    layer
}

proptest! {
    /// Masters anywhere on a 5 by 5 grid, the default (place 12) among them.
    #[test]
    fn an_instance_at_a_master_is_that_master(
        base in tf_model::testing::glyph_layer(vec![name("base")]),
        mut places in prop::sample::subsequence((0..25).collect::<Vec<i32>>(), 0..8),
        offsets in prop::collection::vec(prop::collection::vec(any::<i16>(), 1..12), 9),
    ) {
        if !places.contains(&12) {
            places.push(12);
        }
        let locations: Vec<[f64; 2]> = places
            .iter()
            .map(|p| [f64::from(p % 5 - 2) * 50.0, f64::from(p / 5 - 2) * 50.0])
            .collect();
        let layers: Vec<GlyphLayer> = offsets
            .iter()
            .take(locations.len())
            .map(|o| moved(&base, o))
            .collect();
        let refs: Vec<&[f64]> = locations.iter().map(|l| &l[..]).collect();
        let font = font(&refs, &[("A", layers.iter().cloned().map(Some).collect())]);
        prop_assert!(check_compatibility(&font).is_empty());
        for (location, layer) in locations.iter().zip(&layers) {
            prop_assert_eq!(&instance(&font, location), layer);
        }
    }
}
