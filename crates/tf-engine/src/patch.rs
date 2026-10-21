//! Patches for the UI replica (ADR-0002, implementation plan §7.2): [`patch`] turns what a
//! command, undo or redo touched into a [`Patch`], read from the state after it. Its cost
//! follows the change, not the font (§5.12).
//!
//! - [`Touched::Points`]: the moved points only, with their new coordinates;
//! - [`Touched::GlyphLayer`]: the layer's whole packed outline and a `layer` op;
//! - [`Touched::Glyph`]: a `glyph` op, then every layer as above;
//! - font data and the designspace: a `fontData` or `designspace` op naming what to read
//!   again.
//!
//! A wider entry covers a narrower one: points of a layer that is sent whole are not sent
//! again.

use std::collections::{BTreeMap, BTreeSet};

use tf_commands::Patch;
use tf_commands::command::{
    GlyphId as WireGlyphId, GlyphMovePoints, LayerId as WireLayerId, SourceId,
};
use tf_commands::patch::{FontEntity, OutlinePatch, PatchOp};
use tf_commands::query::GlyphField;
use tf_model::{Font, GlyphId, LayerId};

use crate::document::DocState;
use crate::map;
use crate::query;
use crate::reduce::Touched;

/// The patch that brings a replica to `state`, given what changed since its revision.
pub fn patch(state: &DocState, touched: &BTreeSet<Touched>) -> Patch {
    let font = &state.font;
    let mut patch = Patch {
        revision: state.revision.0,
        ..Patch::default()
    };
    let glyphs: BTreeSet<GlyphId> = touched
        .iter()
        .filter_map(|t| match t {
            Touched::Glyph(id) => Some(*id),
            _ => None,
        })
        .collect();
    let mut layers = BTreeSet::new();
    for &id in &glyphs {
        let glyph = font.glyph(id);
        patch.ops.push(PatchOp::Glyph {
            glyph: WireGlyphId(id.0),
            summary: glyph.map(|g| query::summary(font, id, g)),
        });
        layers.extend(
            glyph
                .into_iter()
                .flat_map(|g| g.layers.keys().map(move |&l| (id, l))),
        );
    }
    layers.extend(touched.iter().filter_map(|t| match t {
        Touched::GlyphLayer(id, layer) if !glyphs.contains(id) => Some((*id, *layer)),
        _ => None,
    }));
    let mut points: BTreeMap<(GlyphId, LayerId), BTreeSet<u32>> = BTreeMap::new();
    for t in touched {
        let (source, entity) = match t {
            Touched::Glyph(_) | Touched::GlyphLayer(..) => continue,
            Touched::Points(id, layer, indices) => {
                if !glyphs.contains(id) && !layers.contains(&(*id, *layer)) {
                    points.entry((*id, *layer)).or_default().extend(indices);
                }
                continue;
            }
            Touched::FontInfo(source, key) => (source, FontEntity::Info { key: key.clone() }),
            Touched::KerningPair(source, left, right) => (
                source,
                FontEntity::KerningPair {
                    left: left.to_string(),
                    right: right.to_string(),
                },
            ),
            Touched::Group(source, name) => (
                source,
                FontEntity::Group {
                    name: name.to_string(),
                },
            ),
            Touched::Features(source) => (source, FontEntity::Features),
            Touched::SourceLib(source, key) => (source, FontEntity::Lib { key: key.clone() }),
            Touched::Layers(source) => (source, FontEntity::Layers),
            Touched::Designspace => {
                patch.ops.push(PatchOp::Designspace);
                continue;
            }
        };
        patch.ops.push(PatchOp::FontData {
            source: SourceId(source.0),
            entity,
        });
    }
    for (id, layer) in layers {
        whole_layer(&mut patch, font, id, layer);
    }
    for ((id, layer), indices) in points {
        match moved(font, id, layer, &indices) {
            Some(section) => patch.points.push(section),
            // The layer no longer has those points: send it whole.
            None => whole_layer(&mut patch, font, id, layer),
        }
    }
    patch
}

