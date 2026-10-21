//! The synthetic fonts and edits that the `commit` and `memory` benches share.

use std::sync::Arc;

use tf_commands::Command;
use tf_commands::command::{GlyphId as WireGlyphId, GlyphMovePoints, LayerId as WireLayerId};
use tf_model::{
    Contour, Font, Glyph, GlyphLayer, LayerId, ModelError, Name, Point, PointKind, Source,
    SourceId, SourceLayer,
};

const LAYER: LayerId = LayerId(0);

/// One closed contour of 100 points: a line point, then 33 cubic segments.
fn contour(dx: f64, dy: f64) -> Contour {
    let points = (0..100)
        .map(|i| {
            let kind = match i {
                0 => PointKind::Line,
                _ if i % 3 == 0 => PointKind::Curve,
                _ => PointKind::OffCurve,
            };
            Point::new(dx + f64::from(i), dy + f64::from(i % 7), kind)
        })
        .collect();
    Contour::new(points)
}

/// A glyph of `points` points (a multiple of 100) at `dx`, its own outline.
fn glyph(name: &str, points: u32, dx: f64) -> Result<Arc<Glyph>, ModelError> {
    let layer = GlyphLayer {
        width: 600.0,
        contours: (0..points / 100)
            .map(|c| contour(dx, f64::from(c) * 10.0))
            .collect(),
        ..GlyphLayer::default()
    };
    let mut glyph = Glyph::new(Name::new(name)?);
    glyph.layers.insert(LAYER, Arc::new(layer));
    Ok(Arc::new(glyph))
}

/// A font of `glyphs` glyphs of 100 points each, every outline distinct; glyph 0 has
/// `first` points instead.
pub fn font(glyphs: u32, first: u32) -> Result<Font, ModelError> {
    let source = Source::new(SourceLayer::new(LAYER, Name::new("public.default")?));
    let mut font = Font::new(SourceId(0), source)?;
    for i in 0..glyphs {
        let points = if i == 0 { first } else { 100 };
        font.insert_glyph(glyph(&format!("g{i}"), points, f64::from(i))?)?;
    }
    Ok(font)
}

/// `glyph.movePoints` of the first `count` points of glyph `id`, to positions that depend
/// on `step`, so consecutive steps always move them.
pub fn move_points(id: u32, count: u32, step: u32) -> GlyphMovePoints {
    GlyphMovePoints {
        id: WireGlyphId(id),
        layer: WireLayerId(LAYER.0),
        indices: (0..count).collect(),
        coords: (0..count)
            .flat_map(|i| [f64::from(i), 1000.0 + f64::from(step)])
            .collect(),
    }
}

/// One single-point edit of glyph `id`, as a command.
pub fn edit(id: u32, step: u32) -> Command {
    Command::GlyphMovePoints(move_points(id, 1, step))
}
