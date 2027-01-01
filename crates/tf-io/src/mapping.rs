//! Pure conversions between norad 0.19.2 and `tf-model`, following the inventory table in
//! `tf-model`'s crate docs. No I/O: [`font_from_norad`] reads a loaded `norad::Font` (or
//! [`source_from_norad`] and [`glyphs_from_norad`] one source of a designspace),
//! [`apply_to_norad`] writes one source into its session's shadow `norad::Font` (gate G10), and
//! [`designspace_from_norad`] and [`designspace_to_norad`] convert the designspace.
//!
//! Object identifiers are always passed to norad's constructors and `replace_lib` is called
//! only for an object that has a lib (and so an identifier), so norad never mints a UUID and
//! a second save gives the same bytes.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use norad::designspace as ds;
use tf_model::{
    Anchor, Axis, AxisLabel, AxisMapping, AxisMappingEntry, AxisMappings, AxisSubset, Color,
    Component, Condition, ConditionSet, Contour, Designspace, Dimension, FileStore, Font, FontInfo,
    Glyph, GlyphLayer, Groups, Guideline, Identifier, Image, Instance, Kerning, LayerId, LibDict,
    LibValue, Line, LocalizedString, LocationLabel, Master, Name, Point, PointKind, Rule,
    RuleProcessing, Rules, Source, SourceId, SourceLayer, SubsetValue, Substitution, Transform,
    VariableFont, keys,
};

/// A value one side cannot hold. The message names the place (file, glyph, key).
#[derive(Debug, PartialEq)]
pub(crate) struct MappingError(pub String);

type Result<T> = std::result::Result<T, MappingError>;

fn fail<T>(message: impl Into<String>) -> Result<T> {
    Err(MappingError(message.into()))
}

/// Prefixes an error message with where it happened.
fn within<T>(place: &str, result: Result<T>) -> Result<T> {
    result.map_err(|MappingError(message)| MappingError(format!("{place}: {message}")))
}

// ---- plist values -------------------------------------------------------------------------

pub(crate) fn lib_from_plist(dict: &plist::Dictionary) -> Result<LibDict> {
    dict.iter()
        .map(|(key, value)| Ok((key.clone(), within(key, value_from_plist(value))?)))
        .collect()
}

fn value_from_plist(value: &plist::Value) -> Result<LibValue> {
    Ok(match value {
        plist::Value::Dictionary(dict) => LibValue::Dict(lib_from_plist(dict)?),
        plist::Value::Array(items) => {
            LibValue::Array(items.iter().map(value_from_plist).collect::<Result<_>>()?)
        }
        plist::Value::String(text) => LibValue::String(text.clone()),
        plist::Value::Integer(n) => LibValue::Integer(match (n.as_signed(), n.as_unsigned()) {
            (Some(signed), _) => i128::from(signed),
            (None, Some(unsigned)) => i128::from(unsigned),
            (None, None) => return fail("an integer out of range"),
        }),
        plist::Value::Real(n) => LibValue::Real(*n),
        plist::Value::Boolean(b) => LibValue::Boolean(*b),
        plist::Value::Date(date) => LibValue::Date(date.to_xml_format()),
        plist::Value::Data(bytes) => LibValue::Data(Arc::from(bytes.as_slice())),
        plist::Value::Uid(_) => {
            return fail("a binary-plist UID value is not supported (UFO plists are XML)");
        }
        _ => return fail("an unknown plist value type"),
    })
}

pub(crate) fn lib_to_plist(dict: &LibDict) -> Result<plist::Dictionary> {
    dict.iter()
        .map(|(key, value)| Ok((key.clone(), within(key, value_to_plist(value))?)))
        .collect()
}

fn value_to_plist(value: &LibValue) -> Result<plist::Value> {
    Ok(match value {
        LibValue::Dict(dict) => plist::Value::Dictionary(lib_to_plist(dict)?),
        LibValue::Array(items) => {
            plist::Value::Array(items.iter().map(value_to_plist).collect::<Result<_>>()?)
        }
        LibValue::String(text) => plist::Value::String(text.clone()),
        LibValue::Integer(n) => plist::Value::Integer(if let Ok(signed) = i64::try_from(*n) {
            signed.into()
        } else if let Ok(unsigned) = u64::try_from(*n) {
            unsigned.into()
        } else {
            return fail(format!("the integer {n} does not fit in a plist"));
        }),
        LibValue::Real(n) => plist::Value::Real(*n),
        LibValue::Boolean(b) => plist::Value::Boolean(*b),
        LibValue::Date(text) => plist::Value::Date(
            plist::Date::from_xml_format(text)
                .map_err(|_| MappingError(format!("{text:?} is not a plist date")))?,
        ),
        LibValue::Data(bytes) => plist::Value::Data(bytes.to_vec()),
    })
}

fn object_lib_from(lib: Option<&plist::Dictionary>) -> Result<Option<Arc<LibDict>>> {
    lib.map(|lib| lib_from_plist(lib).map(Arc::new)).transpose()
}

// ---- names and small value objects --------------------------------------------------------

fn name_from(name: &str) -> Result<Name> {
    Name::new(name).map_err(|e| MappingError(e.to_string()))
}

fn name_to(name: &Name) -> Result<norad::Name> {
    norad::Name::new(name).map_err(|e| MappingError(e.to_string()))
}

fn opt_name_from(name: Option<&norad::Name>) -> Result<Option<Name>> {
    name.map(|n| name_from(n)).transpose()
}

fn opt_name_to(name: Option<&Name>) -> Result<Option<norad::Name>> {
    name.map(name_to).transpose()
}

fn id_from(id: Option<&norad::Identifier>) -> Result<Option<Identifier>> {
    id.map(|id| Identifier::new(id.as_str()).map_err(|e| MappingError(e.to_string())))
        .transpose()
}

