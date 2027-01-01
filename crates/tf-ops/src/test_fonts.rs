//! Small fonts and shapes for the unit tests.

use std::sync::Arc;

use tf_model::{
    Component, Contour, Font, Glyph, GlyphId, GlyphLayer, LayerId, Name, Point, PointKind, Source,
    SourceId, SourceLayer, Transform,
};

pub fn name(s: &str) -> Name {
    Name::new(s).unwrap()
}

/// A font with `masters` sources of one layer each; a glyph has one entry per master.
pub fn font(masters: u32, glyphs: Vec<(String, Vec<GlyphLayer>)>) -> Font {
    let source = |id| Source::new(SourceLayer::new(LayerId(id), name("public.default")));
    let mut font = Font::new(SourceId(0), source(0)).unwrap();
    for id in 1..masters {
        font.add_source(SourceId(id), source(id)).unwrap();
    }
    for (glyph_name, layers) in glyphs {
        let mut glyph = Glyph::new(name(&glyph_name));
        glyph.layers = (0..)
            .map(LayerId)
            .zip(layers.into_iter().map(Arc::new))
            .collect();
        font.insert_glyph(Arc::new(glyph)).unwrap();
    }
    font
}

/// A font with one master.
pub fn one_layer<S: Into<String>>(glyphs: Vec<(S, GlyphLayer)>) -> Font {
    let glyphs = glyphs
        .into_iter()
        .map(|(n, l)| (n.into(), vec![l]))
        .collect();
    font(1, glyphs)
}

pub fn layer(contours: Vec<Contour>, components: Vec<Component>) -> GlyphLayer {
    GlyphLayer {
        contours,
        components,
        ..GlyphLayer::default()
    }
}

pub fn id(font: &Font, glyph: &str) -> GlyphId {
    font.glyphs().id_of(glyph).unwrap()
}

/// The glyph's layer in the first master.
pub fn get<'a>(font: &'a Font, glyph: &str) -> &'a GlyphLayer {
    &font.glyph(id(font, glyph)).unwrap().layers[&LayerId(0)]
}

/// A counter-clockwise square with its lower left corner at `(x, y)`.
pub fn square(x: f64, y: f64, size: f64) -> Contour {
    let p = |x, y| Point::new(x, y, PointKind::Line);
    Contour::new(vec![
        p(x, y),
        p(x + size, y),
        p(x + size, y + size),
        p(x, y + size),
    ])
}

pub fn component(base: &str, transform: Transform) -> Component {
    Component {
        base: name(base),
        transform,
        identifier: None,
        lib: None,
    }
}

pub fn shift(x: f64, y: f64) -> Transform {
    Transform {
        x_offset: x,
        y_offset: y,
        ..Transform::default()
    }
}

pub fn scale(s: f64) -> Transform {
    Transform {
        x_scale: s,
        y_scale: s,
        ..Transform::default()
    }
}

pub fn mirror() -> Transform {
    Transform {
        x_scale: -1.0,
        ..Transform::default()
    }
}

pub fn coords(contour: &Contour) -> Vec<(f64, f64)> {
    contour.points.iter().map(|p| (p.x, p.y)).collect()
}
