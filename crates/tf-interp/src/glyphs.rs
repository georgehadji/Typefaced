//! Glyph data at a location: points, metrics, anchors and component transforms.

use tf_model::{Dimension, Font, GlyphId, GlyphLayer, Point, Transform};

use crate::compat::{layers_of, mismatches, start};
use crate::masters::{Masters, sum};
use crate::{InterpError, Mismatch};

/// Every glyph of the default master at `location`, in glyph table order, unrounded. A
/// `uservalue` goes through the axis `<map>`, an `xvalue` is a design value, and an axis that
/// `location` does not name is at its default.
///
/// Each glyph interpolates over the masters that have it, and each anchor over the masters
/// that have the anchor. Glyphs and anchors that the default master lacks are left out. What
/// does not interpolate (code points, guidelines, libs, names) comes from the default master.
/// Masters with other contours, point types or components are an error; other anchor names
/// are not ([`check_compatibility`](crate::check_compatibility) lists them too).
pub fn instance_glyphs(
    font: &Font,
    location: &[Dimension],
) -> Result<Vec<(GlyphId, GlyphLayer)>, InterpError> {
    let designspace = font.designspace().ok_or(InterpError::NoDesignspace)?;
    glyphs_at(font, &mut Masters::new(font, designspace, location)?)
}

/// [`instance_glyphs`] at the target of `masters`.
pub(crate) fn glyphs_at(
    font: &Font,
    masters: &mut Masters,
) -> Result<Vec<(GlyphId, GlyphLayer)>, InterpError> {
    let mut glyphs = Vec::new();
    for (id, glyph) in font.glyphs().iter() {
        let layers = layers_of(&glyph.layers, &masters.layers);
        let Some((_, base)) = layers.iter().find(|(master, _)| *master == masters.default) else {
            continue;
        };
        let found = mismatches(id, &glyph.name, &layers);
        if let Some(blocker) = found.into_iter().find(|m| m.reason != Mismatch::Anchors) {
            return Err(blocker.into());
        }
        glyphs.push((id, interpolate(base, &layers, masters)?));
    }
    Ok(glyphs)
}

/// `base`, the default master's layer, with its numbers interpolated over `layers`.
fn interpolate(
    base: &GlyphLayer,
    layers: &[(usize, &GlyphLayer)],
    masters: &mut Masters,
) -> Result<GlyphLayer, InterpError> {
    let mut out = base.clone();
    let weighted = masters.weigh(layers)?;
    out.width = sum(&weighted, |l| l.width);
    out.height = sum(&weighted, |l| l.height);
    for (c, contour) in out.contours.iter_mut().enumerate() {
        let (count, first) = (contour.points.len(), start(contour));
        let turned = |l: &GlyphLayer| start(&l.contours[c]) + count - first;
        let contours: Vec<(f64, (&[Point], usize))> = weighted
            .iter()
            .map(|(weight, l)| (*weight, (&*l.contours[c].points, turned(l))))
            .collect();
        for (p, point) in contour.points.iter_mut().enumerate() {
            point.x = sum(&contours, |(points, turn)| points[(p + turn) % count].x);
            point.y = sum(&contours, |(points, turn)| points[(p + turn) % count].y);
        }
    }
    for (c, component) in out.components.iter_mut().enumerate() {
        let part =
            |number: fn(&Transform) -> f64| sum(&weighted, |l| number(&l.components[c].transform));
        component.transform = Transform {
            x_scale: part(|t| t.x_scale),
            xy_scale: part(|t| t.xy_scale),
            yx_scale: part(|t| t.yx_scale),
            y_scale: part(|t| t.y_scale),
            x_offset: part(|t| t.x_offset),
            y_offset: part(|t| t.y_offset),
        };
    }
    for (i, anchor) in out.anchors.iter_mut().enumerate() {
        // The first anchor of a name pairs with the first one of that name elsewhere, and so on.
        let same = |l: &&GlyphLayer, nth: usize| {
            let mut named = l.anchors.iter().filter(|a| a.name == anchor.name);
            named.nth(nth).map(|a| (a.x, a.y))
        };
        let earlier = &base.anchors[..i];
        let nth = earlier.iter().filter(|a| a.name == anchor.name).count();
        let found: Vec<(usize, (f64, f64))> = layers
            .iter()
            .filter_map(|(master, l)| Some((*master, same(l, nth)?)))
            .collect();
        let weighted = masters.weigh(&found)?;
        anchor.x = sum(&weighted, |(x, _)| x);
        anchor.y = sum(&weighted, |(_, y)| y);
    }
    Ok(out)
}
