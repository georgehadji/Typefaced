//! The catalog's queries, read from a [`DocState`] snapshot; they never change it. [`run`]
//! dispatches them.
//! `query.fontSummary`, `query.listGlyphs`, `query.getGlyph`, `query.kerning` and
//! `query.features` and `qa.run` read a [`DocState`]; `query.diff` reads a sandbox of a [`Document`].

use std::collections::BTreeSet;

use tf_commands::command::{GlyphId, KerningPair, KerningSide, LayerId, SourceId};
use tf_commands::query::{
    self as dto, AxisSummary, Bounds, Features, Findings, FontSummary, GlyphDetail, GlyphField,
    GlyphMetrics, GlyphPage, GlyphSummary, Kerning, KerningGroup, LayerSummary, QaRun, QueryDiff,
    QueryFeatures, QueryGetGlyph, QueryKerning, QueryListGlyphs, QueryResponse, SourceSummary,
};
use tf_commands::sandbox::ChangeSet;
use tf_commands::{CommandError, ErrorCode, Query};
use tf_model::{
    Font, Glyph, GlyphId as ModelGlyphId, GlyphLayer as ModelGlyphLayer, LayerId as ModelLayerId,
    LibValue, Name,
};

use crate::document::{DocState, Document};
use crate::map;

/// Source lib key whose list orders the glyphs (`query.listGlyphs`).
const GLYPH_ORDER_KEY: &str = "public.glyphOrder";

/// The answer to any query but `query.diff`, which needs the [`Document`], and `shape.test`,
/// which needs the compiler ([`crate::DocHandle::query`] answers both).
pub fn run(state: &DocState, query: &Query) -> Result<QueryResponse, CommandError> {
    Ok(match query {
        Query::FontSummary(_) => QueryResponse::FontSummary(font_summary(state)),
        Query::ListGlyphs(p) => QueryResponse::Glyphs(list_glyphs(state, p)),
        Query::GetGlyph(p) => QueryResponse::Glyph(get_glyph(state, p)?),
        Query::Kerning(p) => QueryResponse::Kerning(kerning(state, p)?),
        Query::Features(p) => QueryResponse::Features(features(state, p)?),
        Query::QaRun(p) => QueryResponse::Findings(qa_run(state, p)),
        Query::ShapeTest(_) => {
            return Err(CommandError::new(
                ErrorCode::NotImplemented,
                "shape.test needs a compiler; ask the document's handle",
            ));
        }
        Query::Diff(_) => {
            return Err(CommandError::new(
                ErrorCode::InvalidField,
                "query.diff compares a sandbox with its document; one state is not enough",
            ));
        }
    })
}

/// The items of a page.
fn page<T>(items: impl IntoIterator<Item = T>, offset: u32, limit: u32) -> Vec<T> {
    let items = items.into_iter().skip(offset as usize);
    items.take(limit as usize).collect()
}

/// `query.fontSummary`: family name and units per em of the default source, the glyph
/// count, the sources with their layers, and the designspace axes.
pub fn font_summary(state: &DocState) -> FontSummary {
    let font = &state.font;
    let default_info = font
        .source(font.default_source())
        .map(|source| &source.font_info);
    let masters = font
        .designspace()
        .map(|d| d.masters.as_slice())
        .unwrap_or_default();
    let sources = font
        .sources()
        .map(|(id, source)| SourceSummary {
            id: SourceId(id.0),
            // The designspace source name of the whole UFO, else the UFO's style name.
            name: masters
                .iter()
                .find(|m| m.source == id && m.layer.is_none())
                .and_then(|m| m.name.clone())
                .or_else(|| source.font_info.style_name().map(str::to_owned))
                .unwrap_or_default(),
            is_default: id == font.default_source(),
            layers: source
                .layers
                .iter()
                .map(|layer| LayerSummary {
                    id: LayerId(layer.id.0),
                    name: layer.name.to_string(),
                })
                .collect(),
        })
        .collect();
    let axes = font
        .designspace()
        .map(|d| d.axes.as_slice())
        .unwrap_or_default()
        .iter()
        .map(|axis| {
            // A discrete axis lists its values instead of a range.
            let values = axis.values.as_deref().unwrap_or_default();
            let low = values.iter().copied().reduce(f64::min);
            let high = values.iter().copied().reduce(f64::max);
            AxisSummary {
                name: axis.name.clone(),
                tag: axis.tag.clone(),
                minimum: axis.minimum.or(low).unwrap_or(axis.default),
                default: axis.default,
                maximum: axis.maximum.or(high).unwrap_or(axis.default),
            }
        })
        .collect();
    FontSummary {
        family_name: default_info
            .and_then(|i| i.family_name())
            .map(str::to_owned),
        units_per_em: default_info.and_then(|i| i.units_per_em()),
        glyph_count: map::count(font.glyphs().len()),
        sources,
        axes,
    }
}