fn id_to(id: Option<&Identifier>) -> Result<Option<norad::Identifier>> {
    id.map(|id| {
        norad::Identifier::new(id.as_str())
            .map_err(|e| MappingError(format!("identifier {id}: {e}")))
    })
    .transpose()
}

fn color_from(color: Option<&norad::Color>) -> Result<Option<Color>> {
    color
        .map(|c| {
            let (r, g, b, a) = c.channels();
            Color::new(r, g, b, a).map_err(|e| MappingError(e.to_string()))
        })
        .transpose()
}

fn color_to(color: Option<&Color>) -> Result<Option<norad::Color>> {
    color
        .map(|c| {
            let (r, g, b, a) = c.channels();
            norad::Color::new(r, g, b, a).map_err(|e| MappingError(e.to_string()))
        })
        .transpose()
}

fn transform_from(t: &norad::AffineTransform) -> Transform {
    Transform {
        x_scale: t.x_scale,
        xy_scale: t.xy_scale,
        yx_scale: t.yx_scale,
        y_scale: t.y_scale,
        x_offset: t.x_offset,
        y_offset: t.y_offset,
    }
}

fn transform_to(t: &Transform) -> norad::AffineTransform {
    norad::AffineTransform {
        x_scale: t.x_scale,
        xy_scale: t.xy_scale,
        yx_scale: t.yx_scale,
        y_scale: t.y_scale,
        x_offset: t.x_offset,
        y_offset: t.y_offset,
    }
}

fn line_from(line: norad::Line) -> Line {
    match line {
        norad::Line::Vertical(x) => Line::Vertical(x),
        norad::Line::Horizontal(y) => Line::Horizontal(y),
        norad::Line::Angle { x, y, degrees } => Line::Angle { x, y, degrees },
    }
}

fn line_to(line: Line) -> norad::Line {
    match line {
        Line::Vertical(x) => norad::Line::Vertical(x),
        Line::Horizontal(y) => norad::Line::Horizontal(y),
        Line::Angle { x, y, degrees } => norad::Line::Angle { x, y, degrees },
    }
}

fn kind_from(kind: norad::PointType) -> PointKind {
    match kind {
        norad::PointType::Move => PointKind::Move,
        norad::PointType::Line => PointKind::Line,
        norad::PointType::OffCurve => PointKind::OffCurve,
        norad::PointType::Curve => PointKind::Curve,
        norad::PointType::QCurve => PointKind::QCurve,
    }
}

fn kind_to(kind: PointKind) -> norad::PointType {
    match kind {
        PointKind::Move => norad::PointType::Move,
        PointKind::Line => norad::PointType::Line,
        PointKind::OffCurve => norad::PointType::OffCurve,
        PointKind::Curve => norad::PointType::Curve,
        PointKind::QCurve => norad::PointType::QCurve,
    }
}

/// Gives a norad object the model's lib. The identifier was set first (the model requires
/// one with a lib), so `replace_lib` never mints a new one.
macro_rules! set_lib {
    ($object:expr, $lib:expr) => {
        if let Some(lib) = $lib {
            $object.replace_lib(lib_to_plist(lib)?);
        }
    };
}

fn guideline_from(g: &norad::Guideline) -> Result<Guideline> {
    Ok(Guideline {
        line: line_from(g.line),
        name: opt_name_from(g.name.as_ref())?,
        color: color_from(g.color.as_ref())?,
        identifier: id_from(g.identifier())?,
        lib: object_lib_from(g.lib())?,
    })
}

fn guideline_to(g: &Guideline) -> Result<norad::Guideline> {
    let mut out = norad::Guideline::new(
        line_to(g.line),
        opt_name_to(g.name.as_ref())?,
        color_to(g.color.as_ref())?,
        id_to(g.identifier.as_ref())?,
    );
    set_lib!(out, &g.lib);
    Ok(out)
}

// ---- glyphs -------------------------------------------------------------------------------

pub(crate) fn glyph_layer_from(g: &norad::Glyph) -> Result<GlyphLayer> {
    let contours = g
        .contours
        .iter()
        .map(|c| {
            let points = c
                .points
                .iter()
                .map(|p| {
                    Ok(Point {
                        x: p.x,
                        y: p.y,
                        kind: kind_from(p.typ),
                        smooth: p.smooth,
                        name: opt_name_from(p.name.as_ref())?,
                        identifier: id_from(p.identifier())?,
                        lib: object_lib_from(p.lib())?,
                    })
                })
                .collect::<Result<_>>()?;
            Ok(Contour {
                points,
                identifier: id_from(c.identifier())?,
                lib: object_lib_from(c.lib())?,
            })
        })
        .collect::<Result<_>>()?;
    let components = g
        .components
        .iter()
        .map(|c| {
            Ok(Component {
                base: name_from(&c.base)?,
                transform: transform_from(&c.transform),
                identifier: id_from(c.identifier())?,
                lib: object_lib_from(c.lib())?,
            })
        })
        .collect::<Result<_>>()?;
    let anchors = g
        .anchors
        .iter()
        .map(|a| {
            Ok(Anchor {
                x: a.x,
                y: a.y,
                name: opt_name_from(a.name.as_ref())?,
                color: color_from(a.color.as_ref())?,
                identifier: id_from(a.identifier())?,
                lib: object_lib_from(a.lib())?,
            })
        })
        .collect::<Result<_>>()?;
    let image = g
        .image
        .as_ref()
        .map(|image| {
            Ok::<_, MappingError>(Image {
                file_name: image
                    .file_name()
                    .to_str()
                    .ok_or_else(|| MappingError("an image file name is not UTF-8".into()))?
                    .to_owned(),
                color: color_from(image.color.as_ref())?,
                transform: transform_from(&image.transform),
            })
        })
        .transpose()?;
    Ok(GlyphLayer {
        width: g.width,
        height: g.height,
        codepoints: g.codepoints.iter().collect(),
        note: g.note.clone(),
        guidelines: g
            .guidelines
            .iter()
            .map(guideline_from)
            .collect::<Result<_>>()?,
        anchors,
        components,
        contours,
        image,
        lib: Arc::new(lib_from_plist(&g.lib)?),
    })
}

