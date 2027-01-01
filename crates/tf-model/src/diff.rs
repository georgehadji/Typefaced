//! The entity diff between two fonts (ADR-0010, implementation plan §5.12): what changed
//! from a base font to another one, entity by entity. A sandbox diffs its fork point
//! against its head; incremental saves (Step 12) diff the saved state against the current
//! one.
//!
//! Cost: one pointer compare per glyph slot (equal `Arc`s are skipped), so a 30,000-glyph
//! table costs 30,000 compares; the rest follows the change: `imbl` maps skip the subtrees
//! they share, and only changed glyphs and sources are compared field by field.
//!
//! Not diffed, because no M1 command changes them: a source that only one of the fonts has,
//! the default layer, the `data/` and `images/` stores and the project files.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use imbl::ordmap::DiffItem;

use crate::{Font, Glyph, GlyphId, LayerId, LibDict, Name, Source, SourceId, keys};

/// A font-level entity: with glyphs, the unit of diff and merge.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DataEntity {
    /// One kerning pair of a source: first side, second side.
    KerningPair(SourceId, Name, Name),
    /// One group of a source.
    Group(SourceId, Name),
    /// The `features.fea` text of a source.
    Features(SourceId),
    /// One `fontinfo.plist` key of a source, `guidelines` included.
    FontInfo(SourceId, String),
    /// One `lib.plist` key of a source.
    SourceLib(SourceId, String),
    /// The layer list of a source: names, colours and layer libs.
    Layers(SourceId),
    /// The designspace.
    Designspace,
}

impl DataEntity {
    /// The source the entity belongs to; `None` for the designspace.
    pub fn source(&self) -> Option<SourceId> {
        match self {
            Self::KerningPair(s, ..)
            | Self::Group(s, _)
            | Self::Features(s)
            | Self::FontInfo(s, _)
            | Self::SourceLib(s, _)
            | Self::Layers(s) => Some(*s),
            Self::Designspace => None,
        }
    }
}

/// How an entity differs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Only the other font has it.
    Added,
    /// Only the base has it.
    Removed,
    /// Both have it, with different values.
    Modified,
}

/// How a glyph of the base differs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GlyphChange {
    /// The other font has no glyph at this ID.
    Removed,
    /// `renamed` when the name differs; `layers` are the layers added, removed or edited, so
    /// a save can rewrite one master's `.glif` only.
    Modified {
        renamed: bool,
        layers: BTreeSet<LayerId>,
    },
}

/// What changed from a base font to another one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangeSet {
    /// Glyphs live in the base that the other font changed or removed.
    pub glyphs: BTreeMap<GlyphId, GlyphChange>,
    /// Glyphs live only in the other font, in ID order (the order they were created): their
    /// ID there and their name. Kept apart because two branches can give different new
    /// glyphs the same ID.
    pub created: Vec<(GlyphId, Name)>,
    /// Font data that differs.
    pub data: BTreeMap<DataEntity, Change>,
}

impl ChangeSet {
    /// Whether nothing changed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.glyphs.is_empty() && self.created.is_empty() && self.data.is_empty()
    }
}

/// The changes from `base` to `other`.
#[must_use]
pub fn diff(base: &Font, other: &Font) -> ChangeSet {
    let mut changes = ChangeSet::default();
    diff_glyphs(base, other, &mut changes);
    for (id, a) in base.sources() {
        if let Some(b) = other.source(id)
            && !Arc::ptr_eq(a, b)
        {
            diff_source(id, a, b, &mut changes.data);
        }
    }
    if let Some(change) = option_change(base.designspace(), other.designspace()) {
        changes.data.insert(DataEntity::Designspace, change);
    }
    changes
}

