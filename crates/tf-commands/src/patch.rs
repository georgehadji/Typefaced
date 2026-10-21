//! Patches: what the engine sends the UI replica after a change (ADR-0002, implementation
//! plan §7.2). A patch carries only what changed: the moved points of a layer, the whole
//! packed outline of a layer whose structure changed, and small JSON ops for the rest.
//!
//! Patch bytes (little-endian, the packed layouts of [`packed`](crate::packed)): `u32`
//! revision, `u32` count `p` of point sections, `u32` count `o` of outline sections, `u32`
//! byte length `j` of the JSON ops; then `p` sections in the `glyph.movePoints` layout;
//! then `o` sections of `u32` glyph, `u32` layer and a packed outline; then `j` bytes of
//! UTF-8 JSON (an array of [`PatchOp`]) and zero padding to a multiple of 4.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::command::{GlyphId, GlyphMovePoints, LayerId, SourceId};
use crate::packed::{self, PackedError, PackedOutline, Reader};
use crate::query::{GlyphLayer, GlyphSummary};

/// The changes of one document revision.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Patch {
    /// The revision the patch brings the replica to.
    pub revision: u32,
    /// Moved points: only the points that moved, in the `glyph.movePoints` form.
    pub points: Vec<GlyphMovePoints>,
    /// Layers whose outline changed structure: the whole outline.
    pub outlines: Vec<OutlinePatch>,
    /// Everything else.
    pub ops: Vec<PatchOp>,
}

/// The whole outline of one glyph layer.
#[derive(Debug, Clone, PartialEq)]
pub struct OutlinePatch {
    /// The glyph.
    pub glyph: GlyphId,
    /// The layer.
    pub layer: LayerId,
    /// The outline.
    pub outline: PackedOutline,
}

/// A change that is not an outline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub enum PatchOp {
    /// A glyph's name or code points changed, or the glyph was created; `summary` is
    /// `null` when it was deleted.
    Glyph {
        /// The glyph.
        glyph: GlyphId,
        /// The glyph now.
        summary: Option<GlyphSummary>,
    },
    /// A glyph layer's metrics, components or anchors changed; its `outline` is `null`
    /// (outlines travel in the binary sections). `data` is `null` when the layer is gone.
    Layer {
        /// The glyph.
        glyph: GlyphId,
        /// The layer.
        layer: LayerId,
        /// The layer now.
        data: Option<GlyphLayer>,
    },
    /// Font data of a source changed; the replica reads it again with a query.
    FontData {
        /// The source.
        source: SourceId,
        /// What changed.
        entity: FontEntity,
    },
    /// The designspace changed; the replica reads it again with a query.
    Designspace,
}

/// Font data of one source, as a [`PatchOp::FontData`] or a sandbox
/// [`Entity`](crate::sandbox::Entity) names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum FontEntity {
    /// One `fontinfo.plist` key.
    Info {
        /// The key.
        key: String,
    },
    /// One kerning pair.
    KerningPair {
        /// First (left) side.
        left: String,
        /// Second (right) side.
        right: String,
    },
    /// One group.
    Group {
        /// The group name.
        name: String,
    },
    /// The `features.fea` text.
    Features,
    /// One `lib.plist` key.
    Lib {
        /// The key.
        key: String,
    },
    /// The layer list.
    Layers,
}

impl Patch {
    /// The binary form, after validating every section.
    pub fn encode(&self) -> Result<Vec<u8>, PackedError> {
        let json = serde_json::to_vec(&self.ops).map_err(|e| PackedError::Json(e.to_string()))?;
        let json_len = u32::try_from(json.len())
            .map_err(|_| PackedError::Json(format!("{} bytes of JSON ops", json.len())))?;
        let sections = self
            .points
            .iter()
            .map(|p| packed::move_points_size(p.indices.len()))
            .chain(self.outlines.iter().map(|o| {
                let n = o.outline.point_count();
                packed::outline_size(n, o.outline.contour_ends.len()).map(|s| s + 8)
            }))
            .try_fold(0usize, |sum, size| sum.checked_add(size?));
        let mut out = Vec::with_capacity(16 + sections.unwrap_or(0) + json.len() + 3);
        out.extend_from_slice(&self.revision.to_le_bytes());
        for count in [self.points.len(), self.outlines.len()] {
            let count = u32::try_from(count).map_err(|_| PackedError::TooManyPoints(count))?;
            out.extend_from_slice(&count.to_le_bytes());
        }
        out.extend_from_slice(&json_len.to_le_bytes());
        for points in &self.points {
            out.extend(points.encode()?);
        }
        for outline in &self.outlines {
            out.extend_from_slice(&outline.glyph.0.to_le_bytes());
            out.extend_from_slice(&outline.layer.0.to_le_bytes());
            out.extend(outline.outline.encode()?);
        }
        out.extend_from_slice(&json);
        out.resize(out.len() + packed::padding(json.len()), 0);
        Ok(out)
    }