pub(crate) fn glyph_layer_to(name: &Name, g: &GlyphLayer) -> Result<norad::Glyph> {
    // `Glyph::new` panics on an invalid name; checking it first keeps that unreachable.
    let mut out = norad::Glyph::new(&name_to(name)?);
    out.width = g.width;
    out.height = g.height;
    out.codepoints = norad::Codepoints::new(g.codepoints.iter().copied());
    out.note = g.note.clone();
    out.guidelines = g
        .guidelines
        .iter()
        .map(guideline_to)
        .collect::<Result<_>>()?;
    for a in &g.anchors {
        let mut anchor = norad::Anchor::new(
            a.x,
            a.y,
            opt_name_to(a.name.as_ref())?,
            color_to(a.color.as_ref())?,
            id_to(a.identifier.as_ref())?,
        );
        set_lib!(anchor, &a.lib);
        out.anchors.push(anchor);
    }
    for c in &g.components {
        let mut component = norad::Component::new(
            name_to(&c.base)?,
            transform_to(&c.transform),
            id_to(c.identifier.as_ref())?,
        );
        set_lib!(component, &c.lib);
        out.components.push(component);
    }
    for c in &g.contours {
        let mut points = Vec::with_capacity(c.points.len());
        for p in &c.points {
            let mut point = norad::ContourPoint::new(
                p.x,
                p.y,
                kind_to(p.kind),
                p.smooth,
                opt_name_to(p.name.as_ref())?,
                id_to(p.identifier.as_ref())?,
            );
            set_lib!(point, &p.lib);
            points.push(point);
        }
        let mut contour = norad::Contour::new(points, id_to(c.identifier.as_ref())?);
        set_lib!(contour, &c.lib);
        out.contours.push(contour);
    }
    out.image = g
        .image
        .as_ref()
        .map(|image| {
            norad::Image::new(
                PathBuf::from(&image.file_name),
                color_to(image.color.as_ref())?,
                transform_to(&image.transform),
            )
            .map_err(|e| MappingError(format!("image {:?}: {e}", image.file_name)))
        })
        .transpose()?;
    out.lib = lib_to_plist(&g.lib)?;
    Ok(out)
}

// ---- font-level data ----------------------------------------------------------------------

/// `fontinfo.plist` as norad serializes it, minus `guidelines` (typed in the model).
pub(crate) fn font_info_from(info: &norad::FontInfo) -> Result<FontInfo> {
    let plist::Value::Dictionary(mut dict) =
        plist::to_value(info).map_err(|e| MappingError(e.to_string()))?
    else {
        return fail("font info is not a dictionary");
    };
    dict.remove(keys::GUIDELINES);
    Ok(FontInfo {
        fields: lib_from_plist(&dict)?,
        guidelines: info
            .guidelines
            .as_ref()
            .map(|g| g.iter().map(guideline_from).collect::<Result<_>>())
            .transpose()?,
    })
}

pub(crate) fn font_info_to(info: &FontInfo) -> Result<norad::FontInfo> {
    let fields = plist::Value::Dictionary(lib_to_plist(&info.fields)?);
    let mut out: norad::FontInfo =
        plist::from_value(&fields).map_err(|e| MappingError(e.to_string()))?;
    // norad's `FontInfo` ignores keys it does not know; refuse them instead of losing them.
    let plist::Value::Dictionary(known) =
        plist::to_value(&out).map_err(|e| MappingError(e.to_string()))?
    else {
        return fail("font info is not a dictionary");
    };
    if let Some(key) = info.fields.keys().find(|k| !known.contains_key(k)) {
        return fail(format!("{key:?} is not a fontinfo.plist key"));
    }
    out.guidelines = info
        .guidelines
        .as_ref()
        .map(|g| g.iter().map(guideline_to).collect::<Result<_>>())
        .transpose()?;
    out.validate().map_err(|e| MappingError(e.to_string()))?;
    Ok(out)
}

fn kerning_from(kerning: &norad::Kerning) -> Result<Kerning> {
    let mut out = Kerning::new();
    for (first, seconds) in kerning {
        for (second, value) in seconds {
            out.insert((name_from(first)?, name_from(second)?), *value);
        }
    }
    Ok(out)
}

/// Gives `ufo` the numbers a save would write for it: norad writes a whole number of
/// `fontinfo.plist` and `kerning.plist` in 32 bits, and a larger one as the largest. `info` is
/// the `fontinfo.plist` it was read from. Returns one line for each number that changed.
pub(crate) fn fit_numbers(
    ufo: &mut norad::Font,
    info: Option<&plist::Dictionary>,
) -> Result<Vec<String>> {
    let mut changes = Vec::new();
    let mut note = |place: String, from: f64, to: f64| {
        if from != to && from.abs() >= f64::from(i32::MAX) {
            changes.push(format!(
                "{place}: {from} does not fit in 32 bits and is read as {to}"
            ));
        }
    };
    let error = |e: plist::Error| MappingError(e.to_string());
    let written = plist::to_value(&ufo.font_info).map_err(error)?;
    for (key, to) in written.as_dictionary().into_iter().flatten() {
        let from = info.and_then(|info| info.get(key));
        let from = from.map(numbers).unwrap_or_default();
        for (from, to) in from.into_iter().zip(numbers(to)) {
            note(format!("fontinfo.plist, {key}"), from, to);
        }
    }
    for (first, seconds) in &mut ufo.kerning {
        for (second, value) in seconds {
            let fitting = value.clamp(f64::from(i32::MIN), f64::from(i32::MAX));
            if value.fract() == 0.0 && *value != fitting {
                note(format!("kerning.plist, {first} {second}"), *value, fitting);
                *value = fitting;
            }
        }
    }
    if !changes.is_empty() {
        ufo.font_info = plist::from_value(&written).map_err(error)?;
    }
    Ok(changes)
}