fn diff_glyphs(base: &Font, other: &Font, changes: &mut ChangeSet) {
    let (a, b) = (base.glyphs(), other.glyphs());
    let slots = a.slot_count().max(b.slot_count());
    // The shorter table reads as tombstones past its end.
    let a_slots = a.slots().chain(std::iter::repeat(None)).take(slots);
    let b_slots = b.slots().chain(std::iter::repeat(None)).take(slots);
    for (id, (x, y)) in (0u32..).map(GlyphId).zip(a_slots.zip(b_slots)) {
        match (x, y) {
            (Some(x), Some(y)) => {
                if let Some(change) = glyph_change(x, y) {
                    changes.glyphs.insert(id, change);
                }
            }
            (Some(_), None) => {
                changes.glyphs.insert(id, GlyphChange::Removed);
            }
            (None, Some(y)) => changes.created.push((id, y.name.clone())),
            (None, None) => {}
        }
    }
}

fn glyph_change(a: &Arc<Glyph>, b: &Arc<Glyph>) -> Option<GlyphChange> {
    if Arc::ptr_eq(a, b) {
        return None;
    }
    // Destructured, so a new glyph field must be diffed here.
    let Glyph { name, layers } = &**a;
    let layers: BTreeSet<LayerId> = layers
        .keys()
        .chain(b.layers.keys())
        .filter(|l| !same_arc(layers.get(l), b.layers.get(l)))
        .copied()
        .collect();
    let renamed = *name != b.name;
    (renamed || !layers.is_empty()).then_some(GlyphChange::Modified { renamed, layers })
}

fn same_arc<T: PartialEq>(a: Option<&Arc<T>>, b: Option<&Arc<T>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
        (a, b) => a.is_none() && b.is_none(),
    }
}

fn option_change<T: PartialEq>(a: Option<T>, b: Option<T>) -> Option<Change> {
    match (a, b) {
        (None, Some(_)) => Some(Change::Added),
        (Some(_), None) => Some(Change::Removed),
        (Some(a), Some(b)) if a != b => Some(Change::Modified),
        _ => None,
    }
}

fn diff_source(id: SourceId, a: &Source, b: &Source, data: &mut BTreeMap<DataEntity, Change>) {
    for item in a.kerning.diff(&b.kerning) {
        let ((first, second), change) = item_change(item);
        data.insert(
            DataEntity::KerningPair(id, first.clone(), second.clone()),
            change,
        );
    }
    for item in a.groups.diff(&b.groups) {
        let (name, change) = item_change(item);
        data.insert(DataEntity::Group(id, name.clone()), change);
    }
    if !(Arc::ptr_eq(&a.features, &b.features) || a.features == b.features) {
        data.insert(DataEntity::Features(id), Change::Modified);
    }
    if !Arc::ptr_eq(&a.font_info, &b.font_info) {
        dict_changes(&a.font_info.fields, &b.font_info.fields, |key, change| {
            data.insert(DataEntity::FontInfo(id, key), change);
        });
        let (x, y) = (&a.font_info.guidelines, &b.font_info.guidelines);
        if let Some(change) = option_change(x.as_ref(), y.as_ref()) {
            data.insert(DataEntity::FontInfo(id, keys::GUIDELINES.into()), change);
        }
    }
    if !Arc::ptr_eq(&a.lib, &b.lib) {
        dict_changes(&a.lib, &b.lib, |key, change| {
            data.insert(DataEntity::SourceLib(id, key), change);
        });
    }
    if a.layers != b.layers {
        data.insert(DataEntity::Layers(id), Change::Modified);
    }
}

fn item_change<'a, K, V>(item: DiffItem<'a, 'a, K, V>) -> (&'a K, Change) {
    match item {
        DiffItem::Add(key, _) => (key, Change::Added),
        DiffItem::Update { new: (key, _), .. } => (key, Change::Modified),
        DiffItem::Remove(key, _) => (key, Change::Removed),
    }
}

fn dict_changes(a: &LibDict, b: &LibDict, mut put: impl FnMut(String, Change)) {
    for (key, value) in a {
        match b.get(key) {
            None => put(key.clone(), Change::Removed),
            Some(other) if other != value => put(key.clone(), Change::Modified),
            Some(_) => {}
        }
    }
    for key in b.keys().filter(|key| !a.contains_key(*key)) {
        put(key.clone(), Change::Added);
    }
}

