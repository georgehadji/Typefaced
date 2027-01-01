//! Whether the masters of a glyph interpolate: same contours, point types, components and
//! anchor names.

use std::fmt;
use std::sync::Arc;

use tf_model::{Contour, Font, GlyphId, GlyphLayer, LayerId, Name, Point, PointKind};

/// One way in which a master of a glyph differs from the first master that has the glyph.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("glyph {name:?}, master {master}: {reason}", name = name.as_str())]
pub struct Incompatibility {
    pub glyph: GlyphId,
    pub name: Name,
    /// Index of the master in the designspace's `masters`.
    pub master: usize,
    pub reason: Mismatch,
}

/// What differs. Contours count from 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mismatch {
    ContourCount {
        expected: usize,
        found: usize,
    },
    PointCount {
        contour: usize,
        expected: usize,
        found: usize,
    },
    PointTypes {
        contour: usize,
    },
    /// The base glyphs, in order.
    Components,
    /// The anchor names, in any order. An instance still has the default master's anchors.
    Anchors,
}

impl fmt::Display for Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ContourCount { expected, found } => {
                write!(
                    f,
                    "a different number of contours ({found}, not {expected})"
                )
            }
            Self::PointCount {
                contour,
                expected,
                found,
            } => write!(
                f,
                "contour {contour} has a different number of points ({found}, not {expected})"
            ),
            Self::PointTypes { contour } => write!(f, "contour {contour} has other point types"),
            Self::Components => f.write_str("other component glyphs"),
            Self::Anchors => f.write_str("other anchor names"),
        }
    }
}

/// Every difference between the masters of a glyph, in glyph table order. All but
/// [`Mismatch::Anchors`] stop [`instance_glyphs`](crate::instance_glyphs). Empty for a font
/// without a designspace.
pub fn check_compatibility(font: &Font) -> Vec<Incompatibility> {
    let masters = master_layers(font);
    let mut found = Vec::new();
    for (id, glyph) in font.glyphs().iter() {
        let layers = layers_of(&glyph.layers, &masters);
        found.extend(mismatches(id, &glyph.name, &layers));
    }
    found
}

/// The layer that holds each master's glyphs, in the order of the designspace's `masters`.
pub(crate) fn master_layers(font: &Font) -> Vec<LayerId> {
    let masters = font.designspace().into_iter().flat_map(|d| &d.masters);
    masters
        .filter_map(|m| {
            m.layer
                .or_else(|| Some(font.source(m.source)?.layers.first()?.id))
        })
        .collect()
}

/// The masters that have the glyph: their index and their layer of it.
pub(crate) fn layers_of<'a>(
    layers: &'a std::collections::BTreeMap<LayerId, Arc<GlyphLayer>>,
    masters: &[LayerId],
) -> Vec<(usize, &'a GlyphLayer)> {
    let masters = masters.iter().enumerate();
    masters
        .filter_map(|(i, id)| Some((i, &**layers.get(id)?)))
        .collect()
}

/// Compares every master's layer with the first one.
pub(crate) fn mismatches(
    glyph: GlyphId,
    name: &Name,
    layers: &[(usize, &GlyphLayer)],
) -> Vec<Incompatibility> {
    let Some(((_, first), others)) = layers.split_first() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for (master, layer) in others {
        found.extend(
            compare(first, layer)
                .into_iter()
                .map(|reason| Incompatibility {
                    glyph,
                    name: name.clone(),
                    master: *master,
                    reason,
                }),
        );
    }
    found
}

fn compare(a: &GlyphLayer, b: &GlyphLayer) -> Vec<Mismatch> {
    let mut found = Vec::new();
    if a.contours.len() == b.contours.len() {
        for (contour, (a, b)) in a.contours.iter().zip(&b.contours).enumerate() {
            let (expected, count) = (a.points.len(), b.points.len());
            if expected != count {
                found.push(Mismatch::PointCount {
                    contour,
                    expected,
                    found: count,
                });
            } else if !aligned(a).map(|p| p.kind).eq(aligned(b).map(|p| p.kind)) {
                found.push(Mismatch::PointTypes { contour });
            }
        }
    } else {
        found.push(Mismatch::ContourCount {
            expected: a.contours.len(),
            found: b.contours.len(),
        });
    }
    let bases =
        |l: &GlyphLayer| -> Vec<Name> { l.components.iter().map(|c| c.base.clone()).collect() };
    if bases(a) != bases(b) {
        found.push(Mismatch::Components);
    }
    let names = |l: &GlyphLayer| -> Vec<Option<Name>> {
        let mut names: Vec<_> = l.anchors.iter().map(|a| a.name.clone()).collect();
        names.sort();
        names
    };
    if names(a) != names(b) {
        found.push(Mismatch::Anchors);
    }
    found
}

/// Index of the first on-curve point, where the outline of a contour starts. Masters may store
/// the same closed contour from another point, such as the off-curves before it.
pub(crate) fn start(contour: &Contour) -> usize {
    let mut points = contour.points.iter();
    points
        .position(|p| p.kind != PointKind::OffCurve)
        .unwrap_or(0)
}

fn aligned(contour: &Contour) -> impl Iterator<Item = &Point> {
    let points = contour.points.iter().cycle().skip(start(contour));
    points.take(contour.points.len())
}
