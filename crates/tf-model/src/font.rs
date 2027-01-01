//! The aggregate root: a font project. Every change goes through a `Font` method that checks
//! the invariants first and leaves the font unchanged when it fails.
//!
//! Invariants: glyph names are unique and every glyph has at least one layer; every contour
//! is a valid UFO point sequence; every `LayerId` a glyph or designspace master uses belongs
//! to a source; layer IDs are unique across sources and layer names within a source; object
//! identifiers are unique per glyph layer and per font info, and an object with a lib has an
//! identifier; no font (`lib.plist`) or glyph lib holds `public.objectLibs`; every number is
//! finite, so a font always equals itself.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use imbl::OrdMap;
use imbl::ordmap::DiffItem;

use crate::validate::{
    Warning, check_designspace, check_finite, check_font_info, check_glyph_layer, check_lib,
    check_lib_numbers, check_units_per_em, glyph_layer_texts, source_texts,
};
use crate::{
    Designspace, Glyph, GlyphId, GlyphTable, LayerId, ModelError, Name, Source, SourceId,
    ValueError,
};

/// Project files that are not font sources (filled by `tf-io`'s `.typefaced` package, Step 11).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectFiles {
    /// The package's project id (a UUID string).
    pub id: Option<String>,
    /// Package `assets/` and `ai/` files and a folder project's `typefaced/` folder:
    /// path relative to the project root, `/`-separated → bytes.
    pub files: BTreeMap<String, Arc<[u8]>>,
}

/// A font project: sources (UFOs), glyphs across their layers, an optional designspace and
/// project files. Cloning copies a few pointers.
#[derive(Clone, Debug, PartialEq)]
pub struct Font {
    glyphs: GlyphTable,
    sources: OrdMap<SourceId, Arc<Source>>,
    default_source: SourceId,
    default_layer: LayerId,
    designspace: Option<Arc<Designspace>>,
    project: Arc<ProjectFiles>,
}

impl Font {
    /// A font with one source and no glyphs. The source's first layer is the default layer.
    pub fn new(id: SourceId, source: Source) -> Result<Self, ModelError> {
        check_source(id, &source, &BTreeSet::new(), None)?;
        let default_layer = source.layers.first().ok_or(ModelError::NoLayers(id))?.id;
        Ok(Self {
            glyphs: GlyphTable::new(),
            sources: OrdMap::unit(id, Arc::new(source)),
            default_source: id,
            default_layer,
            designspace: None,
            project: Arc::default(),
        })
    }

    /// The glyph table.
    pub fn glyphs(&self) -> &GlyphTable {
        &self.glyphs
    }

    /// The live glyph with this ID.
    pub fn glyph(&self, id: GlyphId) -> Option<&Arc<Glyph>> {
        self.glyphs.get(id)
    }

    /// Sources in ID order.
    pub fn sources(&self) -> impl Iterator<Item = (SourceId, &Arc<Source>)> {
        self.sources.iter().map(|(id, source)| (*id, source))
    }

    /// One source by ID.
    pub fn source(&self, id: SourceId) -> Option<&Arc<Source>> {
        self.sources.get(&id)
    }

    /// The source of the default master; font-data commands use it when none is named.
    pub fn default_source(&self) -> SourceId {
        self.default_source
    }

    /// The default master's layer; a glyph's code points are read from it.
    pub fn default_layer(&self) -> LayerId {
        self.default_layer
    }

    /// The source a layer belongs to.
    pub fn layer_source(&self, layer: LayerId) -> Option<SourceId> {
        self.sources
            .iter()
            .find(|(_, source)| source.layer(layer).is_some())
            .map(|(id, _)| *id)
    }

    /// The designspace of a multi-master project.
    pub fn designspace(&self) -> Option<&Arc<Designspace>> {
        self.designspace.as_ref()
    }

    /// Project files that are not font sources.
    pub fn project(&self) -> &Arc<ProjectFiles> {
        &self.project
    }

    /// A glyph's code points: its default-layer code points; empty when the glyph is not in
    /// the default layer or does not exist.
    pub fn codepoints(&self, id: GlyphId) -> &[char] {
        self.glyphs
            .get(id)
            .map_or(&[], |glyph| glyph.codepoints(self.default_layer))
    }

    /// Adds a source. Its layer IDs must be new to the font.
    pub fn add_source(&mut self, id: SourceId, source: Source) -> Result<(), ModelError> {
        if self.sources.contains_key(&id) {
            return Err(ModelError::SourceExists(id));
        }
        check_source(id, &source, &self.layer_ids_except(None), None)?;
        self.sources.insert(id, Arc::new(source));
        Ok(())
    }