/// The glyphs in glyph order: the default source's `public.glyphOrder` first, then every
/// glyph it does not list, by ID.
fn glyph_order(font: &Font) -> Vec<ModelGlyphId> {
    let mut seen = BTreeSet::new();
    let listed = font
        .source(font.default_source())
        .and_then(|source| match source.lib.get(GLYPH_ORDER_KEY) {
            Some(LibValue::Array(order)) => Some(order.as_slice()),
            _ => None,
        })
        .unwrap_or_default()
        .iter()
        .filter_map(|v| font.glyphs().id_of(v.as_str()?));
    let rest = font.glyphs().iter().map(|(id, _)| id);
    listed.chain(rest).filter(|id| seen.insert(*id)).collect()
}

/// `query.listGlyphs`: one page of glyphs in glyph order, optionally only those whose name
/// contains `filter`.
pub fn list_glyphs(state: &DocState, p: &QueryListGlyphs) -> GlyphPage {
    let font = &state.font;
    // Summaries are built for the page only; the rest is counted.
    let matching: Vec<_> = glyph_order(font)
        .into_iter()
        .filter_map(|id| Some((id, font.glyph(id)?)))
        .filter(|(_, glyph)| {
            p.filter
                .as_deref()
                .is_none_or(|f| glyph.name.as_str().contains(f))
        })
        .collect();
    GlyphPage {
        total: map::count(matching.len()),
        glyphs: page(matching, p.offset, p.limit)
            .into_iter()
            .map(|(id, glyph)| summary(font, id, glyph))
            .collect(),
    }
}

/// The summary of glyph `id`.
pub(crate) fn summary(font: &Font, id: ModelGlyphId, glyph: &Glyph) -> GlyphSummary {
    GlyphSummary {
        id: GlyphId(id.0),
        name: glyph.name.to_string(),
        codepoints: codepoints(font.codepoints(id)),
    }
}

fn codepoints(chars: &[char]) -> Vec<u32> {
    chars.iter().map(|&c| u32::from(c)).collect()
}

/// `query.getGlyph`: a glyph with every layer and the parts `fields` asks for; `null` asks for
/// all but the outline, which can be thousands of points.
pub fn get_glyph(state: &DocState, p: &QueryGetGlyph) -> Result<GlyphDetail, CommandError> {
    let font = &state.font;
    let id = map::glyph_id(p.id);
    let glyph = map::glyph(font, id)?;
    let wants = |field| match &p.fields {
        Some(fields) => fields.contains(&field),
        None => field != GlyphField::Outline,
    };
    let layers = glyph
        .layers
        .iter()
        .map(|(&layer, data)| dto::GlyphLayer {
            metrics: wants(GlyphField::Metrics).then(|| metrics(font, glyph, layer, data)),
            ..glyph_layer(layer, data, wants)
        })
        .collect();
    Ok(GlyphDetail {
        id: p.id,
        name: glyph.name.to_string(),
        codepoints: codepoints(font.codepoints(id)),
        layers,
    })
}