/// A `layer` op and the whole outline of one glyph layer, or a `layer` op with no data when
/// the layer is gone.
fn whole_layer(patch: &mut Patch, font: &Font, id: GlyphId, layer: LayerId) {
    let data = font.glyph(id).and_then(|g| g.layers.get(&layer));
    if let Some(data) = data {
        patch.outlines.push(OutlinePatch {
            glyph: WireGlyphId(id.0),
            layer: WireLayerId(layer.0),
            outline: map::packed_outline(&data.contours),
        });
    }
    patch.ops.push(PatchOp::Layer {
        glyph: WireGlyphId(id.0),
        layer: WireLayerId(layer.0),
        data: data.map(|d| query::glyph_layer(layer, d, |f| f != GlyphField::Outline)),
    });
}

/// The positions of the points `indices` of one layer; `None` when the layer or one of
/// the points is missing.
fn moved(
    font: &Font,
    id: GlyphId,
    layer: LayerId,
    indices: &BTreeSet<u32>,
) -> Option<GlyphMovePoints> {
    let data = font.glyph(id)?.layers.get(&layer)?;
    let indices: Vec<u32> = indices.iter().copied().collect();
    let coords = map::positions(&data.contours, &indices)?
        .into_iter()
        .flat_map(|(c, i)| {
            let point = &data.contours[c].points[i];
            [point.x, point.y]
        })
        .collect();
    Some(GlyphMovePoints {
        id: WireGlyphId(id.0),
        layer: WireLayerId(layer.0),
        indices,
        coords,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tf_commands::Command;
    use tf_commands::command::{DocUndo, GlyphDelete, GlyphSetWidth};
    use tf_geometry::flags;
    use tf_model::{Contour, Point, PointKind};

    use super::*;
    use crate::reduce::fixture;
    use crate::{Document, ExecCtx, Origin, Revision};

    /// The fixture with a 5-point closed contour on `A`, layer 0.
    fn document() -> Document {
        let mut font = fixture::font();
        let mut glyph = (**font.glyph(GlyphId(0)).unwrap()).clone();
        let mut layer = (*glyph.layers[&LayerId(0)]).clone();
        layer.contours = vec![Contour::new(
            (0..5)
                .map(|i| Point::new(f64::from(i), 0.0, PointKind::Line))
                .collect(),
        )];
        glyph.layers.insert(LayerId(0), Arc::new(layer));
        font.replace_glyph(GlyphId(0), Arc::new(glyph)).unwrap();
        Document::new(font)
    }

    fn run(doc: &mut Document, command: Command) -> Patch {
        let outcome = doc
            .execute(&ExecCtx::new(Origin::Cli, 0), &command)
            .unwrap();
        patch(doc.state(), &outcome.touched)
    }

    fn move_points(indices: Vec<u32>, coords: Vec<f64>) -> Command {
        Command::GlyphMovePoints(GlyphMovePoints {
            id: WireGlyphId(0),
            layer: WireLayerId(0),
            indices,
            coords,
        })
    }

    #[test]
    fn a_moved_points_patch_carries_exactly_the_moved_points() {
        let mut doc = document();

        let patch = run(
            &mut doc,
            move_points(vec![1, 2, 4], vec![1.0, 0.0, 20.0, 5.0, 40.0, 6.0]),
        );

        assert_eq!(patch.revision, 1);
        assert_eq!(patch.points.len(), 1);
        assert_eq!(patch.points[0].indices, [2, 4]);
        assert_eq!(patch.points[0].coords, [20.0, 5.0, 40.0, 6.0]);
        assert!(patch.outlines.is_empty() && patch.ops.is_empty());
        assert_eq!(Patch::decode(&patch.encode().unwrap()).unwrap(), patch);
    }

    #[test]
    fn undo_sends_the_old_positions_of_the_same_points() {
        let mut doc = document();
        run(&mut doc, move_points(vec![3], vec![9.0, 9.0]));

        let patch = run(&mut doc, Command::DocUndo(DocUndo {}));

        assert_eq!(patch.points[0].indices, [3]);
        assert_eq!(patch.points[0].coords, [3.0, 0.0]);
    }

    #[test]
    fn a_whole_layer_covers_its_points_and_carries_its_outline() {
        let doc = document();
        let touched = BTreeSet::from([
            Touched::Points(GlyphId(0), LayerId(0), vec![1]),
            Touched::GlyphLayer(GlyphId(0), LayerId(0)),
            Touched::GlyphLayer(GlyphId(0), LayerId(9)),
        ]);

        let patch = patch(doc.state(), &touched);

        assert!(patch.points.is_empty());
        assert_eq!(patch.outlines.len(), 1);
        assert_eq!(patch.outlines[0].outline.flags, [flags::LINE; 5]);
        let PatchOp::Layer {
            data: Some(data), ..
        } = &patch.ops[0]
        else {
            panic!("{:?}", patch.ops)
        };
        assert_eq!((data.width, data.outline.is_none()), (600.0, true));
        assert_eq!(data.components.as_deref(), Some(&[][..]));
        // Layer 9 does not exist: it is reported gone.
        assert!(matches!(
            &patch.ops[1],
            PatchOp::Layer {
                layer: WireLayerId(9),
                data: None,
                ..
            }
        ));
    }

    #[test]
    fn a_glyph_entry_sends_the_glyph_and_every_layer() {
        let mut doc = document();
        let touched = BTreeSet::from([
            Touched::Glyph(GlyphId(0)),
            Touched::GlyphLayer(GlyphId(0), LayerId(2)),
            Touched::Points(GlyphId(0), LayerId(0), vec![0]),
        ]);

        let patch = super::patch(doc.state(), &touched);

        let PatchOp::Glyph {
            summary: Some(summary),
            ..
        } = &patch.ops[0]
        else {
            panic!("{:?}", patch.ops)
        };
        assert_eq!(
            (summary.name.as_str(), summary.codepoints.as_slice()),
            ("A", &[0x41][..])
        );
        assert_eq!(patch.outlines.len(), 2, "layers 0 and 2, once each");
        assert!(patch.points.is_empty());

        let delete = GlyphDelete {
            ids: vec![WireGlyphId(3)],
        };
        let deleted = run(&mut doc, Command::GlyphDelete(delete));
        assert_eq!(
            deleted.ops,
            [PatchOp::Glyph {
                glyph: WireGlyphId(3),
                summary: None
            }]
        );
    }

    #[test]
    fn missing_points_fall_back_to_the_whole_layer() {
        let doc = document();
        let touched = BTreeSet::from([Touched::Points(GlyphId(0), LayerId(0), vec![2, 7])]);

        let patch = patch(doc.state(), &touched);

        assert!(patch.points.is_empty());
        assert_eq!(patch.outlines.len(), 1);
    }

    #[test]
    fn font_data_becomes_ops_to_read_again() {
        let state = DocState::new(fixture::font(), Revision(4));
        let (s, n) = (tf_model::SourceId(1), fixture::name);
        let touched = BTreeSet::from([
            Touched::FontInfo(s, "ascender".into()),
            Touched::KerningPair(s, n("A"), n("V")),
            Touched::Group(s, n("public.kern1.A")),
            Touched::Features(s),
            Touched::SourceLib(s, "public.glyphOrder".into()),
            Touched::Layers(s),
        ]);

        let patch = patch(&state, &touched);

        let entities: Vec<FontEntity> = patch
            .ops
            .into_iter()
            .map(|op| match op {
                PatchOp::FontData {
                    source: SourceId(1),
                    entity,
                } => entity,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            entities,
            [
                FontEntity::Info {
                    key: "ascender".into()
                },
                FontEntity::KerningPair {
                    left: "A".into(),
                    right: "V".into()
                },
                FontEntity::Group {
                    name: "public.kern1.A".into()
                },
                FontEntity::Features,
                FontEntity::Lib {
                    key: "public.glyphOrder".into()
                },
                FontEntity::Layers,
            ]
        );
        assert_eq!(patch.revision, 4);

        let designspace = super::patch(&state, &BTreeSet::from([Touched::Designspace]));
        assert_eq!(designspace.ops, [PatchOp::Designspace]);
    }

    #[test]
    fn a_width_change_sends_the_layer() {
        let mut doc = document();
        let width = Command::GlyphSetWidth(GlyphSetWidth {
            id: WireGlyphId(0),
            layer: WireLayerId(0),
            width: 610.0,
        });

        let patch = run(&mut doc, width);

        assert!(matches!(&patch.ops[0], PatchOp::Layer { data: Some(d), .. } if d.width == 610.0));
    }
}
