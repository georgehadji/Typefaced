//! The reads of the catalog (gate G4: 6 queries; M2 adds `qa.run`, M3
//! `shape.test`), their payloads and their
//! responses.
//! A [`Query`] serializes as `{"id": "query.getGlyph", "args": {…}}`. The response of
//! `query.diff` is the sandbox [`ChangeSet`](crate::sandbox::ChangeSet).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::command::{
    Command, GlyphId, KerningPair, KerningPairKey, KerningSide, LayerId, SourceId, Transform,
};
use crate::packed::PackedOutline;
use crate::sandbox::ChangeSet;

id_type!(
    /// An AI or MCP sandbox (ADR-0010).
    SandboxId
);

/// The optional parts of a glyph layer that `query.getGlyph` returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum GlyphField {
    /// Bounds, side bearings and counts.
    Metrics,
    /// The contours, as a packed outline. Every point, so only when asked for by name.
    Outline,
    /// The components.
    Components,
    /// The anchors.
    Anchors,
}

/// `query.fontSummary`: names, sources, axes and glyph count.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QueryFontSummary {}

/// `query.listGlyphs`: one page of glyphs in glyph order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QueryListGlyphs {
    /// Only glyphs whose name contains this text; `null` lists every glyph.
    #[serde(deserialize_with = "Option::deserialize")]
    #[specta(type = Option<String>)]
    pub filter: Option<String>,
    /// Number of matching glyphs to skip.
    pub offset: u32,
    /// Largest number of glyphs to return.
    pub limit: u32,
}

/// `query.getGlyph`: one glyph with its layers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QueryGetGlyph {
    /// The glyph.
    pub id: GlyphId,
    /// The parts to include; `null` includes all but the outline.
    #[serde(deserialize_with = "Option::deserialize")]
    #[specta(type = Option<Vec<GlyphField>>)]
    pub fields: Option<Vec<GlyphField>>,
}

/// `query.kerning`: kerning pairs and kerning groups of one source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QueryKerning {
    /// The source; `null` means the default source.
    #[serde(deserialize_with = "Option::deserialize")]
    #[specta(type = Option<SourceId>)]
    pub source: Option<SourceId>,
    /// Only these pairs; `null` returns every pair.
    #[serde(deserialize_with = "Option::deserialize")]
    #[specta(type = Option<Vec<KerningPairKey>>)]
    pub pairs: Option<Vec<KerningPairKey>>,
    /// Number of pairs, and of groups, to skip.
    pub offset: u32,
    /// Largest number of pairs, and of groups, to return.
    pub limit: u32,
}

/// `query.features`: the `features.fea` text of one source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QueryFeatures {
    /// The source; `null` means the default source.
    #[serde(deserialize_with = "Option::deserialize")]
    #[specta(type = Option<SourceId>)]
    pub source: Option<SourceId>,
    /// The first line to return, counted from 1; `null` starts at the first.
    #[serde(deserialize_with = "Option::deserialize")]
    #[specta(type = Option<u32>)]
    pub first_line: Option<u32>,
    /// The last line to return; `null` goes on to the end.
    #[serde(deserialize_with = "Option::deserialize")]
    #[specta(type = Option<u32>)]
    pub last_line: Option<u32>,
}

/// `shape.test`: what a text becomes when it is set with one source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ShapeTest {
    /// The text, one line of at most 1000 characters. Its direction and script are found from
    /// its characters.
    pub text: String,
    /// OpenType features to turn on (`liga`, `ss01`), off (`-kern`) or to a value (`aalt=2`).
    /// Empty: only those that are on by default.
    pub features: Vec<String>,
    /// The source; `null` means the default source. It is compiled alone, as a static font.
    #[serde(deserialize_with = "Option::deserialize")]
    #[specta(type = Option<SourceId>)]
    pub source: Option<SourceId>,
}

/// `query.diff`: the changes of a sandbox since it was forked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QueryDiff {
    /// The sandbox.
    pub sandbox: SandboxId,
}

/// What a font is exported as (M2 gate G4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum ExportProfile {
    /// A static TTF and a static OTF per style.
    Desktop,
    /// A static WOFF2 per style.
    Web,
    /// One variable font, as TTF and WOFF2.
    Variable,
}

/// `qa.run`: check the font before an export.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QaRun {
    /// The export to check for.
    pub profile: ExportProfile,
    /// Number of findings to skip.
    pub offset: u32,
    /// Largest number of findings to return.
    pub limit: u32,
}