    /// Replaces a source and returns the old one. A layer that disappears must not be the
    /// default layer or be used by a glyph or a designspace master.
    pub fn replace_source(
        &mut self,
        id: SourceId,
        source: Arc<Source>,
    ) -> Result<Arc<Source>, ModelError> {
        let old = Arc::clone(
            self.sources
                .get(&id)
                .ok_or(ModelError::SourceNotFound(id))?,
        );
        check_source(id, &source, &self.layer_ids_except(Some(id)), Some(&old))?;
        for layer in old.layers.iter().map(|l| l.id) {
            if source.layer(layer).is_none() && self.layer_in_use(layer) {
                return Err(ModelError::LayerInUse(layer));
            }
        }
        self.sources.insert(id, source);
        Ok(old)
    }

    /// Makes `layer` the default layer, and its source the default source.
    pub fn set_default_layer(&mut self, layer: LayerId) -> Result<(), ModelError> {
        self.default_source = self
            .layer_source(layer)
            .ok_or(ModelError::LayerNotFound(layer))?;
        self.default_layer = layer;
        Ok(())
    }

    /// Sets or clears the designspace. Its numbers must be finite, and every master must name
    /// an existing source and, if it names a layer, a layer of that source.
    pub fn set_designspace(&mut self, designspace: Option<Designspace>) -> Result<(), ModelError> {
        designspace.iter().try_for_each(check_designspace)?;
        for master in designspace.iter().flat_map(|d| &d.masters) {
            let source = self
                .sources
                .get(&master.source)
                .ok_or(ModelError::SourceNotFound(master.source))?;
            if let Some(layer) = master.layer
                && source.layer(layer).is_none()
            {
                return Err(ModelError::LayerNotFound(layer));
            }
        }
        self.designspace = designspace.map(Arc::new);
        Ok(())
    }

    /// Replaces the project files.
    pub fn set_project(&mut self, project: ProjectFiles) {
        self.project = Arc::new(project);
    }

    /// Adds a glyph and returns its new ID. Every layer must exist and pass the
    /// checks, and the name must be free.
    pub fn insert_glyph(&mut self, glyph: Arc<Glyph>) -> Result<GlyphId, ModelError> {
        self.check_glyph(&glyph)?;
        self.glyphs.insert(glyph)
    }

    /// Replaces a glyph (a new name renames it) and returns the old one.
    pub fn replace_glyph(
        &mut self,
        id: GlyphId,
        glyph: Arc<Glyph>,
    ) -> Result<Arc<Glyph>, ModelError> {
        self.check_glyph(&glyph)?;
        self.glyphs.replace(id, glyph)
    }

    /// Sets several glyph slots at once ([`GlyphTable::set_all`]): glyphs may swap names, and
    /// a tombstone may come back. Every new glyph passes the checks of `insert_glyph`.
    pub fn set_glyphs(
        &mut self,
        changes: &BTreeMap<GlyphId, Option<Arc<Glyph>>>,
    ) -> Result<(), ModelError> {
        for glyph in changes.values().flatten() {
            self.check_glyph(glyph)?;
        }
        self.glyphs.set_all(changes)
    }

    /// Runs several changes as one: `edit` works on a copy (cheap: a few pointers), which
    /// replaces `self` only when `edit` returns `Ok`. On `Err`, `self` is unchanged.
    pub fn try_update<T, E>(
        &mut self,
        edit: impl FnOnce(&mut Self) -> Result<T, E>,
    ) -> Result<T, E> {
        let mut draft = self.clone();
        let value = edit(&mut draft)?;
        *self = draft;
        Ok(value)
    }

    /// Pads the glyph table with tombstones to `slots` slots ([`GlyphTable::reserve`]).
    pub fn reserve_glyph_slots(&mut self, slots: usize) -> Result<(), ModelError> {
        self.glyphs.reserve(slots)
    }

    /// Deletes a glyph, leaving a tombstone, and returns it.
    pub fn remove_glyph(&mut self, id: GlyphId) -> Result<Arc<Glyph>, ModelError> {
        self.glyphs.remove(id)
    }

    /// The same font with glyph IDs renumbered without tombstones. **Load only**: open
    /// sandboxes, undo snapshots and clients hold glyph IDs. Model data names glyphs, never
    /// IDs, so nothing else changes.
    #[must_use]
    pub fn compact(&self) -> Self {
        Self {
            glyphs: self.glyphs.compact(),
            ..self.clone()
        }
    }

