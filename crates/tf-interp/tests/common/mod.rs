//! Small designspaces built in the tests.

use std::sync::Arc;

use tf_model::{
    Anchor, Axis, Component, Contour, Designspace, Dimension, Font, Glyph, GlyphLayer, LayerId,
    Master, Name, Point, PointKind, Source, SourceId, SourceLayer, Transform,
};

const AXES: [&str; 2] = ["Weight", "Width"];

pub fn name(s: &str) -> Name {
    Name::new(s).unwrap()
}

/// Design coordinates, in the order of [`AXES`].
pub fn at(values: &[f64]) -> Vec<Dimension> {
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
pub fn font(locations: &[&[f64]], glyphs: &[(&str, Vec<Option<GlyphLayer>>)]) -> Font {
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

pub fn edit_designspace(font: &mut Font, edit: impl FnOnce(&mut Designspace)) {
    let mut designspace = (**font.designspace().unwrap()).clone();
    edit(&mut designspace);
    font.set_designspace(Some(designspace)).unwrap();
}

/// A glyph in which every number is `v`.
pub fn glyph(v: f64) -> GlyphLayer {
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