/// Bounds, side bearings and counts of one glyph layer.
fn metrics(
    font: &Font,
    glyph: &Glyph,
    layer: ModelLayerId,
    data: &ModelGlyphLayer,
) -> GlyphMetrics {
    let bounds = tf_ops::layer_bounds(font, glyph, layer).ok().flatten();
    GlyphMetrics {
        bounds: bounds.map(|b| Bounds {
            x_min: b.x0,
            y_min: b.y0,
            x_max: b.x1,
            y_max: b.y1,
        }),
        left_side_bearing: bounds.map(|b| b.x0),
        right_side_bearing: bounds.map(|b| data.width - b.x1),
        contours: map::count(data.contours.len()),
        points: map::count(data.contours.iter().map(|c| c.points.len()).sum()),
        components: map::count(data.components.len()),
    }
}

/// One glyph layer with the fields `wants` asks for, except its metrics: they need the font.
pub(crate) fn glyph_layer(
    layer: ModelLayerId,
    data: &ModelGlyphLayer,
    wants: impl Fn(GlyphField) -> bool,
) -> dto::GlyphLayer {
    dto::GlyphLayer {
        layer: LayerId(layer.0),
        width: data.width,
        height: data.height,
        metrics: None,
        outline: wants(GlyphField::Outline).then(|| map::packed_outline(&data.contours)),
        components: wants(GlyphField::Components).then(|| {
            data.components
                .iter()
                .map(|c| dto::Component {
                    base: c.base.to_string(),
                    transform: map::transform(&c.transform),
                })
                .collect()
        }),
        anchors: wants(GlyphField::Anchors).then(|| {
            data.anchors
                .iter()
                .map(|a| dto::Anchor {
                    name: a.name.as_ref().map(ToString::to_string),
                    x: a.x,
                    y: a.y,
                })
                .collect()
        }),
    }
}

/// Group name prefixes of the two kerning sides.
const SIDES: [(&str, KerningSide); 2] = [
    ("public.kern1.", KerningSide::First),
    ("public.kern2.", KerningSide::Second),
];

/// `query.kerning`: a page of the source's kerning pairs (only the asked pairs it has, when
/// `pairs` is given) and of its kerning groups. Groups that are not kerning groups are left out.
pub fn kerning(state: &DocState, p: &QueryKerning) -> Result<Kerning, CommandError> {
    let (_, source) = map::source(&state.font, p.source)?;
    // Strings are made for the page only: a font can have tens of thousands of pairs.
    let pairs: Vec<(&(Name, Name), &f64)> = match &p.pairs {
        None => source.kerning.iter().collect(),
        Some(keys) => keys
            .iter()
            .filter_map(|key| {
                // A side that is no valid name cannot be in the kerning.
                let k = (Name::new(&key.left).ok()?, Name::new(&key.right).ok()?);
                source.kerning.get_key_value(&k)
            })
            .collect(),
    };
    let groups: Vec<_> = source
        .groups
        .iter()
        .filter_map(|(name, members)| {
            let of_side = |&(prefix, side)| Some((side, name.as_str().strip_prefix(prefix)?));
            let (side, name) = SIDES.iter().find_map(of_side)?;
            Some((side, name, members))
        })
        .collect();
    Ok(Kerning {
        total_pairs: map::count(pairs.len()),
        pairs: page(pairs, p.offset, p.limit)
            .into_iter()
            .map(|((left, right), &value)| KerningPair {
                left: left.to_string(),
                right: right.to_string(),
                value,
            })
            .collect(),
        total_groups: map::count(groups.len()),
        groups: page(groups, p.offset, p.limit)
            .into_iter()
            .map(|(side, name, members)| KerningGroup {
                side,
                name: name.to_owned(),
                members: members.iter().map(ToString::to_string).collect(),
            })
            .collect(),
    })
}

/// `query.diff`: the changes of a sandbox since its fork ([`Document::diff`]).
pub fn diff(doc: &Document, p: &QueryDiff) -> Result<ChangeSet, CommandError> {
    doc.diff(p.sandbox)
}