/// Every number in a property list value, in order.
fn numbers(value: &plist::Value) -> Vec<f64> {
    match value {
        plist::Value::Integer(n) => {
            let signed = n.as_signed().map(|n| n as f64);
            let value = signed.or_else(|| n.as_unsigned().map(|n| n as f64));
            value.into_iter().collect()
        }
        plist::Value::Real(n) => vec![*n],
        plist::Value::Array(items) => items.iter().flat_map(numbers).collect(),
        plist::Value::Dictionary(dict) => dict.values().flat_map(numbers).collect(),
        _ => Vec::new(),
    }
}

/// The model's kerning, plus the first sides with no pairs that the shadow font had: the
/// model has no home for them, so they come back from the shadow (wave A decision).
fn kerning_to(kerning: &Kerning, shadow: &norad::Kerning) -> Result<norad::Kerning> {
    let mut out = norad::Kerning::new();
    for ((first, second), value) in kerning {
        out.entry(name_to(first)?)
            .or_default()
            .insert(name_to(second)?, *value);
    }
    for (first, seconds) in shadow {
        if seconds.is_empty() {
            out.entry(first.clone()).or_default();
        }
    }
    Ok(out)
}

fn groups_from(groups: &norad::Groups) -> Result<Groups> {
    groups
        .iter()
        .map(|(group, members)| {
            Ok((
                name_from(group)?,
                members
                    .iter()
                    .map(|m| name_from(m))
                    .collect::<Result<Vec<_>>>()?,
            ))
        })
        .collect()
}

fn groups_to(groups: &Groups) -> Result<norad::Groups> {
    groups
        .iter()
        .map(|(group, members)| {
            Ok((
                name_to(group)?,
                members.iter().map(name_to).collect::<Result<_>>()?,
            ))
        })
        .collect()
}

/// Every item of a norad store, loaded; keys `/`-separated.
fn store_from<T: norad::datastore::DataType>(
    store: &norad::datastore::Store<T>,
    dir: &str,
) -> Result<FileStore> {
    let mut out = BTreeMap::new();
    for (path, item) in store.iter() {
        let parts: Option<Vec<&str>> = path.iter().map(|part| part.to_str()).collect();
        let key = parts
            .ok_or_else(|| MappingError(format!("{dir}/{}: not UTF-8", path.display())))?
            .join("/");
        let bytes = item.map_err(|e| MappingError(format!("{dir}/{key}: {e}")))?;
        out.insert(key, bytes);
    }
    Ok(Arc::new(out))
}

fn store_to<T: norad::datastore::DataType>(
    files: &FileStore,
    dir: &str,
    store: &mut norad::datastore::Store<T>,
) -> Result<()> {
    store.clear();
    for (key, bytes) in files.iter() {
        // norad joins the key to the store folder and writes there, so a key must not leave
        // it (`images/` is flat).
        let checked = if dir == "images" {
            crate::limits::check_name(key)
        } else {
            crate::limits::check_relative_path(key).map(|_| ())
        };
        checked.map_err(|reason| MappingError(format!("{dir}/{key}: {reason}")))?;
        store
            .insert(key.split('/').collect(), bytes.to_vec())
            .map_err(|e| MappingError(format!("{dir}/{key}: {e}")))?;
    }
    Ok(())
}

// ---- the whole font -----------------------------------------------------------------------

/// The model of one loaded UFO (source 0, layers numbered in file order, default first) and
/// each layer's norad name, so a save can find the layer in the shadow font.
pub(crate) fn font_from_norad(ufo: &norad::Font) -> Result<(Font, BTreeMap<LayerId, Name>)> {
    let (source, names) = source_from_norad(ufo, 0)?;
    let mut glyphs = BTreeMap::new();
    glyphs_from_norad(ufo, &names, &mut glyphs)?;
    let mut font = Font::new(SourceId(0), source).map_err(|e| MappingError(e.to_string()))?;
    insert_glyphs(&mut font, glyphs)?;
    Ok((font, names))
}

/// The source of one loaded UFO, its layers numbered in file order from `first_layer`
/// (default first), and each layer's norad name.
pub(crate) fn source_from_norad(
    ufo: &norad::Font,
    first_layer: u32,
) -> Result<(Source, BTreeMap<LayerId, Name>)> {
    let mut layers = Vec::new();
    for (index, layer) in ufo.iter_layers().enumerate() {
        let id = u32::try_from(index)
            .ok()
            .and_then(|i| i.checked_add(first_layer))
            .map(LayerId)
            .ok_or_else(|| MappingError("too many layers".into()))?;
        let place = format!("layer {}", layer.name());
        layers.push(SourceLayer {
            id,
            name: within(&place, name_from(layer.name()))?,
            color: within(&place, color_from(layer.color.as_ref()))?,
            lib: Arc::new(within(&place, lib_from_plist(&layer.lib))?),
        });
    }
    let source = Source {
        font_info: Arc::new(within("fontinfo.plist", font_info_from(&ufo.font_info))?),
        lib: Arc::new(within("lib.plist", lib_from_plist(&ufo.lib))?),
        groups: within("groups.plist", groups_from(&ufo.groups))?,
        kerning: within("kerning.plist", kerning_from(&ufo.kerning))?,
        features: Arc::from(ufo.features.as_str()),
        layers,
        data: store_from(&ufo.data, "data")?,
        images: store_from(&ufo.images, "images")?,
    };
    let names: BTreeMap<LayerId, Name> = source
        .layers
        .iter()
        .map(|l| (l.id, l.name.clone()))
        .collect();
    Ok((source, names))
}

