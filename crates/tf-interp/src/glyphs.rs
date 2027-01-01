//! Glyph data at a location: points, metrics, anchors and component transforms.

use std::collections::BTreeMap;

use tf_model::{Dimension, Font, GlyphId, GlyphLayer, Point, Transform};

use crate::axes::normalise;
use crate::compat::{layers_of, master_layers, mismatches, start};
use crate::model::VariationModel;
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
    let locations = designspace
        .masters
        .iter()
        .map(|master| normalise(designspace, &master.location))
        .collect::<Result<Vec<_>, _>>()?;
    let default = locations
        .iter()
        .position(|l| l.iter().all(|v| *v == 0.0))
        .ok_or(InterpError::NoDefaultMaster)?;
    let mut weights = Weights {
        locations,
        target: normalise(designspace, location)?,
        known: BTreeMap::new(),
    };
    let masters = master_layers(font);

    let mut glyphs = Vec::new();
    for (id, glyph) in font.glyphs().iter() {
        let layers = layers_of(&glyph.layers, &masters);
        let Some((_, base)) = layers.iter().find(|(master, _)| *master == default) else {
            continue;
        };
        let found = mismatches(id, &glyph.name, &layers);
        if let Some(blocker) = found.into_iter().find(|m| m.reason != Mismatch::Anchors) {
            return Err(blocker.into());
        }
        glyphs.push((id, interpolate(base, &layers, &mut weights)?));
    }
    Ok(glyphs)
}

/// The weight of each master at the target. Most glyphs are in the same masters, so the
/// weights are kept per set of masters.
struct Weights {
    locations: Vec<Vec<f64>>,
    target: Vec<f64>,
    known: BTreeMap<Vec<usize>, Vec<f64>>,
}

impl Weights {
    /// Pairs the value of each master with its weight, without the masters that do not count.
    fn pair<T: Copy>(&mut self, values: &[(usize, T)]) -> Result<Vec<(f64, T)>, InterpError> {
        let masters: Vec<usize> = values.iter().map(|(master, _)| *master).collect();
        if !self.known.contains_key(&masters) {
            let at: Vec<&[f64]> = masters.iter().map(|m| &*self.locations[*m]).collect();
            let weights = VariationModel::new(&at)?.weights(&self.target);
            self.known.insert(masters.clone(), weights);
        }
        let weights = self.known[&masters].iter().zip(values);
        Ok(weights
            .filter(|(weight, _)| **weight != 0.0)
            .map(|(weight, (_, value))| (*weight, *value))
            .collect())
    }
}

fn sum<T: Copy>(values: &[(f64, T)], number: impl Fn(T) -> f64) -> f64 {
    values.iter().map(|(w, value)| w * number(*value)).sum()
}

/// `base`, the default master's layer, with its numbers interpolated over `layers`.
fn interpolate(
    base: &GlyphLayer,
    layers: &[(usize, &GlyphLayer)],
    weights: &mut Weights,
) -> Result<GlyphLayer, InterpError> {
    let mut out = base.clone();
    let weighted = weights.pair(layers)?;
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
        let weighted = weights.pair(&found)?;
        anchor.x = sum(&weighted, |(x, _)| x);
        anchor.y = sum(&weighted, |(_, y)| y);
    }
    Ok(out)
}