catalog! {
    /// A read-only query (kind Q).
    Query, QueryId {
        /// `query.fontSummary`.
        FontSummary(QueryFontSummary) = "query.fontSummary",
        /// `query.listGlyphs`.
        ListGlyphs(QueryListGlyphs) = "query.listGlyphs",
        /// `query.getGlyph`.
        GetGlyph(QueryGetGlyph) = "query.getGlyph",
        /// `query.kerning`.
        Kerning(QueryKerning) = "query.kerning",
        /// `query.features`.
        Features(QueryFeatures) = "query.features",
        /// `shape.test`.
        ShapeTest(ShapeTest) = "shape.test",
        /// `query.diff`.
        Diff(QueryDiff) = "query.diff",
        /// `qa.run`.
        QaRun(QaRun) = "qa.run",
    }
}

/// A layer of a source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct LayerSummary {
    /// The layer.
    pub id: LayerId,
    /// UFO layer name, e.g. `public.default`.
    pub name: String,
}

/// A source of the document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SourceSummary {
    /// The source.
    pub id: SourceId,
    /// Source name (the designspace source name, or the UFO's style name).
    pub name: String,
    /// Whether this is the default source.
    pub is_default: bool,
    /// The layers of the source's UFO.
    pub layers: Vec<LayerSummary>,
}

/// A designspace axis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct AxisSummary {
    /// Axis name.
    pub name: String,
    /// Four-letter OpenType tag.
    pub tag: String,
    /// Smallest user value.
    pub minimum: f64,
    /// Default user value.
    pub default: f64,
    /// Largest user value.
    pub maximum: f64,
}

/// Response of `query.fontSummary`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FontSummary {
    /// `familyName` of the default source.
    pub family_name: Option<String>,
    /// `unitsPerEm` of the default source.
    pub units_per_em: Option<f64>,
    /// Number of glyphs.
    pub glyph_count: u32,
    /// The sources.
    pub sources: Vec<SourceSummary>,
    /// The axes; empty for a single UFO.
    pub axes: Vec<AxisSummary>,
}

/// A glyph in a list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GlyphSummary {
    /// The glyph.
    pub id: GlyphId,
    /// Glyph name.
    pub name: String,
    /// Unicode code points.
    pub codepoints: Vec<u32>,
}

/// Response of `query.listGlyphs`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GlyphPage {
    /// Number of glyphs that match the filter.
    pub total: u32,
    /// The glyphs of the page.
    pub glyphs: Vec<GlyphSummary>,
}

/// A component in a glyph layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Component {
    /// Name of the base glyph.
    pub base: String,
    /// Placement of the base glyph.
    pub transform: Transform,
}

/// An anchor in a glyph layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Anchor {
    /// Anchor name (UFO allows anchors without one).
    pub name: Option<String>,
    /// X in font units.
    pub x: f64,
    /// Y in font units.
    pub y: f64,
}

/// The box around what a glyph layer draws, in font units.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Bounds {
    /// Left edge.
    pub x_min: f64,
    /// Lower edge.
    pub y_min: f64,
    /// Right edge.
    pub x_max: f64,
    /// Upper edge.
    pub y_max: f64,
}

/// A glyph layer in numbers.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GlyphMetrics {
    /// The box around the curves, components included; `null` if the layer draws nothing or a
    /// component cannot be drawn (`qa.run` says why).
    pub bounds: Option<Bounds>,
    /// From the origin to the left edge of the bounds.
    pub left_side_bearing: Option<f64>,
    /// From the right edge of the bounds to the advance width.
    pub right_side_bearing: Option<f64>,
    /// Number of contours of its own.
    pub contours: u32,
    /// Number of points of its own, off-curve points included.
    pub points: u32,
    /// Number of components.
    pub components: u32,
}

/// One layer of a glyph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GlyphLayer {
    /// The layer.
    pub layer: LayerId,
    /// Advance width.
    pub width: f64,
    /// Advance height.
    pub height: f64,
    /// Bounds, side bearings and counts, when requested.
    pub metrics: Option<GlyphMetrics>,
    /// The contours, when requested.
    pub outline: Option<PackedOutline>,
    /// The components, when requested.
    pub components: Option<Vec<Component>>,
    /// The anchors, when requested.
    pub anchors: Option<Vec<Anchor>>,
}

/// Response of `query.getGlyph`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct GlyphDetail {
    /// The glyph.
    pub id: GlyphId,
    /// Glyph name.
    pub name: String,
    /// Unicode code points.
    pub codepoints: Vec<u32>,
    /// Every layer of the glyph.
    pub layers: Vec<GlyphLayer>,
}