/// Adds the `.glif`s of `ufo` to `glyphs`, one model glyph per name across every layer (and
/// every source of a designspace). `names` is the layer map [`source_from_norad`] returned.
pub(crate) fn glyphs_from_norad(
    ufo: &norad::Font,
    names: &BTreeMap<LayerId, Name>,
    glyphs: &mut BTreeMap<String, Glyph>,
) -> Result<()> {
    for (&id, layer) in names.keys().zip(ufo.iter_layers()) {
        for g in layer.iter() {
            let place = format!("glyph {} in layer {}", g.name(), layer.name());
            let data = within(&place, glyph_layer_from(g))?;
            let glyph = match glyphs.entry(g.name().to_string()) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    e.insert(Glyph::new(within(&place, name_from(g.name()))?))
                }
            };
            glyph.layers.insert(id, Arc::new(data));
        }
    }
    Ok(())
}

/// Inserts the collected glyphs, in name order, so glyph IDs follow names.
pub(crate) fn insert_glyphs(font: &mut Font, glyphs: BTreeMap<String, Glyph>) -> Result<()> {
    for glyph in glyphs.into_values() {
        let place = format!("glyph {}", glyph.name);
        font.insert_glyph(Arc::new(glyph))
            .map_err(|e| MappingError(format!("{place}: {e}")))?;
    }
    Ok(())
}

/// Writes source `source_id` of the font into `shadow`, the norad font it was loaded from (or
/// an empty one). Existing layers and glyphs keep their folder and file names (G10); layers
/// and glyphs the model no longer has are removed. Returns each layer's new norad name.
pub(crate) fn apply_to_norad(
    font: &Font,
    source_id: SourceId,
    old_names: &BTreeMap<LayerId, Name>,
    shadow: &mut norad::Font,
) -> Result<BTreeMap<LayerId, Name>> {
    let Some(source) = font.source(source_id) else {
        return fail(format!("the font has no source {}", source_id.0));
    };
    shadow.font_info = within("fontinfo.plist", font_info_to(&source.font_info))?;
    shadow.lib = within("lib.plist", lib_to_plist(&source.lib))?;
    shadow.groups = within("groups.plist", groups_to(&source.groups))?;
    shadow.kerning = within(
        "kerning.plist",
        kerning_to(&source.kerning, &shadow.kerning),
    )?;
    shadow.features = source.features.to_string();
    store_to(&source.data, "data", &mut shadow.data)?;
    store_to(&source.images, "images", &mut shadow.images)?;
    sync_layers(source, old_names, shadow)?;

    let mut names = BTreeMap::new();
    for layer in &source.layers {
        let place = format!("layer {}", layer.name);
        let target = shadow
            .layers
            .get_mut(&layer.name)
            .ok_or_else(|| MappingError(format!("{place}: missing after sync")))?;
        target.color = within(&place, color_to(layer.color.as_ref()))?;
        target.lib = within(&place, lib_to_plist(&layer.lib))?;
        let wanted: BTreeSet<&str> = font
            .glyphs()
            .iter()
            .filter(|(_, g)| g.layers.contains_key(&layer.id))
            .map(|(_, g)| g.name.as_str())
            .collect();
        let stale: Vec<norad::Name> = target
            .iter()
            .map(|g| g.name().clone())
            .filter(|n| !wanted.contains(n.as_str()))
            .collect();
        for name in stale {
            target.remove_glyph(&name);
        }
        for (_, glyph) in font.glyphs().iter() {
            if let Some(data) = glyph.layers.get(&layer.id) {
                let place = format!("glyph {} in layer {}", glyph.name, layer.name);
                // Keeps the `.glif` file name of a glyph the layer already has (G10).
                target.insert_glyph(within(&place, glyph_layer_to(&glyph.name, data))?);
            }
        }
        names.insert(layer.id, layer.name.clone());
    }
    Ok(names)
}

/// Makes the shadow's layer set match the source: removes, renames and adds layers.
// ponytail: layer order follows the shadow for existing layers and new ones are appended;
// no M1 command reorders layers or changes the default layer (Step 10 or later, if needed).
fn sync_layers(
    source: &Source,
    old_names: &BTreeMap<LayerId, Name>,
    shadow: &mut norad::Font,
) -> Result<()> {
    let default = source
        .layers
        .first()
        .ok_or_else(|| MappingError("the source has no layers".into()))?;
    // The model's first layer is always norad's default layer (the `glyphs` folder).
    let mut previous: BTreeMap<LayerId, String> = source
        .layers
        .iter()
        .filter_map(|l| old_names.get(&l.id).map(|n| (l.id, n.to_string())))
        .collect();
    previous.insert(default.id, shadow.default_layer().name().to_string());
    let keep: BTreeSet<&str> = previous.values().map(String::as_str).collect();
    let stale: Vec<String> = shadow
        .iter_layers()
        .skip(1)
        .map(|l| l.name().to_string())
        .filter(|n| !keep.contains(n.as_str()))
        .collect();
    for name in stale {
        shadow.layers.remove(&name);
    }
    let rename = |shadow: &mut norad::Font, from: &str, to: &str| {
        shadow
            .layers
            .rename_layer(from, to, false)
            .map_err(|e| MappingError(format!("layer {from} -> {to}: {e}")))
    };
    // Two phases through temporary names, so swaps (a↔b) and chains (a→b, b→c) work.
    let renames: Vec<(String, &str, String)> = source
        .layers
        .iter()
        .filter_map(|l| {
            previous
                .get(&l.id)
                .filter(|old| old.as_str() != l.name.as_str())
                .map(|old| (old.clone(), l.name.as_str()))
        })
        .enumerate()
        .map(|(i, (old, wanted))| (old, wanted, format!("tf-io.renaming.{i}")))
        .collect();
    for (old, _, temporary) in &renames {
        rename(shadow, old, temporary)?;
    }
    for (_, wanted, temporary) in &renames {
        rename(shadow, temporary, wanted)?;
    }
    // ponytail: norad forgets the loaded layer folder names (its `path_set` starts empty), so
    // a new layer whose default folder name equals an existing, oddly named folder fails at
    // save with `E_SAVE_FAILED`; no M1 command adds layers.
    for layer in &source.layers {
        if !previous.contains_key(&layer.id) {
            shadow
                .layers
                .new_layer(&layer.name)
                .map_err(|e| MappingError(format!("layer {}: {e}", layer.name)))?;
        }
    }
    Ok(())
}