    /// Content a user should know about: em sizes that are not above 0, characters XML cannot
    /// hold, and components whose base glyph does not exist. Names are checked where they are
    /// defined, not where they are used. A designspace's texts are not checked.
    pub fn warnings(&self) -> Vec<Warning> {
        let mut warnings = Vec::new();
        for (id, source) in self.sources() {
            let file = self.file_prefix(id);
            if let Some(value) = source.font_info.units_per_em()
                && check_units_per_em(value).is_err()
            {
                warnings.push(Warning::UnitsPerEm {
                    place: format!("{file}fontinfo.plist, unitsPerEm"),
                    value,
                });
            }
            for (place, character) in source_texts(source) {
                warnings.push(Warning::ForbiddenCharacter {
                    place: format!("{file}{place}"),
                    character,
                });
            }
        }
        for (glyph, data) in self.glyphs.iter() {
            let name = &data.name;
            for (layer, data) in &data.layers {
                for (place, character) in glyph_layer_texts(name, data) {
                    let source = self.layer_source(*layer);
                    let file = source.map(|id| self.file_prefix(id)).unwrap_or_default();
                    let layer = source
                        .and_then(|id| self.source(id)?.layer(*layer))
                        .map_or("?", |layer| layer.name.as_str());
                    warnings.push(Warning::ForbiddenCharacter {
                        place: format!("{file}glyph {:?}, layer {layer:?}, {place}", name.as_str()),
                        character,
                    });
                }
                for component in &data.components {
                    if self.glyphs.id_of(&component.base).is_none() {
                        warnings.push(Warning::DanglingComponent {
                            glyph,
                            layer: *layer,
                            base: component.base.clone(),
                        });
                    }
                }
            }
        }
        warnings
    }

    /// `<file>, ` to tell the sources of a designspace apart; empty for the only source.
    fn file_prefix(&self, source: SourceId) -> String {
        if self.sources.len() == 1 {
            return String::new();
        }
        let masters = self.designspace.iter().flat_map(|d| &d.masters);
        let file = masters
            .filter(|master| master.source == source)
            .map(|master| master.filename.clone())
            .next();
        format!("{}, ", file.unwrap_or_else(|| source.to_string()))
    }

    fn check_glyph(&self, glyph: &Glyph) -> Result<(), ModelError> {
        if glyph.layers.is_empty() {
            return Err(ModelError::NoGlyphLayers(glyph.name.clone()));
        }
        for (layer, data) in &glyph.layers {
            if self.layer_source(*layer).is_none() {
                return Err(ModelError::LayerNotFound(*layer));
            }
            check_glyph_layer(&glyph.name, *layer, data)?;
        }
        Ok(())
    }

    /// Layer IDs of every source except `except`.
    fn layer_ids_except(&self, except: Option<SourceId>) -> BTreeSet<LayerId> {
        self.sources
            .iter()
            .filter(|(id, _)| Some(**id) != except)
            .flat_map(|(_, source)| source.layers.iter().map(|layer| layer.id))
            .collect()
    }

    /// Whether the default layer, a designspace master or a glyph uses `layer`. Scans the
    /// glyph table, so it runs only when a source drops a layer.
    fn layer_in_use(&self, layer: LayerId) -> bool {
        layer == self.default_layer
            || self
                .designspace
                .iter()
                .flat_map(|d| &d.masters)
                .any(|m| m.layer == Some(layer))
            || self
                .glyphs
                .iter()
                .any(|(_, glyph)| glyph.layers.contains_key(&layer))
    }
}