    /// Parses and validates the binary form.
    pub fn decode(bytes: &[u8]) -> Result<Self, PackedError> {
        let mut r = Reader::new(bytes);
        let revision = r.u32()?;
        let (p, o, j) = (r.u32()? as usize, r.u32()? as usize, r.u32()? as usize);
        // Each section is at least 12 bytes: check the counts before allocating for them.
        if p.saturating_add(o).saturating_mul(12) > bytes.len() {
            return Err(PackedError::Truncated(bytes.len()));
        }
        let mut points = Vec::with_capacity(p);
        for _ in 0..p {
            let k = r.peek_u32(8)? as usize;
            let size = packed::move_points_size(k).ok_or(PackedError::Truncated(bytes.len()))?;
            points.push(GlyphMovePoints::decode(r.take(size)?)?);
        }
        let mut outlines = Vec::with_capacity(o);
        for _ in 0..o {
            let (glyph, layer) = (GlyphId(r.u32()?), LayerId(r.u32()?));
            let (n, c) = (r.peek_u32(0)? as usize, r.peek_u32(4)? as usize);
            let size = packed::outline_size(n, c).ok_or(PackedError::Truncated(bytes.len()))?;
            let outline = PackedOutline::decode(r.take(size)?)?;
            outlines.push(OutlinePatch {
                glyph,
                layer,
                outline,
            });
        }
        let json = r.take(j)?;
        if r.take(packed::padding(j))?.iter().any(|&b| b != 0) {
            return Err(PackedError::Padding);
        }
        r.expect_end()?;
        let ops = serde_json::from_slice(json).map_err(|e| PackedError::Json(e.to_string()))?;
        Ok(Self {
            revision,
            points,
            outlines,
            ops,
        })
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use tf_geometry::flags;

    use super::*;

    fn patch() -> Patch {
        Patch {
            revision: 9,
            points: vec![GlyphMovePoints {
                id: GlyphId(3),
                layer: LayerId(1),
                indices: vec![0, 4],
                coords: vec![1.0, 2.0, 3.0, 4.5],
            }],
            outlines: vec![OutlinePatch {
                glyph: GlyphId(5),
                layer: LayerId(0),
                outline: PackedOutline {
                    coords: vec![0.0, 0.0, 10.0, 0.0, 5.0, 8.0],
                    flags: vec![flags::LINE | flags::OPEN, flags::LINE, flags::LINE],
                    contour_ends: vec![2],
                },
            }],
            ops: vec![
                PatchOp::Glyph {
                    glyph: GlyphId(5),
                    summary: None,
                },
                PatchOp::FontData {
                    source: SourceId(0),
                    entity: FontEntity::KerningPair {
                        left: "A".into(),
                        right: "V".into(),
                    },
                },
                PatchOp::FontData {
                    source: SourceId(1),
                    entity: FontEntity::Features,
                },
            ],
        }
    }

    #[test]
    fn a_patch_has_the_documented_byte_layout() {
        let patch = patch();
        let bytes = patch.encode().unwrap();
        let json = serde_json::to_vec(&patch.ops).unwrap();

        assert_eq!(&bytes[..12], &[9, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0]);
        assert_eq!(&bytes[12..16], &(json.len() as u32).to_le_bytes());
        let points = patch.points[0].encode().unwrap();
        assert_eq!(&bytes[16..16 + points.len()], &points[..]);
        let at = 16 + points.len();
        assert_eq!(&bytes[at..at + 8], &[5, 0, 0, 0, 0, 0, 0, 0]);
        let outline = patch.outlines[0].outline.encode().unwrap();
        assert_eq!(&bytes[at + 8..at + 8 + outline.len()], &outline[..]);
        let at = at + 8 + outline.len();
        assert_eq!(&bytes[at..at + json.len()], &json[..]);
        assert_eq!(bytes.len() % 4, 0);
        assert_eq!(Patch::decode(&bytes), Ok(patch));
    }

    #[test]
    fn ops_have_a_tagged_json_form() {
        let value = serde_json::to_value(&patch().ops).unwrap();

        assert_eq!(
            value[1],
            serde_json::json!({
                "op": "fontData",
                "source": 0,
                "entity": { "kind": "kerningPair", "left": "A", "right": "V" }
            })
        );
        assert_eq!(
            value[2]["entity"],
            serde_json::json!({ "kind": "features" })
        );
    }

    #[test]
    fn an_empty_patch_is_its_header_and_an_empty_array() {
        let bytes = Patch::default().encode().unwrap();

        assert_eq!(&bytes[12..16], &[2, 0, 0, 0]);
        assert_eq!(&bytes[16..], b"[]\0\0");
        assert_eq!(Patch::decode(&bytes), Ok(Patch::default()));
    }

    #[test]
    fn bad_sections_are_rejected() {
        let bytes = patch().encode().unwrap();
        for len in 0..bytes.len() {
            assert!(Patch::decode(&bytes[..len]).is_err(), "{len} bytes");
        }
        let mut long = bytes.clone();
        long.extend([0; 4]);
        assert!(matches!(
            Patch::decode(&long),
            Err(PackedError::Length { .. })
        ));
        let mut padding = Patch::default().encode().unwrap();
        padding[19] = 1;
        assert_eq!(Patch::decode(&padding), Err(PackedError::Padding));
        let mut json = Patch::default().encode().unwrap();
        json[16] = b'{';
        assert!(matches!(Patch::decode(&json), Err(PackedError::Json(_))));
        let mut counts = Patch::default().encode().unwrap();
        counts[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(Patch::decode(&counts), Err(PackedError::Truncated(20)));
        let invalid = Patch {
            points: vec![GlyphMovePoints {
                indices: vec![1, 0],
                ..patch().points[0].clone()
            }],
            ..patch()
        };
        assert_eq!(invalid.encode(), Err(PackedError::IndexOrder { index: 1 }));
    }

    #[test]
    fn huge_counts_inside_a_section_fail_without_allocating() {
        // One point section whose `k` is `u32::MAX`.
        let mut points = vec![0; 16];
        points[4] = 1;
        points.extend([0; 8]);
        points.extend(u32::MAX.to_le_bytes());
        assert!(matches!(
            Patch::decode(&points),
            Err(PackedError::Truncated(_) | PackedError::Length { .. })
        ));
        // One outline section whose point and contour counts are `u32::MAX`.
        let mut outline = vec![0; 16];
        outline[8] = 1;
        outline.extend([0; 8]);
        outline.extend(u32::MAX.to_le_bytes());
        outline.extend(u32::MAX.to_le_bytes());
        assert!(matches!(
            Patch::decode(&outline),
            Err(PackedError::Truncated(_) | PackedError::Length { .. })
        ));
        // A JSON length past the end.
        let mut json = Patch::default().encode().unwrap();
        json[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(
            Patch::decode(&json),
            Err(PackedError::Truncated(_))
        ));
    }

    proptest! {
        #[test]
        fn patches_round_trip(
            revision in any::<u32>(),
            moved in prop::collection::btree_map(any::<u32>(), (-1e6..1e6f64, -1e6..1e6f64), 0..16),
            sections in 0usize..3,
        ) {
            let points = GlyphMovePoints {
                id: GlyphId(1),
                layer: LayerId(2),
                indices: moved.keys().copied().collect(),
                coords: moved.values().flat_map(|&(x, y)| [x, y]).collect(),
            };
            let patch = Patch {
                revision,
                points: vec![points; sections],
                ..patch()
            };

            let bytes = patch.encode().unwrap();

            prop_assert_eq!(Patch::decode(&bytes).unwrap(), patch);
        }

        #[test]
        fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..256)) {
            let _ = Patch::decode(&bytes);
        }

        #[test]
        fn a_flipped_byte_never_panics(at in any::<prop::sample::Index>(), value in any::<u8>()) {
            let mut bytes = patch().encode().unwrap();
            let i = at.index(bytes.len());
            bytes[i] = value;

            let _ = Patch::decode(&bytes);
        }
    }
}