// ---- designspace --------------------------------------------------------------------------

/// The model of a loaded designspace; `masters` holds one [`Master`] per `<source>`, in
/// order, with its model source and layer already resolved.
pub(crate) fn designspace_from_norad(
    doc: &ds::DesignSpaceDocument,
    masters: Vec<Master>,
) -> Result<Designspace> {
    Ok(Designspace {
        format: doc.format,
        elided_fallback_name: doc.elided_fallback_name.clone(),
        axes: doc.axes.iter().map(axis_from).collect(),
        axis_mappings: doc.axis_mappings.as_ref().map(|m| AxisMappings {
            description: m.description.clone(),
            mappings: m
                .mappings
                .iter()
                .map(|e| AxisMappingEntry {
                    description: e.description.clone(),
                    input: e.input.iter().map(dimension_from).collect(),
                    output: e.output.iter().map(dimension_from).collect(),
                })
                .collect(),
        }),
        location_labels: doc
            .location_labels
            .iter()
            .map(|l| LocationLabel {
                name: l.name.clone(),
                elidable: l.elidable,
                older_sibling: l.older_sibling,
                label_names: strings_from(&l.label_names),
                location: l.location.iter().map(dimension_from).collect(),
            })
            .collect(),
        rules: Rules {
            processing: match doc.rules.processing {
                ds::RuleProcessing::First => RuleProcessing::First,
                ds::RuleProcessing::Last => RuleProcessing::Last,
            },
            rules: doc
                .rules
                .rules
                .iter()
                .map(|rule| {
                    Ok(Rule {
                        name: rule.name.clone(),
                        condition_sets: rule
                            .condition_sets
                            .iter()
                            .map(|set| ConditionSet {
                                conditions: set
                                    .conditions
                                    .iter()
                                    .map(|c| Condition {
                                        name: c.name.clone(),
                                        minimum: c.minimum,
                                        maximum: c.maximum,
                                    })
                                    .collect(),
                            })
                            .collect(),
                        substitutions: rule
                            .substitutions
                            .iter()
                            .map(|s| {
                                Ok(Substitution {
                                    name: name_from(&s.name)?,
                                    with: name_from(&s.with)?,
                                })
                            })
                            .collect::<Result<_>>()?,
                    })
                })
                .collect::<Result<_>>()?,
        },
        masters,
        variable_fonts: doc
            .variable_fonts
            .iter()
            .map(|f| {
                Ok(VariableFont {
                    name: f.name.clone(),
                    filename: f.filename.clone(),
                    axis_subsets: f.axis_subsets.iter().map(subset_from).collect(),
                    lib: within("variable font lib", lib_from_plist(&f.lib))?,
                })
            })
            .collect::<Result<_>>()?,
        instances: doc
            .instances
            .iter()
            .map(|i| {
                Ok(Instance {
                    name: i.name.clone(),
                    familyname: i.familyname.clone(),
                    stylename: i.stylename.clone(),
                    filename: i.filename.clone(),
                    postscriptfontname: i.postscriptfontname.clone(),
                    stylemapfamilyname: i.stylemapfamilyname.clone(),
                    stylemapstylename: i.stylemapstylename.clone(),
                    location_label: i.location_label.clone(),
                    localised_style_names: strings_from(&i.localised_style_names),
                    localised_family_names: strings_from(&i.localised_family_names),
                    localised_style_map_style_names: strings_from(
                        &i.localised_style_map_style_names,
                    ),
                    localised_style_map_family_names: strings_from(
                        &i.localised_style_map_family_names,
                    ),
                    location: i.location.iter().map(dimension_from).collect(),
                    lib: within("instance lib", lib_from_plist(&i.lib))?,
                })
            })
            .collect::<Result<_>>()?,
        lib: within("designspace lib", lib_from_plist(&doc.lib))?,
    })
}