/// Checks a source on its own and against the layer IDs other sources use: at least one
/// layer, unique layer IDs and names, no reserved keys, finite numbers. Of the large parts
/// (kerning, libs) it checks only what differs from `old`, the source it replaces.
fn check_source(
    id: SourceId,
    source: &Source,
    taken: &BTreeSet<LayerId>,
    old: Option<&Source>,
) -> Result<(), ModelError> {
    if source.layers.is_empty() {
        return Err(ModelError::NoLayers(id));
    }
    check_lib(&source.lib)?;
    check_font_info(id, &source.font_info)?;
    let invalid = |what: String, reason: ValueError| ModelError::InvalidValue {
        place: format!("{id}, {what}"),
        reason,
    };
    if !old.is_some_and(|old| Arc::ptr_eq(&old.lib, &source.lib)) {
        check_lib_numbers(&source.lib).map_err(|e| invalid("a number in the lib".into(), e))?;
    }
    let kerning = |(left, right): &(Name, Name), value: f64| {
        check_finite(value).map_err(|e| invalid(format!("the kerning of {left} and {right}"), e))
    };
    match old {
        None => source
            .kerning
            .iter()
            .try_for_each(|(pair, value)| kerning(pair, *value))?,
        Some(old) => {
            for change in old.kerning.diff(&source.kerning) {
                if let DiffItem::Add(pair, value)
                | DiffItem::Update {
                    new: (pair, value), ..
                } = change
                {
                    kerning(pair, *value)?;
                }
            }
        }
    }
    let mut ids = BTreeSet::new();
    let mut names = BTreeSet::new();
    // Layer libs are not checked for `public.objectLibs`: norad treats it as an ordinary key
    // there.
    for layer in &source.layers {
        let known = old.and_then(|old| old.layer(layer.id));
        if !known.is_some_and(|known| Arc::ptr_eq(&known.lib, &layer.lib)) {
            check_lib_numbers(&layer.lib)
                .map_err(|e| invalid(format!("a number in the lib of layer {}", layer.name), e))?;
        }
        if taken.contains(&layer.id) || !ids.insert(layer.id) {
            return Err(ModelError::DuplicateLayerId(layer.id));
        }
        if !names.insert(&layer.name) {
            return Err(ModelError::DuplicateLayerName {
                source_id: id,
                name: layer.name.clone(),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Axis, AxisLabel, AxisMapping, AxisSubset, Component, Condition, ConditionSet, Contour,
        Dimension, FontInfo, GlyphLayer, Guideline, Identifier, Instance, LibDict, LibValue, Line,
        LocationLabel, Master, Name, OBJECT_LIBS_KEY, ObjectOwner, Point, PointKind, Rule,
        SourceLayer, SubsetValue, Transform, ValueError, VariableFont, keys,
    };

    fn name(s: &str) -> Name {
        Name::new(s).unwrap()
    }

    /// Source 0 with layers 0 (`public.default`) and 1 (`public.background`).
    fn font() -> Font {
        let mut source = Source::new(SourceLayer::new(LayerId(0), name("public.default")));
        source
            .layers
            .push(SourceLayer::new(LayerId(1), name("public.background")));
        Font::new(SourceId(0), source).unwrap()
    }

    fn glyph(glyph_name: &str, layers: &[(u32, GlyphLayer)]) -> Arc<Glyph> {
        let mut glyph = Glyph::new(name(glyph_name));
        for (layer, data) in layers {
            glyph.layers.insert(LayerId(*layer), Arc::new(data.clone()));
        }
        Arc::new(glyph)
    }

    fn square() -> GlyphLayer {
        let points = [(0.0, 0.0), (0.0, 100.0), (100.0, 100.0), (100.0, 0.0)]
            .into_iter()
            .map(|(x, y)| Point::new(x, y, PointKind::Line))
            .collect();
        GlyphLayer {
            width: 500.0,
            codepoints: ['A'].into_iter().collect(),
            contours: vec![Contour::new(points)],
            ..GlyphLayer::default()
        }
    }

    fn component_of(base: &str) -> GlyphLayer {
        GlyphLayer {
            components: vec![Component {
                base: name(base),
                transform: Transform::default(),
                identifier: None,
                lib: None,
            }],
            ..GlyphLayer::default()
        }
    }

    #[test]
    fn a_new_font_defaults_to_the_first_layer_of_its_source() {
        let font = font();
        assert_eq!(font.default_source(), SourceId(0));
        assert_eq!(font.default_layer(), LayerId(0));
        assert_eq!(font.layer_source(LayerId(1)), Some(SourceId(0)));
        assert_eq!(font.layer_source(LayerId(2)), None);
        assert!(font.glyphs().is_empty());
        assert!(font.designspace().is_none());
        assert_eq!(**font.project(), ProjectFiles::default());
        assert_eq!(font.sources().count(), 1);
        assert!(font.source(SourceId(0)).is_some());
        let empty = Source {
            layers: Vec::new(),
            ..Source::new(SourceLayer::new(LayerId(0), name("x")))
        };
        assert_eq!(
            Font::new(SourceId(3), empty),
            Err(ModelError::NoLayers(SourceId(3)))
        );
    }

    #[test]
    fn glyphs_are_checked_on_insert_and_replace() {
        let mut font = font();
        let id = font.insert_glyph(glyph("A", &[(0, square())])).unwrap();
        assert_eq!(font.glyph(id).unwrap().name.as_str(), "A");
        let before = font.clone();

        assert_eq!(
            font.insert_glyph(glyph("B", &[(7, square())])),
            Err(ModelError::LayerNotFound(LayerId(7)))
        );
        let mut open = square();
        open.contours[0].points[2].kind = PointKind::Move;
        assert!(matches!(
            font.insert_glyph(glyph("B", &[(1, open.clone())])),
            Err(ModelError::InvalidContour { contour: 0, .. })
        ));
        assert!(font.replace_glyph(id, glyph("A", &[(0, open)])).is_err());
        assert_eq!(
            font.insert_glyph(glyph("A", &[(0, square())])),
            Err(ModelError::NameInUse(name("A")))
        );
        assert_eq!(
            font.insert_glyph(glyph("B", &[])),
            Err(ModelError::NoGlyphLayers(name("B")))
        );
        assert_eq!(
            font.replace_glyph(id, glyph("A", &[])),
            Err(ModelError::NoGlyphLayers(name("A")))
        );
        let mut reserved = square();
        Arc::make_mut(&mut reserved.lib)
            .insert(OBJECT_LIBS_KEY.into(), LibValue::Dict(LibDict::new()));
        assert!(font.insert_glyph(glyph("B", &[(0, reserved)])).is_err());
        // Failed changes leave the font as it was.
        assert_eq!(font, before);

        let old = font
            .replace_glyph(id, glyph("A.ss01", &[(1, square())]))
            .unwrap();
        assert_eq!(old.name.as_str(), "A");
        assert_eq!(font.glyphs().id_of("A.ss01"), Some(id));
        assert_eq!(font.remove_glyph(id).unwrap().name.as_str(), "A.ss01");
        assert_eq!(font.remove_glyph(id), Err(ModelError::GlyphNotFound(id)));
    }

    #[test]
    fn a_clone_is_an_independent_snapshot() {
        let mut font = font();
        let id = font.insert_glyph(glyph("A", &[(0, square())])).unwrap();
        let snapshot = font.clone();
        let mut edited = (**font.glyph(id).unwrap()).clone();
        Arc::make_mut(edited.layers.get_mut(&LayerId(0)).unwrap()).width = 600.0;
        font.replace_glyph(id, Arc::new(edited)).unwrap();
        assert_eq!(snapshot.glyph(id).unwrap().layers[&LayerId(0)].width, 500.0);
        assert_eq!(font.glyph(id).unwrap().layers[&LayerId(0)].width, 600.0);
        assert_ne!(font, snapshot);
    }

    #[test]
    fn codepoints_are_a_view_on_the_default_layer() {
        let mut font = font();
        let a = font.insert_glyph(glyph("A", &[(0, square())])).unwrap();
        let background_only = font.insert_glyph(glyph("B", &[(1, square())])).unwrap();
        assert_eq!(font.codepoints(a), ['A']);
        assert!(font.codepoints(background_only).is_empty());
        assert!(font.codepoints(GlyphId(99)).is_empty());
        font.set_default_layer(LayerId(1)).unwrap();
        assert_eq!(font.codepoints(background_only), ['A']);
    }

    fn second_source() -> Source {
        Source::new(SourceLayer::new(LayerId(2), name("public.default")))
    }

    #[test]
    fn sources_need_unique_layer_ids_and_names() {
        let mut font = font();
        font.add_source(SourceId(1), second_source()).unwrap();
        assert_eq!(font.layer_source(LayerId(2)), Some(SourceId(1)));
        assert_eq!(
            font.add_source(SourceId(1), second_source()),
            Err(ModelError::SourceExists(SourceId(1)))
        );
        assert_eq!(
            font.add_source(SourceId(2), second_source()),
            Err(ModelError::DuplicateLayerId(LayerId(2)))
        );
        let mut same_name = Source::new(SourceLayer::new(LayerId(3), name("public.default")));
        same_name
            .layers
            .push(SourceLayer::new(LayerId(4), name("public.default")));
        assert_eq!(
            font.add_source(SourceId(2), same_name),
            Err(ModelError::DuplicateLayerName {
                source_id: SourceId(2),
                name: name("public.default")
            })
        );
        let mut twice = Source::new(SourceLayer::new(LayerId(3), name("a")));
        twice.layers.push(SourceLayer::new(LayerId(3), name("b")));
        assert_eq!(
            font.add_source(SourceId(2), twice),
            Err(ModelError::DuplicateLayerId(LayerId(3)))
        );
    }

    #[test]
    fn sources_refuse_reserved_keys() {
        let mut font = font();
        let mut lib_key = second_source();
        Arc::make_mut(&mut lib_key.lib).insert(OBJECT_LIBS_KEY.into(), LibValue::Boolean(true));
        assert!(font.add_source(SourceId(1), lib_key).is_err());

        // norad manages the key only in font and glyph libs; a layer lib (layerinfo.plist)
        // may hold it, and norad loads and saves it verbatim, so the model must accept it.
        let mut layer_key = second_source();
        Arc::make_mut(&mut layer_key.layers[0].lib)
            .insert(OBJECT_LIBS_KEY.into(), LibValue::Boolean(true));
        assert_eq!(font.add_source(SourceId(1), layer_key), Ok(()));
        let mut font = self::font();

        // Font-info guidelines follow the object rules (checked at the source boundary).
        let mut guidelines = second_source();
        let guide = Guideline {
            line: Line::Vertical(10.0),
            name: None,
            color: None,
            identifier: Some(Identifier::new("g1").unwrap()),
            lib: None,
        };
        Arc::make_mut(&mut guidelines.font_info).guidelines = Some(vec![guide.clone(), guide]);
        assert_eq!(
            font.add_source(SourceId(1), guidelines),
            Err(ModelError::DuplicateIdentifier {
                owner: ObjectOwner::FontInfo(SourceId(1)),
                identifier: Identifier::new("g1").unwrap()
            })
        );

        let mut info_key = second_source();
        Arc::make_mut(&mut info_key.font_info)
            .fields
            .insert(keys::GUIDELINES.into(), LibValue::Array(Vec::new()));
        assert_eq!(
            font.add_source(SourceId(1), info_key),
            Err(ModelError::ReservedKey(keys::GUIDELINES.into()))
        );
    }

    #[test]
    fn replacing_a_source_keeps_used_layers() {
        let mut font = font();
        font.insert_glyph(glyph("A", &[(1, square())])).unwrap();
        let original = Arc::clone(font.source(SourceId(0)).unwrap());

        // Dropping layer 1 (used by glyph A) or layer 0 (the default) is refused.
        let mut without_background = (*original).clone();
        without_background.layers.truncate(1);
        let without_background = Arc::new(without_background);
        assert_eq!(
            font.replace_source(SourceId(0), Arc::clone(&without_background)),
            Err(ModelError::LayerInUse(LayerId(1)))
        );
        let mut without_default = (*original).clone();
        without_default.layers.remove(0);
        assert_eq!(
            font.replace_source(SourceId(0), Arc::new(without_default)),
            Err(ModelError::LayerInUse(LayerId(0)))
        );
        assert_eq!(
            font.replace_source(SourceId(5), Arc::clone(&original)),
            Err(ModelError::SourceNotFound(SourceId(5)))
        );

        // Editing kerning keeps the layers: accepted.
        let mut kerned = (*original).clone();
        kerned.kerning.insert((name("A"), name("A")), -5.0);
        let old = font.replace_source(SourceId(0), Arc::new(kerned)).unwrap();
        assert_eq!(old, original);
        assert_eq!(font.source(SourceId(0)).unwrap().kerning.len(), 1);

        // Once nothing uses layer 1, it can go.
        font.remove_glyph(GlyphId(0)).unwrap();
        font.replace_source(SourceId(0), without_background)
            .unwrap();
        assert_eq!(font.layer_source(LayerId(1)), None);
    }

    fn master(source: u32, layer: Option<u32>) -> Master {
        Master {
            name: None,
            familyname: None,
            stylename: None,
            filename: "a.ufo".into(),
            source: SourceId(source),
            layer: layer.map(LayerId),
            localised_family_names: Vec::new(),
            location: Vec::new(),
        }
    }

    #[test]
    fn designspace_masters_point_at_existing_layers() {
        let mut font = font();
        font.add_source(SourceId(1), second_source()).unwrap();
        let ok = Designspace {
            masters: vec![master(0, None), master(0, Some(1)), master(1, Some(2))],
            ..Designspace::default()
        };
        font.set_designspace(Some(ok)).unwrap();
        assert_eq!(font.designspace().unwrap().masters.len(), 3);

        let unknown_source = Designspace {
            masters: vec![master(9, None)],
            ..Designspace::default()
        };
        assert_eq!(
            font.set_designspace(Some(unknown_source)),
            Err(ModelError::SourceNotFound(SourceId(9)))
        );
        let foreign_layer = Designspace {
            masters: vec![master(1, Some(1))],
            ..Designspace::default()
        };
        assert_eq!(
            font.set_designspace(Some(foreign_layer)),
            Err(ModelError::LayerNotFound(LayerId(1)))
        );
        // A master's layer cannot be dropped from its source.
        let mut without_background = (**font.source(SourceId(0)).unwrap()).clone();
        without_background.layers.truncate(1);
        assert_eq!(
            font.replace_source(SourceId(0), Arc::new(without_background)),
            Err(ModelError::LayerInUse(LayerId(1)))
        );
        font.set_designspace(None).unwrap();
        assert!(font.designspace().is_none());
    }

    #[test]
    fn default_layer_must_exist() {
        let mut font = font();
        font.add_source(SourceId(1), second_source()).unwrap();
        assert_eq!(
            font.set_default_layer(LayerId(9)),
            Err(ModelError::LayerNotFound(LayerId(9)))
        );
        font.set_default_layer(LayerId(2)).unwrap();
        assert_eq!(
            (font.default_source(), font.default_layer()),
            (SourceId(1), LayerId(2))
        );
    }

    #[test]
    fn dangling_components_are_warnings_not_errors() {
        let mut font = font();
        font.insert_glyph(glyph("A", &[(0, square())])).unwrap();
        let acute = font
            .insert_glyph(glyph(
                "Aacute",
                &[(0, component_of("A")), (1, component_of("acute"))],
            ))
            .unwrap();
        assert_eq!(
            font.warnings(),
            [Warning::DanglingComponent {
                glyph: acute,
                layer: LayerId(1),
                base: name("acute")
            }]
        );
    }

    #[test]
    fn compact_and_project_files() {
        let mut font = font();
        font.insert_glyph(glyph("A", &[(0, square())])).unwrap();
        let b = font.insert_glyph(glyph("B", &[(0, square())])).unwrap();
        font.remove_glyph(GlyphId(0)).unwrap();
        font.reserve_glyph_slots(4).unwrap();
        assert_eq!(font.glyphs().slot_count(), 4);
        let compact = font.compact();
        assert_eq!(compact.glyphs().id_of("B"), Some(GlyphId(0)));
        assert_eq!(font.glyphs().id_of("B"), Some(b));
        assert_eq!(compact.sources().count(), 1);

        let mut files = BTreeMap::new();
        files.insert("assets/sketch.png".to_owned(), Arc::from(&b"png"[..]));
        font.set_project(ProjectFiles {
            id: Some("7f1c…".into()),
            files,
        });
        assert_eq!(font.project().files.len(), 1);
    }

    /// A multi-call edit through `try_update` lands whole or not at all.
    #[test]
    fn try_update_is_all_or_nothing() {
        let mut font = font();
        let before = font.clone();
        let failed = font.try_update(|f| {
            f.insert_glyph(glyph("A", &[(0, square())]))?;
            f.insert_glyph(glyph("A", &[(0, square())]))
        });
        assert_eq!(failed, Err(ModelError::NameInUse(name("A"))));
        assert_eq!(font, before);

        let ids = font
            .try_update(|f| {
                let a = f.insert_glyph(glyph("A", &[(0, square())]))?;
                let b = f.insert_glyph(glyph("B", &[(1, square())]))?;
                Ok::<_, ModelError>((a, b))
            })
            .unwrap();
        assert_eq!(ids, (GlyphId(0), GlyphId(1)));
        assert_eq!(font.glyphs().len(), 2);
    }

    #[test]
    fn set_glyphs_checks_every_new_glyph() {
        let mut font = font();
        font.insert_glyph(glyph("A", &[(0, square())])).unwrap();
        font.insert_glyph(glyph("B", &[(0, square())])).unwrap();
        let before = font.clone();
        let bad_layer = BTreeMap::from([(GlyphId(0), Some(glyph("A", &[(7, square())])))]);
        assert_eq!(
            font.set_glyphs(&bad_layer),
            Err(ModelError::LayerNotFound(LayerId(7)))
        );
        assert_eq!(font, before);

        let swap = BTreeMap::from([
            (GlyphId(0), Some(glyph("B", &[(0, square())]))),
            (GlyphId(1), Some(glyph("A", &[(1, square())]))),
        ]);
        font.set_glyphs(&swap).unwrap();
        assert_eq!(font.glyphs().id_of("A"), Some(GlyphId(1)));
    }

    /// Libs are shared: editing a cloned layer's lib leaves the original untouched.
    #[test]
    fn layer_libs_are_shared_until_edited() {
        let original = square();
        let mut edited = original.clone();
        assert!(Arc::ptr_eq(&original.lib, &edited.lib));
        Arc::make_mut(&mut edited.lib).insert("com.example".into(), LibValue::Integer(1));
        assert!(original.lib.is_empty());
        assert_eq!(edited.lib.len(), 1);
    }

    fn info(key: &str, value: LibValue) -> Arc<FontInfo> {
        let mut info = FontInfo::default();
        info.fields.insert(key.into(), value);
        Arc::new(info)
    }

    /// Every number of a source is checked when the source comes in, and again when a changed
    /// one replaces it.
    #[test]
    fn sources_hold_finite_numbers_only() {
        let bad = || LibDict::from_iter([("a".to_owned(), LibValue::Real(f64::NAN))]);
        type Put = fn(&mut Source, LibDict);
        let places: [(&str, Put); 4] = [
            ("fontinfo", |s, _| {
                s.font_info = info("ascender", LibValue::Real(f64::INFINITY));
            }),
            ("kerning", |s, _| {
                s.kerning.insert((name("A"), name("B")), f64::NAN);
            }),
            ("lib", |s, lib| s.lib = Arc::new(lib)),
            ("layer lib", |s, lib| s.layers[1].lib = Arc::new(lib)),
        ];
        let mut font = font();
        let before = font.clone();
        for (place, put) in places {
            let mut source = (**font.source(SourceId(0)).unwrap()).clone();
            put(&mut source, bad());
            let refused = |result| match result {
                Err(ModelError::InvalidValue { reason, .. }) => {
                    assert_eq!(reason, ValueError::NotFinite, "{place}");
                }
                _ => panic!("{place}: accepted"),
            };
            refused(Font::new(SourceId(0), source.clone()).map(|_| ()));
            refused(
                font.replace_source(SourceId(0), Arc::new(source))
                    .map(|_| ()),
            );
        }
        assert_eq!(font, before);
    }

    #[test]
    fn designspaces_hold_finite_numbers_only() {
        type Put = fn(&mut Designspace, f64);
        let at = |v| {
            vec![Dimension {
                xvalue: Some(v),
                ..Dimension::default()
            }]
        };
        let places: [Put; 14] = [
            |d, v| d.format = v as f32,
            |d, v| d.axes[0].default = v,
            |d, v| d.axes[0].maximum = Some(v),
            |d, v| d.axes[0].values = Some(vec![0.0, v]),
            |d, v| {
                let point = AxisMapping {
                    input: 0.0,
                    output: v,
                };
                d.axes[0].map = Some(vec![point]);
            },
            |d, v| {
                let conditions = vec![Condition {
                    minimum: Some(v),
                    ..Condition::default()
                }];
                let condition_sets = vec![ConditionSet { conditions }];
                d.rules.rules.push(Rule {
                    condition_sets,
                    ..Rule::default()
                });
            },
            |d, v| d.masters[0].location[0].xvalue = Some(v),
            |d, v| d.axes[0].axis_labels[0].user_value = v,
            |d, v| d.axes[0].axis_labels[0].linked_user_value = Some(v),
            |d, v| d.location_labels[0].location[0].uservalue = Some(v),
            |d, v| d.variable_fonts[0].axis_subsets[0].value = SubsetValue::Discrete(v),
            |d, v| {
                d.variable_fonts[0].axis_subsets[0].value = SubsetValue::Range {
                    minimum: None,
                    default: None,
                    maximum: Some(v),
                };
            },
            |d, v| {
                let lib = [("a".to_owned(), LibValue::Real(v))];
                d.variable_fonts[0].lib = LibDict::from_iter(lib);
            },
            |d, v| {
                let lib = [("a".to_owned(), LibValue::Real(v))];
                d.lib = LibDict::from_iter(lib);
            },
        ];
        let mut font = font();
        let space = Designspace {
            format: 5.0,
            axes: vec![Axis {
                axis_labels: vec![AxisLabel::default()],
                ..Axis::default()
            }],
            location_labels: vec![LocationLabel {
                location: at(400.0),
                ..LocationLabel::default()
            }],
            variable_fonts: vec![VariableFont {
                axis_subsets: vec![AxisSubset::default()],
                ..VariableFont::default()
            }],
            masters: vec![Master {
                location: at(400.0),
                ..master(0, None)
            }],
            instances: vec![Instance {
                location: at(700.0),
                ..Instance::default()
            }],
            ..Designspace::default()
        };
        font.set_designspace(Some(space.clone())).unwrap();
        for (i, put) in places.into_iter().enumerate() {
            for value in [f64::NAN, f64::INFINITY] {
                let mut space = space.clone();
                put(&mut space, value);
                let error = font.set_designspace(Some(space)).unwrap_err();
                assert!(
                    matches!(error, ModelError::InvalidValue { .. }),
                    "{i}: {error}"
                );
            }
        }
        let mut instance = space.clone();
        instance.instances[0].location = at(f64::NAN);
        assert!(font.set_designspace(Some(instance)).is_err());
        assert_eq!(font.designspace().map(|d| &**d), Some(&space));
    }

    /// Texts that XML cannot hold and em sizes that are not above 0 do not stop a file from
    /// opening: each gives one warning that says where it is.
    #[test]
    fn bad_texts_and_em_sizes_are_warnings() {
        let text = || LibValue::String("a\u{1}b\u{2}".into());
        let places = |font: &Font| -> Vec<String> {
            let place = |warning| match warning {
                Warning::ForbiddenCharacter { place, character } => {
                    format!("{place}: {character:?}")
                }
                Warning::UnitsPerEm { place, value } => format!("{place}: {value}"),
                Warning::DanglingComponent { .. } => panic!("no components here"),
            };
            font.warnings().into_iter().map(place).collect()
        };
        for value in [
            LibValue::Integer(0),
            LibValue::Integer(-1),
            LibValue::Real(-0.5),
        ] {
            let mut source = (**font().source(SourceId(0)).unwrap()).clone();
            source.font_info = info("unitsPerEm", value.clone());
            let font = Font::new(SourceId(0), source).unwrap();
            let number = value.as_f64().unwrap();
            assert_eq!(
                places(&font),
                [format!("fontinfo.plist, unitsPerEm: {number}")]
            );
        }

        let mut source = (**font().source(SourceId(0)).unwrap()).clone();
        source.font_info = info("familyName", text());
        source.lib = Arc::new(LibDict::from_iter([(
            "list".to_owned(),
            LibValue::Array(vec![text()]),
        )]));
        source.groups.insert(name("g\u{fffe}"), vec![name("A")]);
        source.features = Arc::from("# \0");
        source.layers[1].lib = Arc::new(LibDict::from_iter([("k\u{ffff}".to_owned(), text())]));
        let mut font = Font::new(SourceId(0), source).unwrap();
        let noted = GlyphLayer {
            note: Some("a\u{b}".into()),
            ..square()
        };
        font.insert_glyph(glyph("A", &[(0, noted), (1, square())]))
            .unwrap();
        assert_eq!(
            places(&font),
            [
                "fontinfo.plist, familyName: '\\u{1}'",
                "lib.plist: '\\u{1}'",
                "the name of a group: '\\u{fffe}'",
                "features.fea: '\\0'",
                "the lib of layer \"public.background\": '\\u{ffff}'",
                "the lib of layer \"public.background\": '\\u{1}'",
                "glyph \"A\", layer \"public.default\", the note: '\\u{b}'",
            ]
        );

        // With several sources, the file is named too.
        let mut second = second_source();
        second.font_info = info("unitsPerEm", LibValue::Integer(0));
        let mut font = self::font();
        font.add_source(SourceId(1), second).unwrap();
        assert_eq!(places(&font), ["SourceId#1, fontinfo.plist, unitsPerEm: 0"]);
        font.set_designspace(Some(Designspace {
            masters: vec![Master {
                filename: "masters/Bold.ufo".into(),
                ..master(1, None)
            }],
            ..Designspace::default()
        }))
        .unwrap();
        assert_eq!(
            places(&font),
            ["masters/Bold.ufo, fontinfo.plist, unitsPerEm: 0"]
        );
    }
}