/// Whether `a` and `b` hold the same value of `entity`; lacking it on both sides counts as
/// the same.
pub fn same_data(a: &Font, b: &Font, entity: &DataEntity) -> bool {
    let Some(source) = entity.source() else {
        return a.designspace() == b.designspace();
    };
    let (sa, sb) = match (a.source(source), b.source(source)) {
        (Some(sa), Some(sb)) => (sa, sb),
        (sa, sb) => return sa.is_none() && sb.is_none(),
    };
    match entity {
        DataEntity::KerningPair(_, first, second) => {
            let pair = (first.clone(), second.clone());
            sa.kerning.get(&pair) == sb.kerning.get(&pair)
        }
        DataEntity::Group(_, name) => sa.groups.get(name) == sb.groups.get(name),
        DataEntity::Features(_) => sa.features == sb.features,
        DataEntity::FontInfo(_, key) if key == keys::GUIDELINES => {
            sa.font_info.guidelines == sb.font_info.guidelines
        }
        DataEntity::FontInfo(_, key) => {
            sa.font_info.fields.get(key) == sb.font_info.fields.get(key)
        }
        DataEntity::SourceLib(_, key) => sa.lib.get(key) == sb.lib.get(key),
        DataEntity::Layers(_) => sa.layers == sb.layers,
        DataEntity::Designspace => a.designspace() == b.designspace(),
    }
}

/// Gives `into` the value `from` holds for the source entity `entity` (removing it when
/// `from` lacks it). The designspace is not source data: it does nothing for it.
pub fn take_data(into: &mut Source, from: &Source, entity: &DataEntity) {
    match entity {
        DataEntity::KerningPair(_, first, second) => {
            let pair = (first.clone(), second.clone());
            match from.kerning.get(&pair) {
                Some(value) => into.kerning.insert(pair, *value),
                None => into.kerning.remove(&pair),
            };
        }
        DataEntity::Group(_, name) => {
            match from.groups.get(name) {
                Some(members) => into.groups.insert(name.clone(), members.clone()),
                None => into.groups.remove(name),
            };
        }
        DataEntity::Features(_) => into.features = Arc::clone(&from.features),
        DataEntity::FontInfo(_, key) if key == keys::GUIDELINES => {
            Arc::make_mut(&mut into.font_info).guidelines = from.font_info.guidelines.clone();
        }
        DataEntity::FontInfo(_, key) => {
            take_key(
                &mut Arc::make_mut(&mut into.font_info).fields,
                &from.font_info.fields,
                key,
            );
        }
        DataEntity::SourceLib(_, key) => take_key(Arc::make_mut(&mut into.lib), &from.lib, key),
        DataEntity::Layers(_) => into.layers = from.layers.clone(),
        DataEntity::Designspace => {}
    }
}