/// norad's form of a model designspace; `layer_name` gives the norad name of a master's
/// layer.
pub(crate) fn designspace_to_norad(
    designspace: &Designspace,
    layer_name: impl Fn(&Master) -> Result<Option<String>>,
) -> Result<ds::DesignSpaceDocument> {
    Ok(ds::DesignSpaceDocument {
        format: designspace.format,
        elided_fallback_name: designspace.elided_fallback_name.clone(),
        axes: designspace.axes.iter().map(axis_to).collect(),
        axis_mappings: designspace
            .axis_mappings
            .as_ref()
            .map(|m| ds::AxisMappings {
                description: m.description.clone(),
                mappings: m
                    .mappings
                    .iter()
                    .map(|e| ds::AxisMappingEntry {
                        description: e.description.clone(),
                        input: e.input.iter().map(dimension_to).collect(),
                        output: e.output.iter().map(dimension_to).collect(),
                    })
                    .collect(),
            }),
        location_labels: designspace
            .location_labels
            .iter()
            .map(|l| ds::LocationLabel {
                name: l.name.clone(),
                elidable: l.elidable,
                older_sibling: l.older_sibling,
                label_names: strings_to(&l.label_names),
                location: l.location.iter().map(dimension_to).collect(),
            })
            .collect(),
        rules: ds::Rules {
            processing: match designspace.rules.processing {
                RuleProcessing::First => ds::RuleProcessing::First,
                RuleProcessing::Last => ds::RuleProcessing::Last,
            },
            rules: designspace
                .rules
                .rules
                .iter()
                .map(|rule| {
                    Ok(ds::Rule {
                        name: rule.name.clone(),
                        condition_sets: rule
                            .condition_sets
                            .iter()
                            .map(|set| ds::ConditionSet {
                                conditions: set
                                    .conditions
                                    .iter()
                                    .map(|c| ds::Condition {
                                        name: c.name.clone(),
                                        minimum: c.minimum,
                                        maximum: c.maximum,
                                    })
                                    .collect(),
                            })
                            .collect(),
                        substitutions: rule
                            .substitutions
                            .iter()
                            .map(|s| {
                                Ok(ds::Substitution {
                                    name: name_to(&s.name)?,
                                    with: name_to(&s.with)?,
                                })
                            })
                            .collect::<Result<_>>()?,
                    })
                })
                .collect::<Result<_>>()?,
        },
        sources: designspace
            .masters
            .iter()
            .map(|m| {
                Ok(ds::Source {
                    familyname: m.familyname.clone(),
                    stylename: m.stylename.clone(),
                    name: m.name.clone(),
                    filename: m.filename.clone(),
                    layer: layer_name(m)?,
                    localised_family_names: strings_to(&m.localised_family_names),
                    location: m.location.iter().map(dimension_to).collect(),
                })
            })
            .collect::<Result<_>>()?,
        variable_fonts: designspace
            .variable_fonts
            .iter()
            .map(|f| {
                Ok(ds::VariableFont {
                    name: f.name.clone(),
                    filename: f.filename.clone(),
                    axis_subsets: f.axis_subsets.iter().map(subset_to).collect(),
                    lib: within("variable font lib", lib_to_plist(&f.lib))?,
                })
            })
            .collect::<Result<_>>()?,
        instances: designspace
            .instances
            .iter()
            .map(|i| {
                Ok(ds::Instance {
                    familyname: i.familyname.clone(),
                    stylename: i.stylename.clone(),
                    name: i.name.clone(),
                    filename: i.filename.clone(),
                    postscriptfontname: i.postscriptfontname.clone(),
                    stylemapfamilyname: i.stylemapfamilyname.clone(),
                    stylemapstylename: i.stylemapstylename.clone(),
                    location_label: i.location_label.clone(),
                    localised_style_names: strings_to(&i.localised_style_names),
                    localised_family_names: strings_to(&i.localised_family_names),
                    localised_style_map_style_names: strings_to(&i.localised_style_map_style_names),
                    localised_style_map_family_names: strings_to(
                        &i.localised_style_map_family_names,
                    ),
                    location: i.location.iter().map(dimension_to).collect(),
                    lib: within("instance lib", lib_to_plist(&i.lib))?,
                })
            })
            .collect::<Result<_>>()?,
        lib: within("designspace lib", lib_to_plist(&designspace.lib))?,
    })
}

fn axis_from(a: &ds::Axis) -> Axis {
    Axis {
        name: a.name.clone(),
        tag: a.tag.clone(),
        default: a.default,
        hidden: a.hidden,
        minimum: a.minimum,
        maximum: a.maximum,
        values: a.values.clone(),
        map: a.map.as_ref().map(|map| {
            map.iter()
                .map(|m| AxisMapping {
                    input: m.input,
                    output: m.output,
                })
                .collect()
        }),
        label_names: strings_from(&a.label_names),
        axis_ordering: a.axis_ordering,
        axis_labels: a
            .axis_labels
            .iter()
            .map(|l| AxisLabel {
                name: l.name.clone(),
                user_value: l.user_value,
                user_minimum: l.user_minimum,
                user_maximum: l.user_maximum,
                elidable: l.elidable,
                older_sibling: l.older_sibling,
                linked_user_value: l.linked_user_value,
                label_names: strings_from(&l.label_names),
            })
            .collect(),
    }
}

fn axis_to(a: &Axis) -> ds::Axis {
    ds::Axis {
        name: a.name.clone(),
        tag: a.tag.clone(),
        default: a.default,
        hidden: a.hidden,
        minimum: a.minimum,
        maximum: a.maximum,
        values: a.values.clone(),
        map: a.map.as_ref().map(|map| {
            map.iter()
                .map(|m| ds::AxisMapping {
                    input: m.input,
                    output: m.output,
                })
                .collect()
        }),
        label_names: strings_to(&a.label_names),
        axis_ordering: a.axis_ordering,
        axis_labels: a
            .axis_labels
            .iter()
            .map(|l| ds::AxisLabel {
                name: l.name.clone(),
                user_value: l.user_value,
                user_minimum: l.user_minimum,
                user_maximum: l.user_maximum,
                elidable: l.elidable,
                older_sibling: l.older_sibling,
                linked_user_value: l.linked_user_value,
                label_names: strings_to(&l.label_names),
            })
            .collect(),
    }
}

pub(crate) fn strings_from(strings: &[ds::LocalizedString]) -> Vec<LocalizedString> {
    let strings = strings.iter().map(|l| LocalizedString {
        language: l.language.clone(),
        string: l.string.clone(),
    });
    strings.collect()
}

fn strings_to(strings: &[LocalizedString]) -> Vec<ds::LocalizedString> {
    let strings = strings.iter().map(|l| ds::LocalizedString {
        language: l.language.clone(),
        string: l.string.clone(),
    });
    strings.collect()
}