/// A kerning group.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct KerningGroup {
    /// The kerning side.
    pub side: KerningSide,
    /// Group name without the `public.kern1.`/`public.kern2.` prefix.
    pub name: String,
    /// Glyph names.
    pub members: Vec<String>,
}

/// Response of `query.kerning`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Kerning {
    /// Number of pairs that match.
    pub total_pairs: u32,
    /// The pairs of the page.
    pub pairs: Vec<KerningPair>,
    /// Number of kerning groups of the source.
    pub total_groups: u32,
    /// The kerning groups of the page.
    pub groups: Vec<KerningGroup>,
}

/// Response of `query.features`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Features {
    /// The `features.fea` text, or the lines asked for; empty when the source has none.
    pub text: String,
    /// Number of lines of the whole text.
    pub total_lines: u32,
}

/// A glyph of a shaped text. Lengths are in font units.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ShapedGlyph {
    /// Glyph name; `.notdef` when the font has no glyph for a character.
    pub name: String,
    /// The first character it stands for, counted from 0.
    pub cluster: u32,
    /// How far it moves the pen to the right; kerning is in it.
    pub x_advance: i32,
    /// How far it moves the pen up.
    pub y_advance: i32,
    /// How far to the right of the pen it is drawn.
    pub x_offset: i32,
    /// How far above the pen it is drawn.
    pub y_offset: i32,
}

/// Response of `shape.test`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ShapedText {
    /// The glyphs from left to right; empty when there is an error.
    pub glyphs: Vec<ShapedGlyph>,
    /// Why the source does not compile; `null` when it does.
    pub error: Option<String>,
}

/// How much a finding matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    /// The font cannot be exported.
    Blocking,
    /// The exported font has a flaw, or differs from what the user drew.
    Warning,
    /// Good to know.
    Info,
}

/// One thing a check found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    /// Id of the check, e.g. `contours`.
    pub check: String,
    /// How much it matters.
    pub severity: Severity,
    /// The glyph it is about, if it is about one.
    pub glyph: Option<GlyphId>,
    /// What is wrong and how to fix it.
    pub message: String,
    /// A command that fixes it, when one can.
    pub fix: Option<Command>,
}

/// Response of `qa.run`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Findings {
    /// Number of findings.
    pub total: u32,
    /// The findings of the page, the ones that stop an export first.
    pub findings: Vec<Finding>,
}

/// The response of any query, on the wire as the bare response.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum QueryResponse {
    /// Of `query.fontSummary`.
    FontSummary(FontSummary),
    /// Of `query.listGlyphs`.
    Glyphs(GlyphPage),
    /// Of `query.getGlyph`.
    Glyph(GlyphDetail),
    /// Of `query.kerning`.
    Kerning(Kerning),
    /// Of `query.features`.
    Features(Features),
    /// Of `shape.test`.
    Shaped(ShapedText),
    /// Of `query.diff`.
    Diff(ChangeSet),
    /// Of `qa.run`.
    Findings(Findings),
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_query_serializes_with_its_id_and_args() {
        let query = Query::GetGlyph(QueryGetGlyph {
            id: GlyphId(1),
            fields: Some(vec![GlyphField::Outline]),
        });

        assert_eq!(
            serde_json::to_value(&query).unwrap(),
            json!({ "id": "query.getGlyph", "args": { "id": 1, "fields": ["outline"] } })
        );
    }

    #[test]
    fn a_glyph_detail_carries_its_packed_outline_as_json() {
        let detail = GlyphDetail {
            id: GlyphId(2),
            name: "I".to_owned(),
            codepoints: vec![0x49],
            layers: vec![GlyphLayer {
                layer: LayerId(0),
                width: 200.0,
                height: 0.0,
                metrics: None,
                outline: Some(PackedOutline {
                    coords: vec![0.0, 0.0, 10.0, 0.0, 10.0, 10.0],
                    flags: vec![1, 1, 1],
                    contour_ends: vec![2],
                }),
                components: None,
                anchors: Some(vec![Anchor {
                    name: Some("top".to_owned()),
                    x: 5.0,
                    y: 10.0,
                }]),
            }],
        };

        let value = serde_json::to_value(&detail).unwrap();

        assert_eq!(value["layers"][0]["outline"]["contourEnds"], json!([2]));
        assert_eq!(
            serde_json::from_value::<GlyphDetail>(value).unwrap(),
            detail
        );
    }
}