/// `query.features`: the source's `features.fea` text, or the lines asked for.
pub fn features(state: &DocState, p: &QueryFeatures) -> Result<Features, CommandError> {
    let (_, source) = map::source(&state.font, p.source)?;
    let lines = source.features.split_inclusive('\n');
    let first = p.first_line.unwrap_or(1).max(1);
    let last = p.last_line.unwrap_or(u32::MAX);
    Ok(Features {
        total_lines: map::count(lines.clone().count()),
        text: lines
            .skip(first as usize - 1)
            .take((last as usize + 1).saturating_sub(first as usize))
            .collect(),
    })
}

/// `qa.run`: a page of what the checks of the export profile find.
pub fn qa_run(state: &DocState, p: &QaRun) -> Findings {
    let findings = tf_qa::run(&state.font, p.profile);
    Findings {
        total: map::count(findings.len()),
        findings: page(findings, p.offset, p.limit),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tf_commands::command::KerningPairKey;
    use tf_model::{
        Anchor, Axis, Contour, Designspace, LibDict, Master, Point, PointKind, SourceId as Sid,
    };

    use super::*;
    use crate::Revision;
    use crate::reduce::fixture::{self, name};

    /// The fixture with a family name, units per em, a glyph order, kerning, groups,
    /// features, a contour and an anchor in `A`, and a two-axis designspace.
    fn state() -> DocState {
        let mut font = fixture::font();
        fixture::edit_source(&mut font, 0, |s| {
            let info = Arc::make_mut(&mut s.font_info);
            info.fields
                .insert("familyName".into(), LibValue::String("Test".into()));
            info.fields
                .insert("unitsPerEm".into(), LibValue::Integer(1000));
            info.fields
                .insert("styleName".into(), LibValue::String("Regular".into()));
            let mut lib = LibDict::new();
            lib.insert(
                GLYPH_ORDER_KEY.into(),
                LibValue::Array(
                    ["space", "Aacute", "missing", "space"]
                        .map(|n| LibValue::String(n.into()))
                        .to_vec(),
                ),
            );
            s.lib = Arc::new(lib);
            s.kerning.insert((name("A"), name("acute")), -10.0);
            s.kerning.insert((name("public.kern1.A"), name("A")), -5.0);
            s.groups
                .insert(name("public.kern1.A"), vec![name("A"), name("Aacute")]);
            s.groups.insert(name("public.kern2.A"), vec![name("A")]);
            s.groups.insert(name("vowels"), vec![name("A")]);
            s.features = Arc::from("languagesystem DFLT dflt;");
        });
        let mut a = (**font.glyph(ModelGlyphId(0)).unwrap()).clone();
        let layer = Arc::make_mut(a.layers.get_mut(&tf_model::LayerId(0)).unwrap());
        layer.contours.push(Contour::new(vec![
            Point::new(0.0, 0.0, PointKind::Line),
            Point::new(10.0, 0.0, PointKind::Line),
            Point::new(10.0, 10.0, PointKind::Line),
        ]));
        layer.anchors.push(Anchor {
            x: 5.0,
            y: 700.0,
            name: Some(name("top")),
            color: None,
            identifier: None,
            lib: None,
        });
        font.replace_glyph(ModelGlyphId(0), Arc::new(a)).unwrap();
        let master = |source, layer: Option<u32>, master_name: &str| Master {
            name: Some(master_name.into()),
            familyname: None,
            stylename: None,
            filename: "a.ufo".into(),
            source: Sid(source),
            layer: layer.map(tf_model::LayerId),
            localised_family_names: Vec::new(),
            location: Vec::new(),
        };
        font.set_designspace(Some(Designspace {
            axes: vec![
                Axis {
                    name: "Weight".into(),
                    tag: "wght".into(),
                    default: 400.0,
                    minimum: Some(100.0),
                    maximum: Some(900.0),
                    ..Axis::default()
                },
                Axis {
                    name: "Italic".into(),
                    tag: "ital".into(),
                    default: 0.0,
                    values: Some(vec![0.0, 1.0]),
                    ..Axis::default()
                },
            ],
            masters: vec![
                master(0, Some(1), "Background"),
                master(1, None, "Bold Master"),
            ],
            ..Designspace::default()
        }))
        .unwrap();
        DocState::new(font, Revision(2))
    }

    #[test]
    fn qa_run_checks_the_snapshot_for_the_profile() {
        use tf_commands::query::{ExportProfile, Severity};
        let ask = |profile, offset, limit| {
            let p = QaRun {
                profile,
                offset,
                limit,
            };
            qa_run(&state(), &p)
        };
        let run = |profile| ask(profile, 0, u32::MAX).findings;
        let stops = |check: &str, profile| {
            let findings = run(profile);
            let mut of_check = findings.iter().filter(|f| f.check == check);
            of_check.any(|f| f.severity == Severity::Blocking)
        };
        assert!(stops("designspace", ExportProfile::Variable));
        assert!(!stops("designspace", ExportProfile::Desktop));

        let all = ask(ExportProfile::Variable, 0, u32::MAX);
        assert!(all.total >= 2);
        let second = ask(ExportProfile::Variable, 1, 1);
        assert_eq!(second.total, all.total);
        assert_eq!(second.findings, all.findings[1..2]);
    }

    #[test]
    fn font_summary_describes_sources_and_axes() {
        let summary = font_summary(&state());
        assert_eq!(summary.family_name.as_deref(), Some("Test"));
        assert_eq!(summary.units_per_em, Some(1000.0));
        assert_eq!(summary.glyph_count, 4);
        let names: Vec<(&str, bool, usize)> = summary
            .sources
            .iter()
            .map(|s| (s.name.as_str(), s.is_default, s.layers.len()))
            .collect();
        // Source 0 has only a layer master, so its style name is used.
        assert_eq!(names, [("Regular", true, 2), ("Bold Master", false, 1)]);
        assert_eq!(summary.sources[0].layers[1].name, "public.background");
        assert_eq!(
            summary.axes,
            [
                AxisSummary {
                    name: "Weight".into(),
                    tag: "wght".into(),
                    minimum: 100.0,
                    default: 400.0,
                    maximum: 900.0
                },
                AxisSummary {
                    name: "Italic".into(),
                    tag: "ital".into(),
                    minimum: 0.0,
                    default: 0.0,
                    maximum: 1.0
                }
            ]
        );

        // A bare font: no names, no axes.
        let bare = font_summary(&DocState::new(fixture::font(), Revision(0)));
        assert_eq!((bare.family_name, bare.units_per_em), (None, None));
        assert!(bare.axes.is_empty());
        assert_eq!(bare.sources[1].name, "");
    }

    fn list(filter: Option<&str>, offset: u32, limit: u32) -> QueryListGlyphs {
        QueryListGlyphs {
            filter: filter.map(str::to_owned),
            offset,
            limit,
        }
    }

    fn names(page: &GlyphPage) -> Vec<&str> {
        page.glyphs.iter().map(|g| g.name.as_str()).collect()
    }

    #[test]
    fn list_glyphs_follows_the_glyph_order_and_pages() {
        let state = state();
        let all = list_glyphs(&state, &list(None, 0, 100));
        assert_eq!(all.total, 4);
        // Listed glyphs first (unknown names and repeats skipped), then the rest by ID.
        assert_eq!(names(&all), ["space", "Aacute", "A", "acute"]);
        assert_eq!(all.glyphs[0].codepoints, [0x20]);
        assert_eq!(all.glyphs[0].id, GlyphId(3));

        let page = list_glyphs(&state, &list(None, 1, 2));
        assert_eq!((page.total, names(&page)), (4, vec!["Aacute", "A"]));
        let filtered = list_glyphs(&state, &list(Some("cute"), 1, 10));
        assert_eq!((filtered.total, names(&filtered)), (2, vec!["acute"]));
        // Without a glyph order: by ID.
        let plain = list_glyphs(
            &DocState::new(fixture::font(), Revision(0)),
            &list(None, 0, 9),
        );
        assert_eq!(names(&plain), ["A", "acute", "Aacute", "space"]);
    }

    #[test]
    fn get_glyph_returns_the_asked_parts_of_every_layer() {
        let state = state();
        let full = get_glyph(
            &state,
            &QueryGetGlyph {
                id: GlyphId(0),
                fields: Some(vec![
                    GlyphField::Outline,
                    GlyphField::Components,
                    GlyphField::Anchors,
                ]),
            },
        )
        .unwrap();
        assert_eq!(
            (full.name.as_str(), full.codepoints.as_slice()),
            ("A", &[0x41][..])
        );
        assert_eq!(full.layers.len(), 2);
        let layer = &full.layers[0];
        assert_eq!((layer.layer, layer.width), (LayerId(0), 600.0));
        assert_eq!(layer.outline.as_ref().unwrap().contour_ends, [2]);
        assert!(layer.metrics.is_none());
        assert_eq!(layer.components.as_deref(), Some(&[][..]));
        let anchors = layer.anchors.as_ref().unwrap();
        assert_eq!(
            (anchors[0].name.as_deref(), anchors[0].y),
            (Some("top"), 700.0)
        );

        let parts = get_glyph(
            &state,
            &QueryGetGlyph {
                id: GlyphId(2),
                fields: Some(vec![GlyphField::Components]),
            },
        )
        .unwrap();
        let layer = &parts.layers[0];
        assert!(layer.outline.is_none() && layer.anchors.is_none());
        let components = layer.components.as_ref().unwrap();
        let bases: Vec<&str> = components.iter().map(|c| c.base.as_str()).collect();
        assert_eq!(bases, ["A", "acute"]);
        assert_eq!(components[0].transform.xx, 1.0);

        let missing = get_glyph(
            &state,
            &QueryGetGlyph {
                id: GlyphId(9),
                fields: None,
            },
        );
        assert_eq!(missing.unwrap_err().code, ErrorCode::GlyphNotFound);
    }

    #[test]
    fn get_glyph_without_fields_gives_numbers_instead_of_points() {
        let state = state();
        let layer = |id| {
            let fields = None;
            let id = GlyphId(id);
            let mut glyph = get_glyph(&state, &QueryGetGlyph { id, fields }).unwrap();
            glyph.layers.remove(0)
        };
        let own = layer(0);
        assert!(own.outline.is_none());
        assert!(own.components.is_some() && own.anchors.is_some());
        let metrics = own.metrics.unwrap();
        let bounds = metrics.bounds.unwrap();
        assert_eq!(metrics.left_side_bearing, Some(bounds.x_min));
        assert_eq!(metrics.right_side_bearing, Some(own.width - bounds.x_max));
        assert_eq!(
            (metrics.contours, metrics.points, metrics.components),
            (1, 3, 0)
        );

        // A composite is measured with what its components draw.
        let composite = layer(2).metrics.unwrap();
        assert_eq!((composite.contours, composite.components), (0, 2));
        assert!(composite.bounds.is_some());
        let space = layer(3).metrics.unwrap();
        assert_eq!((space.bounds, space.left_side_bearing), (None, None));
    }

    #[test]
    fn run_answers_every_query_but_the_diff_and_the_shaping() {
        let state = state();
        for &id in tf_commands::QueryId::ALL {
            let example = tf_commands::registry::query(id).example;
            // The fixture has no glyph 12.
            let example = example.replace("\"id\":12", "\"id\":0");
            let query: Query = serde_json::from_str(&example).unwrap();
            let answer = run(&state, &query);
            if id == tf_commands::QueryId::Diff {
                assert_eq!(answer.unwrap_err().code, ErrorCode::InvalidField);
            } else if id == tf_commands::QueryId::ShapeTest {
                assert_eq!(answer.unwrap_err().code, ErrorCode::NotImplemented);
            } else {
                // On the wire it is the response itself.
                let json = serde_json::to_value(answer.unwrap()).unwrap();
                let key = match id {
                    tf_commands::QueryId::FontSummary => "glyphCount",
                    tf_commands::QueryId::ListGlyphs => "glyphs",
                    tf_commands::QueryId::GetGlyph => "layers",
                    tf_commands::QueryId::Kerning => "totalPairs",
                    tf_commands::QueryId::Features => "text",
                    _ => "findings",
                };
                assert!(json.get(key).is_some(), "{id:?}: {json}");
            }
        }
    }

    fn key(left: &str, right: &str) -> KerningPairKey {
        KerningPairKey {
            left: left.into(),
            right: right.into(),
        }
    }

    #[test]
    fn kerning_returns_pairs_and_kerning_groups() {
        let state = state();
        let query = |source: Option<u32>, pairs| {
            kerning(
                &state,
                &QueryKerning {
                    source: source.map(SourceId),
                    pairs,
                    offset: 0,
                    limit: u32::MAX,
                },
            )
        };
        let all = query(None, None).unwrap();
        assert_eq!(all.pairs.len(), 2);
        assert_eq!(
            all.groups,
            [
                KerningGroup {
                    side: KerningSide::First,
                    name: "A".into(),
                    members: vec!["A".into(), "Aacute".into()],
                },
                KerningGroup {
                    side: KerningSide::Second,
                    name: "A".into(),
                    members: vec!["A".into()],
                },
            ]
        );

        let some = query(
            Some(0),
            Some(vec![key("A", "acute"), key("acute", "A"), key("", "A")]),
        )
        .unwrap();
        assert_eq!(
            some.pairs,
            [KerningPair {
                left: "A".into(),
                right: "acute".into(),
                value: -10.0
            }]
        );

        let second = kerning(
            &state,
            &QueryKerning {
                source: None,
                pairs: None,
                offset: 1,
                limit: 1,
            },
        )
        .unwrap();
        assert_eq!((second.total_pairs, second.total_groups), (2, 2));
        assert_eq!(second.pairs, all.pairs[1..]);
        assert_eq!(second.groups, all.groups[1..]);

        let other = query(Some(1), None).unwrap();
        assert!(other.pairs.is_empty() && other.groups.is_empty());
        assert_eq!(
            query(Some(5), None).unwrap_err().code,
            ErrorCode::SourceNotFound
        );
    }

    #[test]
    fn features_returns_the_text_of_a_source() {
        let state = state();
        let text = |source| {
            let (first_line, last_line) = (None, None);
            let p = QueryFeatures {
                source,
                first_line,
                last_line,
            };
            features(&state, &p).map(|f| f.text).map_err(|e| e.code)
        };
        assert_eq!(text(None), Ok("languagesystem DFLT dflt;".into()));
        assert_eq!(text(Some(SourceId(1))), Ok(String::new()));
        assert_eq!(text(Some(SourceId(4))), Err(ErrorCode::SourceNotFound));
    }

    #[test]
    fn features_returns_the_lines_asked_for_and_counts_them_all() {
        let mut font = fixture::font();
        fixture::edit_source(&mut font, 0, |s| s.features = Arc::from("a\n\nc\nd"));
        let state = DocState::new(font, Revision(0));
        let lines = |first_line, last_line| {
            let p = QueryFeatures {
                source: None,
                first_line,
                last_line,
            };
            let found = features(&state, &p).unwrap();
            assert_eq!(found.total_lines, 4);
            found.text
        };
        assert_eq!(lines(None, None), "a\n\nc\nd");
        assert_eq!(lines(None, Some(2)), "a\n\n");
        assert_eq!(lines(Some(2), Some(3)), "\nc\n");
        assert_eq!(lines(Some(3), None), "c\nd");
        assert_eq!(lines(Some(4), Some(u32::MAX)), "d");
        // Nothing there: past the end, or the wrong way round.
        assert_eq!(lines(Some(5), None), "");
        assert_eq!(lines(Some(3), Some(2)), "");
        assert_eq!(lines(Some(0), Some(0)), "");
    }
}