fn subset_from(subset: &ds::AxisSubset) -> AxisSubset {
    AxisSubset {
        name: subset.name.clone(),
        value: match subset.value {
            ds::SubsetValue::Range {
                minimum,
                default,
                maximum,
            } => SubsetValue::Range {
                minimum,
                default,
                maximum,
            },
            ds::SubsetValue::Discrete(value) => SubsetValue::Discrete(value),
        },
    }
}

fn subset_to(subset: &AxisSubset) -> ds::AxisSubset {
    ds::AxisSubset {
        name: subset.name.clone(),
        value: match subset.value {
            SubsetValue::Range {
                minimum,
                default,
                maximum,
            } => ds::SubsetValue::Range {
                minimum,
                default,
                maximum,
            },
            SubsetValue::Discrete(value) => ds::SubsetValue::Discrete(value),
        },
    }
}

pub(crate) fn dimension_from(d: &ds::Dimension) -> Dimension {
    Dimension {
        name: d.name.clone(),
        uservalue: d.uservalue,
        xvalue: d.xvalue,
        yvalue: d.yvalue,
    }
}

fn dimension_to(d: &Dimension) -> ds::Dimension {
    ds::Dimension {
        name: d.name.clone(),
        uservalue: d.uservalue,
        xvalue: d.xvalue,
        yvalue: d.yvalue,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plist_values_round_trip() {
        let date = plist::Date::from_xml_format("2024-01-31T12:00:00Z").unwrap();
        let dict: plist::Dictionary = [
            ("z", plist::Value::Boolean(true)),
            ("a", plist::Value::Integer((-3i64).into())),
            ("big", plist::Value::Integer(u64::MAX.into())),
            ("r", plist::Value::Real(0.5)),
            ("s", plist::Value::String("x".into())),
            ("d", plist::Value::Date(date)),
            ("bytes", plist::Value::Data(vec![1, 2])),
            (
                "list",
                plist::Value::Array(vec![plist::Value::Boolean(false)]),
            ),
            ("nested", plist::Value::Dictionary(plist::Dictionary::new())),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        let model = lib_from_plist(&dict).unwrap();
        assert_eq!(model.keys().next().map(String::as_str), Some("z"));
        assert_eq!(model["big"], LibValue::Integer(i128::from(u64::MAX)));
        assert_eq!(lib_to_plist(&model).unwrap(), dict);
    }

    #[test]
    fn values_a_plist_cannot_hold_are_refused_with_their_key() {
        let mut dict = plist::Dictionary::new();
        dict.insert("k".into(), plist::Value::Uid(plist::Uid::new(1)));
        let error = lib_from_plist(&dict).unwrap_err();
        assert!(error.0.starts_with("k: a binary-plist UID"), "{}", error.0);

        let mut lib = LibDict::new();
        lib.insert("n".into(), LibValue::Integer(i128::MAX));
        assert!(
            lib_to_plist(&lib)
                .unwrap_err()
                .0
                .starts_with("n: the integer")
        );
        let mut lib = LibDict::new();
        lib.insert("d".into(), LibValue::Date("yesterday".into()));
        assert!(
            lib_to_plist(&lib)
                .unwrap_err()
                .0
                .contains("not a plist date")
        );
    }

    #[test]
    fn font_info_round_trips_through_the_plist_fields() {
        let info = norad::FontInfo {
            family_name: Some("F".into()),
            units_per_em: Some(1000u32.into()),
            ascender: Some(750.0),
            descender: Some(-250.5),
            open_type_os2_selection: Some(vec![7]),
            guidelines: Some(vec![norad::Guideline::new(
                norad::Line::Horizontal(1.0),
                None,
                None,
                None,
            )]),
            ..Default::default()
        };
        let model = font_info_from(&info).unwrap();
        assert_eq!(model.fields["unitsPerEm"], LibValue::Integer(1000));
        assert_eq!(model.fields["descender"], LibValue::Real(-250.5));
        assert!(!model.fields.contains_key(keys::GUIDELINES));
        assert_eq!(font_info_to(&model).unwrap(), info);
        assert_eq!(
            font_info_from(&norad::FontInfo::default()).unwrap(),
            FontInfo::default()
        );
    }

    #[test]
    fn unknown_or_invalid_font_info_fields_are_refused() {
        let mut info = FontInfo::default();
        info.fields
            .insert("madeUpKey".into(), LibValue::Boolean(true));
        assert!(font_info_to(&info).unwrap_err().0.contains("madeUpKey"));
        let mut info = FontInfo::default();
        info.fields
            .insert("unitsPerEm".into(), LibValue::String("big".into()));
        assert!(font_info_to(&info).is_err());
        let mut info = FontInfo::default();
        info.fields.insert(
            "openTypeOS2Selection".into(),
            LibValue::Array(vec![LibValue::Integer(0)]),
        );
        assert!(font_info_to(&info).is_err());
    }

    #[test]
    fn kerning_flattens_and_restores_empty_first_sides() {
        let n = |s: &str| norad::Name::new(s).unwrap();
        let mut kerning = norad::Kerning::new();
        kerning.insert(n("A"), [(n("V"), -80.0)].into_iter().collect());
        kerning.insert(n("B"), BTreeMap::new());
        let model = kerning_from(&kerning).unwrap();
        assert_eq!(model.len(), 1);
        assert_eq!(kerning_to(&model, &kerning).unwrap(), kerning);
        assert_eq!(kerning_to(&model, &norad::Kerning::new()).unwrap().len(), 1);
    }

    #[test]
    fn invalid_images_and_identifiers_are_refused() {
        let layer = GlyphLayer {
            image: Some(Image {
                file_name: "sub/x.png".into(),
                color: None,
                transform: Transform::default(),
            }),
            ..GlyphLayer::default()
        };
        let name = Name::new("A").unwrap();
        assert!(
            glyph_layer_to(&name, &layer)
                .unwrap_err()
                .0
                .contains("sub/x.png")
        );
    }
}
