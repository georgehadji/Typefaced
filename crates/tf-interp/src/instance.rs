//! One `<instance>` of a designspace as a font of its own.

use std::sync::Arc;

use tf_model::{
    Designspace, Dimension, Font, FontInfo, Glyph, GlyphLayer, Instance, Kerning, LayerId,
    ModelError, Name, Source, SourceId,
};

use crate::InterpError;
use crate::glyphs::glyphs_at;
use crate::info::font_info;
use crate::kerning::kerning;
use crate::masters::Masters;
use crate::rules::Swaps;

/// The designspace lib's list of glyphs to leave out of the built font.
const SKIP_EXPORT: &str = "public.skipExportGlyphs";

/// `instance` as a font with one source, one layer and no designspace.
///
/// Glyphs are those of [`instance_glyphs`](crate::instance_glyphs), with new IDs, after the
/// designspace rules that hold at the location. Kerning and metrics interpolate over the
/// masters that are the default layer of their source, metrics rounded. Names come from
/// `instance`; features, groups, lib and everything else from the default master.
///
/// `instance` need not be in the designspace. Its localised names and its lib are not used.
pub fn instance(font: &Font, instance: &Instance) -> Result<Font, InterpError> {
    let designspace = font.designspace().ok_or(InterpError::NoDesignspace)?;
    let mut masters = Masters::new(font, designspace, location(designspace, instance)?)?;
    let mut glyphs: Vec<(Name, GlyphLayer)> = glyphs_at(font, &mut masters)?
        .into_iter()
        .filter_map(|(id, layer)| Some((font.glyph(id)?.name.clone(), layer)))
        .collect();

    // A sparse layer has glyphs only: its source's other data belongs to another master.
    let sources: Vec<(usize, &Source)> = designspace
        .masters
        .iter()
        .enumerate()
        .filter_map(|(i, master)| {
            let source = font.source(master.source)?;
            (i == masters.default || source.layers.first()?.id == masters.layers[i])
                .then_some((i, &**source))
        })
        .collect();
    let infos: Vec<(usize, &FontInfo)> = sources.iter().map(|(i, s)| (*i, &*s.font_info)).collect();
    let kernings: Vec<(usize, &Kerning)> = sources.iter().map(|(i, s)| (*i, &s.kerning)).collect();

    let id = designspace.masters[masters.default].source;
    let base = font.source(id).ok_or(InterpError::NoDefaultMaster)?;
    let mut source = (**base).clone();
    let layer = masters.layers[masters.default];
    source.layers.retain(|l| l.id == layer);
    let info = font_info(&base.font_info, &infos, designspace, instance, &mut masters)?;
    source.font_info = Arc::new(info);
    source.kerning = kerning(&kernings, &base.groups, &mut masters)?;

    let exists = |name: &Name| glyphs.iter().any(|(glyph, _)| glyph == name);
    let swaps = Swaps::new(designspace, &masters.target, exists)?;
    swaps.glyphs(&mut glyphs);
    swaps.kerning(&mut source.kerning, &mut source.groups);

    let glyphs = glyphs
        .into_iter()
        .map(|(name, data)| (name, Arc::new(data)));
    Ok(static_font(designspace, id, source, layer, glyphs)?)
}

/// The source `id` as a font of its own: its default layer, no designspace, and glyphs with new
/// IDs in the order of `font`. Nothing is interpolated, so the masters need not match.
pub fn master(font: &Font, id: SourceId) -> Result<Font, InterpError> {
    let source = font.source(id).ok_or(ModelError::SourceNotFound(id))?;
    let mut source = (**source).clone();
    source.layers.truncate(1);
    let layer = source.layers.first().ok_or(ModelError::NoLayers(id))?.id;
    let glyphs = font
        .glyphs()
        .iter()
        .filter_map(|(_, glyph)| Some((glyph.name.clone(), Arc::clone(glyph.layers.get(&layer)?))));
    let none = Designspace::default();
    let designspace = font.designspace().map_or(&none, |d| d);
    Ok(static_font(designspace, id, source, layer, glyphs)?)
}

/// A font of one source with one layer. It leaves out the glyphs that `designspace` does.
fn static_font(
    designspace: &Designspace,
    id: SourceId,
    mut source: Source,
    layer: LayerId,
    glyphs: impl Iterator<Item = (Name, Arc<GlyphLayer>)>,
) -> Result<Font, ModelError> {
    if let Some(skip) = designspace.lib.get(SKIP_EXPORT) {
        Arc::make_mut(&mut source.lib).insert(SKIP_EXPORT.into(), skip.clone());
    }
    let mut font = Font::new(id, source)?;
    for (name, data) in glyphs {
        let mut glyph = Glyph::new(name);
        glyph.layers.insert(layer, data);
        font.insert_glyph(Arc::new(glyph))?;
    }
    Ok(font)
}

/// Whether the designspace and the location and rules of `instance` allow [`instance`](fn@instance)
/// to make it, without making it: only incompatible masters are left to
/// [`check_compatibility`](crate::check_compatibility). An instance without a location is at the
/// default location, so `Instance::default()` checks the designspace alone.
pub fn check_instance(font: &Font, instance: &Instance) -> Result<(), InterpError> {
    let designspace = font.designspace().ok_or(InterpError::NoDesignspace)?;
    let mut masters = Masters::new(font, designspace, location(designspace, instance)?)?;
    let all: Vec<(usize, ())> = (0..masters.layers.len()).map(|i| (i, ())).collect();
    masters.weigh(&all)?;
    let layer = masters.layers[masters.default];
    let exists = |name: &Name| {
        let glyph = font.glyphs().id_of(name).and_then(|id| font.glyph(id));
        glyph.is_some_and(|glyph| glyph.layers.contains_key(&layer))
    };
    Swaps::new(designspace, &masters.target, exists)?;
    Ok(())
}

/// The location of an instance, which may be that of a named location label.
fn location<'a>(
    designspace: &'a Designspace,
    instance: &'a Instance,
) -> Result<&'a [Dimension], InterpError> {
    let Some(label) = &instance.location_label else {
        return Ok(&instance.location);
    };
    let mut labels = designspace.location_labels.iter();
    labels
        .find(|l| l.name == *label)
        .map(|l| &*l.location)
        .ok_or_else(|| InterpError::UnknownLabel {
            label: label.clone(),
        })
}