fn take_key(into: &mut LibDict, from: &LibDict, key: &str) {
    match from.get(key) {
        // A new key goes last; an existing one keeps its place.
        Some(value) => {
            into.insert(key.to_owned(), value.clone());
        }
        None => {
            into.shift_remove(key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Designspace, GlyphLayer, Guideline, LibValue, Line, Master, SourceLayer, testing};

    fn name(s: &str) -> Name {
        Name::new(s).unwrap()
    }

    /// Source 0 with layers 0 and 1; glyphs `A` (0) and `B` (1) on layer 0.
    fn font() -> Font {
        let mut source = Source::new(SourceLayer::new(LayerId(0), name("public.default")));
        source
            .layers
            .push(SourceLayer::new(LayerId(1), name("public.background")));
        source.kerning.insert((name("A"), name("B")), -10.0);
        source
            .groups
            .insert(name("public.kern1.A"), vec![name("A")]);
        Arc::make_mut(&mut source.lib).insert("com.example".into(), LibValue::Integer(1));
        let mut font = Font::new(SourceId(0), source).unwrap();
        for glyph in ["A", "B"] {
            let mut glyph = Glyph::new(name(glyph));
            glyph.layers.insert(LayerId(0), Arc::default());
            font.insert_glyph(Arc::new(glyph)).unwrap();
        }
        font
    }

    fn edit_source(font: &mut Font, edit: impl FnOnce(&mut Source)) {
        let mut source = (**font.source(SourceId(0)).unwrap()).clone();
        edit(&mut source);
        font.replace_source(SourceId(0), Arc::new(source)).unwrap();
    }

    fn edit_glyph(font: &mut Font, id: u32, edit: impl FnOnce(&mut Glyph)) {
        let mut glyph = (**font.glyph(GlyphId(id)).unwrap()).clone();
        edit(&mut glyph);
        font.replace_glyph(GlyphId(id), Arc::new(glyph)).unwrap();
    }

    #[test]
    fn a_font_and_its_clone_have_no_changes() {
        let base = font();
        assert!(diff(&base, &base.clone()).is_empty());
        assert_eq!(diff(&base, &base), ChangeSet::default());
    }

    #[test]
    fn glyphs_are_modified_removed_or_created() {
        let base = font();
        let mut other = base.clone();
        edit_glyph(&mut other, 0, |g| {
            g.name = name("A.alt");
            g.layers.insert(
                LayerId(1),
                Arc::new(GlyphLayer {
                    width: 5.0,
                    ..GlyphLayer::default()
                }),
            );
        });
        other.remove_glyph(GlyphId(1)).unwrap();
        let mut c = Glyph::new(name("C"));
        c.layers.insert(LayerId(0), Arc::default());
        other.insert_glyph(Arc::new(c)).unwrap();

        let changes = diff(&base, &other);

        assert_eq!(
            changes.glyphs,
            BTreeMap::from([
                (
                    GlyphId(0),
                    GlyphChange::Modified {
                        renamed: true,
                        layers: BTreeSet::from([LayerId(1)])
                    }
                ),
                (GlyphId(1), GlyphChange::Removed),
            ])
        );
        assert_eq!(changes.created, [(GlyphId(2), name("C"))]);
        assert!(changes.data.is_empty());
        // The other way round, the created glyph does not exist.
        let back = diff(&other, &base);
        assert_eq!(back.glyphs[&GlyphId(2)], GlyphChange::Removed);
        assert_eq!(back.created, [(GlyphId(1), name("B"))]);
    }

    #[test]
    fn an_equal_but_rebuilt_glyph_is_unchanged() {
        let base = font();
        let mut other = base.clone();
        edit_glyph(&mut other, 0, |g| {
            g.layers.insert(LayerId(0), Arc::default());
        });
        assert!(diff(&base, &other).is_empty());
    }

    #[test]
    fn font_data_is_diffed_per_entity() {
        let base = font();
        let mut other = base.clone();
        edit_source(&mut other, |s| {
            s.kerning.insert((name("A"), name("B")), -20.0);
            s.kerning.insert((name("B"), name("A")), 5.0);
            s.groups.remove(&name("public.kern1.A"));
            s.groups.insert(name("public.kern2.B"), vec![name("B")]);
            s.features = Arc::from("feature liga {} liga;");
            let info = Arc::make_mut(&mut s.font_info);
            info.fields
                .insert(keys::FAMILY_NAME.into(), LibValue::String("New".into()));
            info.guidelines = Some(vec![Guideline {
                line: Line::Vertical(1.0),
                name: None,
                color: None,
                identifier: None,
                lib: None,
            }]);
            let lib = Arc::make_mut(&mut s.lib);
            lib.shift_remove("com.example");
            lib.insert("com.other".into(), LibValue::Boolean(true));
            s.layers.push(SourceLayer::new(LayerId(2), name("extra")));
        });
        let k = |a: &str, b: &str| DataEntity::KerningPair(SourceId(0), name(a), name(b));
        let s = SourceId(0);

        let changes = diff(&base, &other);

        assert_eq!(
            changes.data,
            BTreeMap::from([
                (k("A", "B"), Change::Modified),
                (k("B", "A"), Change::Added),
                (
                    DataEntity::Group(s, name("public.kern1.A")),
                    Change::Removed
                ),
                (DataEntity::Group(s, name("public.kern2.B")), Change::Added),
                (DataEntity::Features(s), Change::Modified),
                (DataEntity::FontInfo(s, "familyName".into()), Change::Added),
                (DataEntity::FontInfo(s, "guidelines".into()), Change::Added),
                (
                    DataEntity::SourceLib(s, "com.example".into()),
                    Change::Removed
                ),
                (DataEntity::SourceLib(s, "com.other".into()), Change::Added),
                (DataEntity::Layers(s), Change::Modified),
            ])
        );
        for entity in changes.data.keys() {
            assert!(!same_data(&base, &other, entity), "{entity:?}");
            assert_eq!(entity.source(), Some(s));
        }
        assert!(same_data(&base, &other, &k("X", "Y")));
        // A source only one side has: the same only when both lack it.
        assert!(same_data(&base, &other, &DataEntity::Features(SourceId(9))));
    }

    #[test]
    fn the_designspace_is_one_entity() {
        let mut base = font();
        let mut other = base.clone();
        let master = Master {
            name: None,
            familyname: None,
            stylename: None,
            filename: "a.ufo".into(),
            source: SourceId(0),
            layer: None,
            localised_family_names: Vec::new(),
            location: Vec::new(),
        };
        let designspace = Designspace {
            masters: vec![master],
            ..Designspace::default()
        };
        other.set_designspace(Some(designspace.clone())).unwrap();
        let d = DataEntity::Designspace;
        assert_eq!(
            diff(&base, &other).data,
            BTreeMap::from([(d.clone(), Change::Added)])
        );
        assert_eq!(diff(&other, &base).data[&d], Change::Removed);
        assert!(!same_data(&base, &other, &d));
        assert_eq!(d.source(), None);
        base.set_designspace(Some(Designspace {
            format: 5.0,
            ..designspace
        }))
        .unwrap();
        assert_eq!(diff(&base, &other).data[&d], Change::Modified);
    }

    /// `take_data` copies each entity of a diff: taking every changed entity makes the
    /// sources equal, both ways.
    #[test]
    fn taking_every_changed_entity_gives_the_other_source() {
        let base = font();
        let mut other = base.clone();
        edit_source(&mut other, |s| {
            s.kerning.remove(&(name("A"), name("B")));
            s.kerning.insert((name("B"), name("B")), 3.0);
            s.groups
                .insert(name("public.kern1.A"), vec![name("A"), name("B")]);
            s.features = Arc::from("x");
            let info = Arc::make_mut(&mut s.font_info);
            info.fields
                .insert(keys::UNITS_PER_EM.into(), LibValue::Integer(1000));
            info.guidelines = Some(Vec::new());
            Arc::make_mut(&mut s.lib).insert("com.example".into(), LibValue::Integer(2));
            s.layers.truncate(1);
        });
        let from = other.source(SourceId(0)).unwrap();
        let original = base.source(SourceId(0)).unwrap();
        let mut into = (**original).clone();
        for entity in diff(&base, &other).data.keys() {
            take_data(&mut into, from, entity);
        }
        take_data(&mut into, from, &DataEntity::Designspace);
        assert_eq!(&into, &**from);

        let mut back = (**from).clone();
        for entity in diff(&other, &base).data.keys() {
            take_data(&mut back, original, entity);
        }
        assert_eq!(&back, &**original);
    }

    proptest::proptest! {
        /// A generated font has no changes against itself, and a removed glyph shows up.
        #[test]
        fn generated_fonts_diff_cleanly(font in testing::font()) {
            proptest::prop_assert!(diff(&font, &font.clone()).is_empty());
            let mut other = font.clone();
            if let Some((id, _)) = font.glyphs().iter().next() {
                other.remove_glyph(id).unwrap();
                let changes = diff(&font, &other);
                proptest::prop_assert_eq!(
                    changes.glyphs,
                    BTreeMap::from([(id, GlyphChange::Removed)])
                );
            }
        }
    }
}
