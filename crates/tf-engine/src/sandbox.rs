//! The three-way merge of a sandbox into its document (ADR-0010, implementation plan
//! §5.12), and the mapping of sandbox entities to their DTOs. [`Document`](crate::Document)
//! holds the sandboxes and calls this file; everything here is pure.
//!
//! The merge works entity by entity: *base* is the state at the fork, *ours* the document
//! now, *theirs* the sandbox head. For each selected entity that theirs changed:
//! - ours did not change it: take theirs;
//! - ours changed it to the same value: nothing to do;
//! - ours changed it to another value: a conflict (`bothChanged`), unless the selection
//!   takes theirs.
//!
//! New glyphs are keyed by name. Each gets the next free ID of the document, in the order
//! the sandbox created them (so replaying the journal gives the same IDs); one whose name
//! the document uses is a conflict (`nameInUse`), as is a renamed glyph whose new name is
//! taken.
//!
//! Then the merged font is checked for references that only the merge broke: a component,
//! group member or kerning side that resolved on its own side (theirs for what the merge
//! took, ours for the rest) but does not in the result. When the sandbox's entity holds it,
//! that entity is left out; when the document's entity holds it, the sandbox change that
//! removed or renamed the target is left out (`danglingReference`). An entity neither side
//! changed is the sandbox's too, so a reference it loses is one the sandbox itself left
//! dangling (`glyph.delete` keeps kerning and groups that name the glyph): not a conflict.
//! Leaving one out can break another reference, so the check repeats until nothing breaks;
//! each round leaves at least one entity out, so it ends.
//!
//! Cost: two diffs, then per round one copy of the document's font (a few pointers) and work
//! in the size of the change. A round leaves one refused entity out, so `k` refused glyphs
//! cost `k` rounds; refusals are rare.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use tf_commands::command::{
    GlyphId as WireGlyphId, LayerId as WireLayerId, SourceId as WireSourceId,
};
use tf_commands::patch::FontEntity;
use tf_commands::sandbox::{self as dto, ConflictReason, Entity};
use tf_commands::{CommandError, ErrorCode};
use tf_model::diff::{self, ChangeSet, DataEntity, GlyphChange};
use tf_model::{Font, Glyph, GlyphId, ModelError, Name, SourceId};

use crate::document::DocState;
use crate::map;
use crate::reduce::Touched;

/// One unit of a merge, in model terms.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Pick {
    Glyph(GlyphId),
    NewGlyph(Name),
    Data(DataEntity),
}

/// The picks a merge takes from the sandbox.
#[derive(Default)]
struct Plan {
    glyphs: BTreeSet<GlyphId>,
    /// In creation order.
    created: Vec<Name>,
    data: BTreeSet<DataEntity>,
}

impl Plan {
    fn insert(&mut self, pick: Pick) {
        match pick {
            Pick::Glyph(id) => {
                self.glyphs.insert(id);
            }
            Pick::NewGlyph(name) => self.created.push(name),
            Pick::Data(entity) => {
                self.data.insert(entity);
            }
        }
    }

    /// Leaves `pick` out; `false` when it was not in.
    fn remove(&mut self, pick: &Pick) -> bool {
        match pick {
            Pick::Glyph(id) => self.glyphs.remove(id),
            Pick::NewGlyph(name) => {
                let before = self.created.len();
                self.created.retain(|n| n != name);
                self.created.len() < before
            }
            Pick::Data(entity) => self.data.remove(entity),
        }
    }
}

/// A merged font, before the document records it.
pub(crate) struct Merged {
    pub font: Font,
    /// Empty when nothing was merged.
    pub touched: BTreeSet<Touched>,
    pub report: dto::MergeReport,
}

/// A pick the merge left out, and why.
type Rejected = (Pick, ConflictReason);

/// Merges the changes `selection` names from `theirs` (forked at `base`) into `ours`.
pub(crate) fn merge(
    base: &Font,
    ours: &DocState,
    theirs: &Font,
    selection: &dto::ChangeSelection,
) -> Result<Merged, CommandError> {
    let changes = diff::diff(base, theirs);
    let ours_changes = diff::diff(base, &ours.font);
    let take: BTreeSet<Pick> = selected(&changes, Some(&selection.take_theirs))?
        .into_iter()
        .collect();
    let mut conflicts: Vec<Rejected> = Vec::new();
    let mut plan = Plan::default();
    for pick in selected(&changes, selection.entities.as_deref())? {
        let ours_changed = match &pick {
            Pick::Glyph(id) => ours_changes.glyphs.contains_key(id),
            // A new glyph that clashes with the document's is found when it is added.
            Pick::NewGlyph(_) => false,
            Pick::Data(entity) => ours_changes.data.contains_key(entity),
        };
        if !ours_changed || take.contains(&pick) {
            plan.insert(pick);
        } else if !same(&ours.font, theirs, &pick) {
            conflicts.push((pick, ConflictReason::BothChanged));
        }
    }
    loop {
        let rejected: Vec<Rejected> = match build(ours, theirs, &plan) {
            Err(rejected) => vec![rejected],
            Ok((font, created)) => {
                let edits = [&ours_changes, &changes];
                let broken = dangling(&ours.font, theirs, &font, &plan, edits);
                if broken.is_empty() {
                    return Ok(finish(font, &created, &plan, conflicts));
                }
                broken
                    .into_iter()
                    .map(|(pick, name)| {
                        let name = name.to_string();
                        (pick, ConflictReason::DanglingReference { name })
                    })
                    .collect()
            }
        };
        for (pick, reason) in rejected {
            // Each round must leave something out, or the loop would not end.
            if !plan.remove(&pick) {
                return Err(CommandError::new(
                    ErrorCode::InvalidField,
                    format!("cannot merge {}: {reason:?}", describe(&pick)),
                ));
            }
            conflicts.push((pick, reason));
        }
    }
}

/// A pick in words, for error messages.
fn describe(pick: &Pick) -> String {
    match pick {
        Pick::Glyph(id) => format!("glyph {}", id.0),
        Pick::NewGlyph(name) => format!("new glyph {name}"),
        Pick::Data(DataEntity::KerningPair(s, first, second)) => {
            format!("kerning pair ({first}, {second}) of source {}", s.0)
        }
        Pick::Data(DataEntity::Group(s, name)) => format!("group {name} of source {}", s.0),
        Pick::Data(DataEntity::Features(s)) => format!("the features of source {}", s.0),
        Pick::Data(DataEntity::FontInfo(s, key)) => format!("fontinfo key {key} of source {}", s.0),
        Pick::Data(DataEntity::SourceLib(s, key)) => format!("lib key {key} of source {}", s.0),
        Pick::Data(DataEntity::Layers(s)) => format!("the layers of source {}", s.0),
        Pick::Data(DataEntity::Designspace) => "the designspace".to_owned(),
    }
}

/// Whether `a` and `b` hold the same value of `pick` (a new glyph by its name).
fn same(a: &Font, b: &Font, pick: &Pick) -> bool {
    let by_name = |font: &Font, name: &Name| {
        font.glyphs()
            .id_of(name)
            .and_then(|id| font.glyph(id))
            .cloned()
    };
    match pick {
        Pick::Glyph(id) => a.glyph(*id) == b.glyph(*id),
        Pick::NewGlyph(name) => by_name(a, name) == by_name(b, name),
        Pick::Data(entity) => diff::same_data(a, b, entity),
    }
}

/// The selected picks among `changes`, in change-set order (new glyphs in creation order).
/// `None` selects every change; naming an entity that did not change is an error
/// (`E_INVALID_FIELD`).
fn selected(changes: &ChangeSet, entities: Option<&[Entity]>) -> Result<Vec<Pick>, CommandError> {
    let all: Vec<Pick> = changes
        .glyphs
        .keys()
        .map(|&id| Pick::Glyph(id))
        .chain(
            changes
                .created
                .iter()
                .map(|(_, n)| Pick::NewGlyph(n.clone())),
        )
        .chain(changes.data.keys().map(|e| Pick::Data(e.clone())))
        .collect();
    let Some(entities) = entities else {
        return Ok(all);
    };
    let wanted: BTreeSet<Pick> = entities.iter().map(pick).collect::<Result<_, _>>()?;
    let known: BTreeSet<&Pick> = all.iter().collect();
    if let Some(missing) = wanted.iter().find(|p| !known.contains(p)) {
        return Err(CommandError::new(
            ErrorCode::InvalidField,
            format!("{} is not a change of the sandbox", describe(missing)),
        ));
    }
    Ok(all.into_iter().filter(|p| wanted.contains(p)).collect())
}

/// `ours` with the picks of `plan` taken from `theirs`, and the new glyphs with their IDs;
/// or the first pick the font refused.
fn build(
    ours: &DocState,
    theirs: &Font,
    plan: &Plan,
) -> Result<(Font, Vec<(Name, GlyphId)>), Rejected> {
    let mut font = ours.font.clone();
    take_data(&mut font, theirs, plan)?;
    if let Some(first) = plan
        .glyphs
        .first()
        .map(|&id| Pick::Glyph(id))
        .or_else(|| plan.created.first().map(|n| Pick::NewGlyph(n.clone())))
    {
        // A glyph ID handed out once is never handed out again (`DocState::glyph_slots`).
        font.reserve_glyph_slots(ours.glyph_slots)
            .map_err(|e| (first, invalid(&e)))?;
        let glyphs: BTreeMap<GlyphId, Option<Arc<Glyph>>> = plan
            .glyphs
            .iter()
            .map(|&id| (id, theirs.glyph(id).cloned()))
            .collect();
        font.set_glyphs(&glyphs)
            .map_err(|error| refused_glyph(&glyphs, &error))?;
    }
    let mut created = Vec::new();
    for name in &plan.created {
        let pick = || Pick::NewGlyph(name.clone());
        if font.glyphs().id_of(name).is_some() {
            return Err((pick(), ConflictReason::NameInUse));
        }
        let glyph = theirs
            .glyphs()
            .id_of(name)
            .and_then(|id| theirs.glyph(id))
            .ok_or_else(|| (pick(), invalid(&ModelError::NameInUse(name.clone()))))?;
        let id = font
            .insert_glyph(Arc::clone(glyph))
            .map_err(|e| (pick(), invalid(&e)))?;
        created.push((name.clone(), id));
    }
    Ok((font, created))
}

/// The glyph a failed [`Font::set_glyphs`] blames. Another failure blames the first glyph,
/// so the merge still moves on.
fn refused_glyph(glyphs: &BTreeMap<GlyphId, Option<Arc<Glyph>>>, error: &ModelError) -> Rejected {
    let blamed = |(id, glyph): &(&GlyphId, &Option<Arc<Glyph>>)| match error {
        ModelError::NameInUse(name) => glyph.as_ref().is_some_and(|g| g.name == *name),
        ModelError::LayerNotFound(layer) => {
            glyph.as_ref().is_some_and(|g| g.layers.contains_key(layer))
        }
        ModelError::GlyphNotFound(missing) => *id == missing,
        _ => false,
    };
    let id = glyphs
        .iter()
        .find(blamed)
        .or_else(|| glyphs.iter().next())
        .map_or(GlyphId(u32::MAX), |(id, _)| *id);
    let reason = match error {
        ModelError::NameInUse(_) => ConflictReason::NameInUse,
        _ => invalid(error),
    };
    (Pick::Glyph(id), reason)
}

/// Takes the font data of `plan` from `theirs`: all of a source in one edit, then each
/// layer list and the designspace on their own, since only they can be refused.
fn take_data(font: &mut Font, theirs: &Font, plan: &Plan) -> Result<(), Rejected> {
    let mut by_source: BTreeMap<SourceId, Vec<&DataEntity>> = BTreeMap::new();
    let mut alone = Vec::new();
    for entity in &plan.data {
        match (entity, entity.source()) {
            (DataEntity::Layers(_), _) | (_, None) => alone.push(entity),
            (_, Some(source)) => by_source.entry(source).or_default().push(entity),
        }
    }
    for (source, entities) in by_source {
        edit_source(font, theirs, source, &entities)?;
    }
    for entity in alone {
        match entity.source() {
            Some(source) => edit_source(font, theirs, source, &[entity])?,
            None => font
                .set_designspace(theirs.designspace().map(|d| (**d).clone()))
                .map_err(|e| (Pick::Data(entity.clone()), invalid(&e)))?,
        }
    }
    Ok(())
}

fn edit_source(
    font: &mut Font,
    theirs: &Font,
    source: SourceId,
    entities: &[&DataEntity],
) -> Result<(), Rejected> {
    let blame = || {
        let first = entities
            .first()
            .map_or(DataEntity::Designspace, |e| (*e).clone());
        Pick::Data(first)
    };
    let (Some(from), Some(into)) = (theirs.source(source), font.source(source)) else {
        return Err((blame(), invalid(&ModelError::SourceNotFound(source))));
    };
    let mut edited = (**into).clone();
    for entity in entities {
        diff::take_data(&mut edited, from, entity);
    }
    font.replace_source(source, Arc::new(edited))
        .map_err(|e| (blame(), invalid(&e)))?;
    Ok(())
}

fn invalid(error: &ModelError) -> ConflictReason {
    let CommandError { code, message } = map::model_error(error.clone());
    ConflictReason::Invalid { code, message }
}

fn bases(glyph: &Glyph) -> impl Iterator<Item = &Name> {
    glyph
        .layers
        .values()
        .flat_map(|layer| layer.components.iter().map(|c| &c.base))
}

fn has_glyph(font: &Font, name: &Name) -> bool {
    font.glyphs().id_of(name).is_some()
}

/// A kerning side names a glyph or a group of its source.
fn has_side(font: &Font, source: SourceId, name: &Name) -> bool {
    has_glyph(font, name)
        || font
            .source(source)
            .is_some_and(|s| s.groups.contains_key(name))
}

/// The references `merged` breaks, each with the pick to leave out and the name it misses.
/// `edits` are the changes of ours and of theirs since the fork.
fn dangling(
    ours: &Font,
    theirs: &Font,
    merged: &Font,
    plan: &Plan,
    edits: [&ChangeSet; 2],
) -> BTreeMap<Pick, Name> {
    let mut broken = BTreeMap::new();
    taken_refs(theirs, merged, plan, &mut broken);
    kept_refs(ours, merged, plan, edits, &mut broken);
    broken
}

fn flag(broken: &mut BTreeMap<Pick, Name>, pick: Pick, name: &Name) {
    broken.entry(pick).or_insert_with(|| name.clone());
}

/// What the merge took: a reference that resolved in the sandbox must still resolve.
fn taken_refs(theirs: &Font, merged: &Font, plan: &Plan, broken: &mut BTreeMap<Pick, Name>) {
    let mut taken_glyph = |pick: Pick, glyph: &Glyph| {
        for base in bases(glyph) {
            if !has_glyph(merged, base) && has_glyph(theirs, base) {
                flag(broken, pick.clone(), base);
            }
        }
    };
    for &id in &plan.glyphs {
        if let Some(glyph) = theirs.glyph(id) {
            taken_glyph(Pick::Glyph(id), glyph);
        }
    }
    for name in &plan.created {
        if let Some(glyph) = theirs.glyphs().id_of(name).and_then(|id| theirs.glyph(id)) {
            taken_glyph(Pick::NewGlyph(name.clone()), glyph);
        }
    }
    for entity in &plan.data {
        match entity {
            DataEntity::KerningPair(s, first, second) => {
                let pair = (first.clone(), second.clone());
                if theirs
                    .source(*s)
                    .is_some_and(|src| src.kerning.contains_key(&pair))
                {
                    for side in [first, second] {
                        if !has_side(merged, *s, side) && has_side(theirs, *s, side) {
                            flag(broken, Pick::Data(entity.clone()), side);
                        }
                    }
                }
            }
            DataEntity::Group(s, group) => {
                let members = theirs.source(*s).and_then(|src| src.groups.get(group));
                for member in members.into_iter().flatten() {
                    if !has_glyph(merged, member) && has_glyph(theirs, member) {
                        flag(broken, Pick::Data(entity.clone()), member);
                    }
                }
            }
            _ => {}
        }
    }
}

/// What the document kept: a reference to a glyph or group that the merge removed or
/// renamed. Only an entity one side changed can hold one: an entity neither side changed
/// is the sandbox's too, so a reference it lost is one the sandbox left dangling itself. So
/// the referrers looked at are the changed entities, not the whole font.
fn kept_refs(
    ours: &Font,
    merged: &Font,
    plan: &Plan,
    [ours_edits, theirs_edits]: [&ChangeSet; 2],
    broken: &mut BTreeMap<Pick, Name>,
) {
    let mut gone: BTreeMap<&Name, Pick> = BTreeMap::new();
    for &id in &plan.glyphs {
        if let Some(old) = ours.glyph(id)
            && !has_glyph(merged, &old.name)
        {
            gone.insert(&old.name, Pick::Glyph(id));
        }
    }
    let mut gone_groups: BTreeMap<(SourceId, &Name), Pick> = BTreeMap::new();
    for entity in &plan.data {
        if let DataEntity::Group(s, group) = entity
            && ours
                .source(*s)
                .is_some_and(|src| src.groups.contains_key(group))
            && !merged
                .source(*s)
                .is_some_and(|src| src.groups.contains_key(group))
        {
            gone_groups.insert((*s, group), Pick::Data(entity.clone()));
        }
    }
    if gone.is_empty() && gone_groups.is_empty() {
        return;
    }
    let glyphs: BTreeSet<GlyphId> = ours_edits
        .glyphs
        .keys()
        .copied()
        .chain(ours_edits.created.iter().map(|(id, _)| *id))
        .chain(theirs_edits.glyphs.keys().copied())
        .filter(|id| !plan.glyphs.contains(id))
        .collect();
    for glyph in glyphs.into_iter().filter_map(|id| merged.glyph(id)) {
        for base in bases(glyph) {
            if let Some(pick) = gone.get(base) {
                flag(broken, pick.clone(), base);
            }
        }
    }
    let data = ours_edits.data.keys().chain(theirs_edits.data.keys());
    for entity in data.filter(|e| !plan.data.contains(*e)) {
        match entity {
            DataEntity::KerningPair(s, first, second) => {
                let pair = (first.clone(), second.clone());
                if !merged
                    .source(*s)
                    .is_some_and(|src| src.kerning.contains_key(&pair))
                {
                    continue;
                }
                for side in [first, second] {
                    if has_side(merged, *s, side) {
                        continue;
                    }
                    if let Some(pick) = gone.get(side).or_else(|| gone_groups.get(&(*s, side))) {
                        flag(broken, pick.clone(), side);
                    }
                }
            }
            DataEntity::Group(s, group) => {
                let members = merged.source(*s).and_then(|src| src.groups.get(group));
                for member in members.into_iter().flatten() {
                    if let Some(pick) = gone.get(member) {
                        flag(broken, pick.clone(), member);
                    }
                }
            }
            _ => {}
        }
    }
}

fn finish(
    font: Font,
    created: &[(Name, GlyphId)],
    plan: &Plan,
    conflicts: Vec<Rejected>,
) -> Merged {
    let touched = plan
        .glyphs
        .iter()
        .map(|&id| Touched::Glyph(id))
        .chain(created.iter().map(|(_, id)| Touched::Glyph(*id)))
        .chain(plan.data.iter().map(touched))
        .collect();
    let report = dto::MergeReport {
        conflicts: conflicts
            .into_iter()
            .map(|(pick, reason)| dto::Conflict {
                entity: entity(&pick),
                reason,
            })
            .collect(),
        created: created
            .iter()
            .map(|(name, id)| dto::CreatedGlyph {
                name: name.to_string(),
                glyph: WireGlyphId(id.0),
            })
            .collect(),
    };
    Merged {
        font,
        touched,
        report,
    }
}

fn touched(entity: &DataEntity) -> Touched {
    match entity {
        DataEntity::KerningPair(s, first, second) => {
            Touched::KerningPair(*s, first.clone(), second.clone())
        }
        DataEntity::Group(s, name) => Touched::Group(*s, name.clone()),
        DataEntity::Features(s) => Touched::Features(*s),
        DataEntity::FontInfo(s, key) => Touched::FontInfo(*s, key.clone()),
        DataEntity::SourceLib(s, key) => Touched::SourceLib(*s, key.clone()),
        DataEntity::Layers(s) => Touched::Layers(*s),
        DataEntity::Designspace => Touched::Designspace,
    }
}

fn pick(entity: &Entity) -> Result<Pick, CommandError> {
    Ok(match entity {
        Entity::Glyph { glyph } => Pick::Glyph(map::glyph_id(*glyph)),
        Entity::NewGlyph { name } => Pick::NewGlyph(map::known_name(name)?),
        Entity::FontData { source, entity } => {
            let s = SourceId(source.0);
            Pick::Data(match entity {
                FontEntity::Info { key } => DataEntity::FontInfo(s, key.clone()),
                FontEntity::KerningPair { left, right } => {
                    DataEntity::KerningPair(s, map::known_name(left)?, map::known_name(right)?)
                }
                FontEntity::Group { name } => DataEntity::Group(s, map::known_name(name)?),
                FontEntity::Features => DataEntity::Features(s),
                FontEntity::Lib { key } => DataEntity::SourceLib(s, key.clone()),
                FontEntity::Layers => DataEntity::Layers(s),
            })
        }
        Entity::Designspace => Pick::Data(DataEntity::Designspace),
    })
}

fn entity(pick: &Pick) -> Entity {
    match pick {
        Pick::Glyph(id) => Entity::Glyph {
            glyph: WireGlyphId(id.0),
        },
        Pick::NewGlyph(name) => Entity::NewGlyph {
            name: name.to_string(),
        },
        Pick::Data(entity) => data_entity(entity),
    }
}

fn data_entity(entity: &DataEntity) -> Entity {
    let (source, entity) = match entity {
        DataEntity::KerningPair(s, first, second) => (
            s,
            FontEntity::KerningPair {
                left: first.to_string(),
                right: second.to_string(),
            },
        ),
        DataEntity::Group(s, name) => (
            s,
            FontEntity::Group {
                name: name.to_string(),
            },
        ),
        DataEntity::Features(s) => (s, FontEntity::Features),
        DataEntity::FontInfo(s, key) => (s, FontEntity::Info { key: key.clone() }),
        DataEntity::SourceLib(s, key) => (s, FontEntity::Lib { key: key.clone() }),
        DataEntity::Layers(s) => (s, FontEntity::Layers),
        DataEntity::Designspace => return Entity::Designspace,
    };
    Entity::FontData {
        source: WireSourceId(source.0),
        entity,
    }
}

/// The DTO of a model change set.
pub(crate) fn change_set(changes: &ChangeSet) -> dto::ChangeSet {
    let change = |entity, change, renamed, layers| dto::EntityChange {
        entity,
        change,
        renamed,
        layers,
    };
    let glyphs = changes.glyphs.iter().map(|(&id, glyph)| {
        let entity = entity(&Pick::Glyph(id));
        match glyph {
            GlyphChange::Removed => change(entity, dto::Change::Removed, false, Vec::new()),
            GlyphChange::Modified { renamed, layers } => change(
                entity,
                dto::Change::Modified,
                *renamed,
                layers.iter().map(|l| WireLayerId(l.0)).collect(),
            ),
        }
    });
    let created = changes.created.iter().map(|(_, name)| {
        let entity = entity(&Pick::NewGlyph(name.clone()));
        change(entity, dto::Change::Added, false, Vec::new())
    });
    let data = changes.data.iter().map(|(e, kind)| {
        let kind = match kind {
            diff::Change::Added => dto::Change::Added,
            diff::Change::Removed => dto::Change::Removed,
            diff::Change::Modified => dto::Change::Modified,
        };
        change(data_entity(e), kind, false, Vec::new())
    });
    dto::ChangeSet {
        changes: glyphs.chain(created).chain(data).collect(),
    }
}

#[cfg(test)]
mod tests {
    use tf_commands::Command;
    use tf_commands::command::{
        DocUndo, GlyphAddComponent, GlyphCreate, GlyphDelete, GlyphId as G, GlyphRename,
        GlyphSetWidth, KerningPair, KerningSetPairs, LayerId as L, SourceId as S, Transform,
    };
    use tf_commands::query::{QueryDiff, SandboxId};
    use tf_commands::sandbox::{
        Change, ChangeSelection, Conflict, CreatedGlyph, EntityChange, MergeReport,
    };
    use tf_model::{Designspace, LayerId, Master, SourceLayer};

    use super::*;
    use crate::reduce::fixture::{self, name};
    use crate::{Document, ExecCtx, Origin, Revision, query};

    fn user() -> ExecCtx {
        ExecCtx::new(Origin::User, 0)
    }

    fn in_box(id: SandboxId) -> ExecCtx {
        ExecCtx {
            sandbox: Some(id),
            ..ExecCtx::new(Origin::Ai { session: 1 }, 0)
        }
    }

    fn width(glyph: u32, width: f64) -> Command {
        Command::GlyphSetWidth(GlyphSetWidth {
            id: G(glyph),
            layer: L(0),
            width,
        })
    }

    fn rename(glyph: u32, to: &str) -> Command {
        Command::GlyphRename(GlyphRename {
            id: G(glyph),
            name: to.into(),
        })
    }

    fn create(glyph: &str) -> Command {
        Command::GlyphCreate(GlyphCreate {
            name: glyph.into(),
            codepoints: vec![],
            width: 0.0,
        })
    }

    fn delete(glyph: u32) -> Command {
        Command::GlyphDelete(GlyphDelete {
            ids: vec![G(glyph)],
        })
    }

    fn kern(left: &str, right: &str) -> Command {
        Command::KerningSetPairs(KerningSetPairs {
            source: None,
            pairs: vec![KerningPair {
                left: left.into(),
                right: right.into(),
                value: -5.0,
            }],
        })
    }

    fn add_component(glyph: u32, base: &str) -> Command {
        Command::GlyphAddComponent(GlyphAddComponent {
            id: G(glyph),
            layer: L(0),
            base: base.into(),
            transform: Transform {
                xx: 1.0,
                xy: 0.0,
                yx: 0.0,
                yy: 1.0,
                dx: 0.0,
                dy: 0.0,
            },
        })
    }

    fn glyph(id: u32) -> Entity {
        Entity::Glyph { glyph: G(id) }
    }

    fn new_glyph(glyph: &str) -> Entity {
        Entity::NewGlyph { name: glyph.into() }
    }

    fn pair(left: &str, right: &str) -> Entity {
        Entity::FontData {
            source: S(0),
            entity: FontEntity::KerningPair {
                left: left.into(),
                right: right.into(),
            },
        }
    }

    fn conflict(entity: Entity, reason: ConflictReason) -> Conflict {
        Conflict { entity, reason }
    }

    fn dangling(missing: &str) -> ConflictReason {
        ConflictReason::DanglingReference {
            name: missing.into(),
        }
    }

    fn all() -> ChangeSelection {
        ChangeSelection::default()
    }

    /// The fixture document with one open sandbox.
    fn forked() -> (Document, SandboxId) {
        let mut doc = Document::new(fixture::font());
        let id = doc.fork("AI kerning").unwrap();
        (doc, id)
    }

    fn run(doc: &mut Document, ctx: &ExecCtx, commands: &[Command]) {
        for command in commands {
            doc.execute(ctx, command).unwrap();
        }
    }

    fn width_of(font: &Font, id: u32) -> f64 {
        font.glyph(GlyphId(id)).unwrap().layers[&LayerId(0)].width
    }

    fn code<T: std::fmt::Debug>(result: Result<T, CommandError>) -> ErrorCode {
        result.unwrap_err().code
    }

    #[test]
    fn a_sandbox_is_a_branch_with_its_own_history() {
        let (mut doc, id) = forked();
        let before = Arc::clone(doc.state());
        let outcome = doc.execute(&in_box(id), &width(0, 700.0)).unwrap();
        assert_eq!(outcome.revision, Revision(1));
        assert!(Arc::ptr_eq(doc.state(), &before));
        assert_eq!(doc.history().undo_len(), 0);
        assert_eq!(width_of(&doc.sandbox_state(id).unwrap().font, 0), 700.0);

        // The document's edits do not reach the sandbox.
        doc.execute(&user(), &width(3, 1.0)).unwrap();
        assert_eq!(width_of(&doc.sandbox_state(id).unwrap().font, 3), 250.0);
        // The sandbox's undo is its own.
        doc.execute(&in_box(id), &Command::DocUndo(DocUndo {}))
            .unwrap();
        assert!(doc.diff(id).unwrap().changes.is_empty());
        assert_eq!(width_of(&doc.state().font, 3), 1.0);

        doc.discard(id).unwrap();
        let gone = SandboxId(id.0);
        assert_eq!(
            code(doc.execute(&in_box(gone), &width(0, 1.0))),
            ErrorCode::SandboxNotFound
        );
        assert_eq!(code(doc.diff(gone)), ErrorCode::SandboxNotFound);
        assert_eq!(code(doc.sandbox_state(gone)), ErrorCode::SandboxNotFound);
        assert_eq!(code(doc.merge(gone, &all())), ErrorCode::SandboxNotFound);
        assert_eq!(code(doc.discard(gone)), ErrorCode::SandboxNotFound);
        // IDs are not reused.
        assert_ne!(doc.fork("next").unwrap(), id);
    }

    #[test]
    fn query_diff_lists_the_changes_of_a_sandbox() {
        let (mut doc, id) = forked();
        run(
            &mut doc,
            &in_box(id),
            &[
                width(0, 700.0),
                rename(1, "acute.alt"),
                delete(3),
                create("B"),
                kern("A", "acute.alt"),
            ],
        );
        let modified = |id: u32, renamed: bool, layers: &[u32]| EntityChange {
            entity: glyph(id),
            change: Change::Modified,
            renamed,
            layers: layers.iter().map(|&l| L(l)).collect(),
        };
        let added = |entity| EntityChange {
            entity,
            change: Change::Added,
            renamed: false,
            layers: vec![],
        };

        let changes = query::diff(&doc, &QueryDiff { sandbox: id }).unwrap();

        assert_eq!(
            changes.changes,
            [
                modified(0, false, &[0]),
                modified(1, true, &[]),
                // Its component follows the rename.
                modified(2, false, &[0]),
                EntityChange {
                    entity: glyph(3),
                    change: Change::Removed,
                    renamed: false,
                    layers: vec![],
                },
                added(new_glyph("B")),
                added(pair("A", "acute.alt")),
            ]
        );
    }

    #[test]
    fn a_merge_takes_what_only_the_sandbox_changed_as_one_undo_step() {
        let (mut doc, id) = forked();
        run(
            &mut doc,
            &in_box(id),
            &[width(0, 700.0), kern("A", "acute")],
        );
        run(&mut doc, &user(), &[width(3, 1.0)]);
        let before = doc.state().font.clone();

        let (outcome, report) = doc.merge(id, &all()).unwrap();

        assert_eq!(report, MergeReport::default());
        assert_eq!(outcome.revision, Revision(2));
        assert_eq!(
            outcome.touched,
            BTreeSet::from([
                Touched::Glyph(GlyphId(0)),
                Touched::KerningPair(SourceId(0), name("A"), name("acute")),
            ])
        );
        let font = &doc.state().font;
        assert_eq!((width_of(font, 0), width_of(font, 3)), (700.0, 1.0));
        assert_eq!(font.source(SourceId(0)).unwrap().kerning.len(), 1);
        assert_eq!(doc.history().undo_label(), Some("AI kerning"));
        // The sandbox is closed; one undo reverts the whole merge.
        assert_eq!(code(doc.diff(id)), ErrorCode::SandboxNotFound);
        doc.execute(&user(), &Command::DocUndo(DocUndo {})).unwrap();
        assert_eq!(doc.state().font, before);
    }

    #[test]
    fn both_sides_changing_an_entity_is_a_conflict_unless_taken() {
        let (mut doc, id) = forked();
        run(&mut doc, &in_box(id), &[width(0, 700.0), width(3, 9.0)]);
        run(&mut doc, &user(), &[width(0, 650.0), width(3, 9.0)]);
        let steps = doc.history().undo_len();

        let (outcome, report) = doc.merge(id, &all()).unwrap();

        // Glyph 3 has the same value on both sides: nothing to merge.
        assert_eq!(
            report.conflicts,
            [conflict(glyph(0), ConflictReason::BothChanged)]
        );
        assert!(outcome.touched.is_empty());
        assert_eq!(doc.history().undo_len(), steps);
        assert_eq!(width_of(&doc.state().font, 0), 650.0);

        let id = doc.fork("again").unwrap();
        run(&mut doc, &in_box(id), &[width(0, 720.0)]);
        run(&mut doc, &user(), &[width(0, 660.0)]);
        let take = ChangeSelection {
            entities: None,
            take_theirs: vec![glyph(0)],
        };
        let (_, report) = doc.merge(id, &take).unwrap();
        assert!(report.conflicts.is_empty());
        assert_eq!(width_of(&doc.state().font, 0), 720.0);
    }

    #[test]
    fn new_glyphs_are_matched_by_name_and_get_fresh_ids() {
        let (mut doc, id) = forked();
        // The sandbox's B and C get IDs 4 and 5 there.
        run(
            &mut doc,
            &in_box(id),
            &[create("B"), create("C"), rename(3, "X")],
        );
        run(&mut doc, &user(), &[create("C"), create("X"), create("E")]);
        // E's ID (6) stays taken after its undo.
        doc.execute(&user(), &Command::DocUndo(DocUndo {})).unwrap();
        let take = ChangeSelection {
            entities: None,
            take_theirs: vec![new_glyph("C")],
        };

        let (outcome, report) = doc.merge(id, &take).unwrap();

        assert_eq!(
            report.conflicts,
            [
                conflict(glyph(3), ConflictReason::NameInUse),
                conflict(new_glyph("C"), ConflictReason::NameInUse),
            ]
        );
        assert_eq!(
            report.created,
            [CreatedGlyph {
                name: "B".into(),
                glyph: G(7)
            }]
        );
        assert_eq!(
            outcome.touched,
            BTreeSet::from([Touched::Glyph(GlyphId(7))])
        );
        let font = &doc.state().font;
        assert_eq!(font.glyphs().id_of("B"), Some(GlyphId(7)));
        assert_eq!(font.glyphs().id_of("C"), Some(GlyphId(4)));
        assert_eq!(font.glyphs().id_of("space"), Some(GlyphId(3)));
    }

    #[test]
    fn glyphs_may_swap_names() {
        let (mut doc, id) = forked();
        run(
            &mut doc,
            &in_box(id),
            &[rename(0, "tmp"), rename(3, "A"), rename(0, "space")],
        );
        let (_, report) = doc.merge(id, &all()).unwrap();
        assert!(report.conflicts.is_empty(), "{report:?}");
        let font = &doc.state().font;
        assert_eq!(font.glyphs().id_of("space"), Some(GlyphId(0)));
        assert_eq!(font.glyphs().id_of("A"), Some(GlyphId(3)));
        // Aacute followed the renames of glyph 0.
        let aacute = font.glyph(GlyphId(2)).unwrap();
        assert_eq!(aacute.layers[&LayerId(0)].components[0].base, name("space"));
    }

    /// The plan's example: the document adds a pair on `acute` while the sandbox renames
    /// it. Merging the rename would break the pair, and leaving the rename out breaks the
    /// sandbox's `Aacute`, so both stay out.
    #[test]
    fn a_rename_that_would_break_a_document_reference_is_left_out() {
        let (mut doc, id) = forked();
        run(&mut doc, &in_box(id), &[rename(1, "acute.cap")]);
        run(&mut doc, &user(), &[kern("acute", "A")]);
        let before = doc.state().font.clone();

        let (outcome, report) = doc.merge(id, &all()).unwrap();

        assert_eq!(
            report.conflicts,
            [
                conflict(glyph(1), dangling("acute")),
                conflict(glyph(2), dangling("acute.cap")),
            ]
        );
        assert!(outcome.touched.is_empty());
        assert_eq!(doc.state().font, before);
    }

    #[test]
    fn a_delete_that_would_break_a_document_component_is_left_out() {
        let (mut doc, id) = forked();
        run(&mut doc, &in_box(id), &[delete(3), width(0, 700.0)]);
        run(&mut doc, &user(), &[add_component(1, "space")]);

        let (_, report) = doc.merge(id, &all()).unwrap();

        assert_eq!(report.conflicts, [conflict(glyph(3), dangling("space"))]);
        let font = &doc.state().font;
        assert!(font.glyph(GlyphId(3)).is_some());
        assert_eq!(width_of(font, 0), 700.0);
    }

    #[test]
    fn a_sandbox_reference_to_a_glyph_the_document_deleted_is_left_out() {
        let (mut doc, id) = forked();
        run(
            &mut doc,
            &in_box(id),
            &[kern("space", "A"), kern("A", "acute")],
        );
        run(&mut doc, &user(), &[delete(3)]);

        let (_, report) = doc.merge(id, &all()).unwrap();

        assert_eq!(
            report.conflicts,
            [conflict(pair("space", "A"), dangling("space"))]
        );
        let kerning = &doc.state().font.source(SourceId(0)).unwrap().kerning;
        assert_eq!(
            kerning.keys().cloned().collect::<Vec<_>>(),
            [(name("A"), name("acute"))]
        );
    }

    #[test]
    fn a_selection_merges_only_what_it_names() {
        let (mut doc, id) = forked();
        run(&mut doc, &in_box(id), &[width(0, 700.0), width(3, 1.0)]);
        let only = |entities: Vec<Entity>| ChangeSelection {
            entities: Some(entities),
            take_theirs: vec![],
        };
        // Errors change nothing and keep the sandbox open.
        assert_eq!(
            code(doc.merge(id, &only(vec![glyph(1)]))),
            ErrorCode::InvalidField
        );
        assert_eq!(
            code(doc.merge(id, &only(vec![new_glyph("")]))),
            ErrorCode::InvalidName
        );
        let typo = ChangeSelection {
            entities: None,
            take_theirs: vec![pair("A", "V")],
        };
        let error = doc.merge(id, &typo).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidField);
        assert!(
            error.message.starts_with("kerning pair (A, V) of source 0"),
            "{error}"
        );
        let txn = doc.begin("t").unwrap();
        assert_eq!(code(doc.merge(id, &all())), ErrorCode::TransactionOpen);
        doc.rollback(txn).unwrap();

        let (_, report) = doc.merge(id, &only(vec![glyph(0), glyph(0)])).unwrap();

        assert!(report.conflicts.is_empty());
        let font = &doc.state().font;
        assert_eq!((width_of(font, 0), width_of(font, 3)), (700.0, 250.0));
        assert_eq!(code(doc.diff(id)), ErrorCode::SandboxNotFound);
    }

    /// No M1 command changes layer lists or the designspace, so the merge function is
    /// driven directly: a refused layer list is a conflict; the designspace is taken.
    #[test]
    fn layer_lists_and_the_designspace_merge_as_whole_entities() {
        let base = fixture::font();
        let mut theirs = base.clone();
        let master = |source: u32| Master {
            name: None,
            familyname: None,
            stylename: None,
            filename: format!("m{source}.ufo"),
            source: SourceId(source),
            layer: None,
            localised_family_names: Vec::new(),
            location: Vec::new(),
        };
        theirs
            .set_designspace(Some(Designspace {
                masters: vec![master(0), master(1)],
                ..Designspace::default()
            }))
            .unwrap();
        fixture::edit_source(&mut theirs, 0, |s| s.layers.truncate(1));
        fixture::edit_source(&mut theirs, 1, |s| {
            s.layers
                .push(SourceLayer::new(LayerId(5), name("background")));
        });
        // The document draws glyph `space` on layer 1, which the sandbox dropped.
        let mut ours = base.clone();
        let mut space = (**ours.glyph(GlyphId(3)).unwrap()).clone();
        space.layers.insert(LayerId(1), Arc::default());
        ours.replace_glyph(GlyphId(3), Arc::new(space)).unwrap();
        let ours = DocState::new(ours, Revision(3));

        let merged = merge(&base, &ours, &theirs, &all()).unwrap();

        let refused = Entity::FontData {
            source: S(0),
            entity: FontEntity::Layers,
        };
        assert!(matches!(
            merged.report.conflicts.as_slice(),
            [Conflict { entity, reason: ConflictReason::Invalid { code: ErrorCode::InvalidField, .. } }] if *entity == refused
        ));
        assert_eq!(
            merged.touched,
            BTreeSet::from([Touched::Layers(SourceId(1)), Touched::Designspace])
        );
        assert_eq!(merged.font.designspace().unwrap().masters.len(), 2);
        assert_eq!(merged.font.source(SourceId(1)).unwrap().layers.len(), 2);
        assert_eq!(merged.font.source(SourceId(0)).unwrap().layers.len(), 2);
    }

    #[test]
    fn entities_map_both_ways() {
        let entities = [
            glyph(4),
            new_glyph("B"),
            pair("A", "V"),
            Entity::Designspace,
        ]
        .into_iter()
        .chain(
            [
                FontEntity::Info {
                    key: "ascender".into(),
                },
                FontEntity::Group {
                    name: "public.kern1.O".into(),
                },
                FontEntity::Features,
                FontEntity::Lib {
                    key: "com.x".into(),
                },
                FontEntity::Layers,
            ]
            .map(|entity| Entity::FontData {
                source: S(1),
                entity,
            }),
        );
        for e in entities {
            assert_eq!(entity(&pick(&e).unwrap()), e);
        }
        for bad in [
            pair("", "V"),
            Entity::FontData {
                source: S(0),
                entity: FontEntity::Group { name: "".into() },
            },
        ] {
            assert_eq!(code(pick(&bad)), ErrorCode::InvalidName);
        }
    }

    #[test]
    fn refused_glyphs_blame_the_glyph_that_caused_it() {
        let glyph = |n: &str, layer: u32| {
            let mut g = Glyph::new(name(n));
            g.layers.insert(LayerId(layer), Arc::default());
            Some(Arc::new(g))
        };
        let glyphs = BTreeMap::from([
            (GlyphId(1), glyph("a", 0)),
            (GlyphId(2), glyph("b", 9)),
            (GlyphId(3), None),
        ]);
        let blamed = |error: ModelError| refused_glyph(&glyphs, &error);
        assert_eq!(
            blamed(ModelError::NameInUse(name("a"))),
            (Pick::Glyph(GlyphId(1)), ConflictReason::NameInUse)
        );
        assert_eq!(
            blamed(ModelError::LayerNotFound(LayerId(9))).0,
            Pick::Glyph(GlyphId(2))
        );
        assert_eq!(
            blamed(ModelError::GlyphNotFound(GlyphId(3))).0,
            Pick::Glyph(GlyphId(3))
        );
        assert_eq!(blamed(ModelError::TableFull).0, Pick::Glyph(GlyphId(1)));
    }
}

/// The sandbox property tests (Step 7 *Tasks*, ADR-0010): generated fonts and command
/// sessions on both sides.
#[cfg(test)]
pub(crate) mod properties {
    use proptest::prelude::*;
    use tf_commands::Command;
    use tf_commands::command::GlyphCreate;
    use tf_commands::query::SandboxId;
    use tf_commands::sandbox::ChangeSelection;
    use tf_model::{Designspace, Source};

    use super::*;
    use crate::reduce::testing::{CommandGen, command};
    use crate::{Document, ExecCtx, Origin};

    fn commands() -> impl Strategy<Value = Vec<CommandGen>> {
        prop::collection::vec(command(), 0..10)
    }

    /// Runs generated commands, in `sandbox` when given, and returns those that succeeded.
    fn run(
        doc: &mut Document,
        sandbox: Option<SandboxId>,
        commands: &[CommandGen],
    ) -> Vec<Command> {
        let mut done = Vec::new();
        for generated in commands {
            let built = match sandbox {
                Some(id) => doc.sandbox_state(id).map(|s| generated.build(&s.font)),
                None => Ok(generated.build(&doc.state().font)),
            };
            let Ok(built) = built else { continue };
            let ctx = ExecCtx {
                sandbox,
                ..ExecCtx::new(Origin::Cli, 0)
            };
            if doc.execute(&ctx, &built).is_ok() {
                done.push(built);
            }
        }
        done
    }

    pub(crate) type View = (
        BTreeMap<Name, Arc<Glyph>>,
        Vec<(SourceId, Arc<Source>)>,
        Option<Arc<Designspace>>,
    );

    /// A font without its glyph IDs: merged new glyphs may get other IDs than in the
    /// sandbox.
    pub(crate) fn view(font: &Font) -> View {
        (
            font.glyphs()
                .iter()
                .map(|(_, g)| (g.name.clone(), Arc::clone(g)))
                .collect(),
            font.sources().map(|(id, s)| (id, Arc::clone(s))).collect(),
            font.designspace().cloned(),
        )
    }

    /// Every change of `changes`, as picks.
    fn picks(changes: &ChangeSet) -> Vec<Pick> {
        selected(changes, None).unwrap()
    }

    /// One session: a document forked at `base`, edited on both sides.
    struct Session {
        doc: Document,
        id: SandboxId,
        base: Font,
        ours: Font,
        theirs: Font,
        /// The sandbox commands that succeeded.
        sandbox_done: Vec<Command>,
    }

    fn session(font: Font, main: &[CommandGen], sandbox: &[CommandGen], both_new: bool) -> Session {
        let mut doc = Document::new(font.clone());
        let id = doc.fork("generated").unwrap();
        run(&mut doc, None, main);
        let sandbox_done = run(&mut doc, Some(id), sandbox);
        if both_new {
            let create = Command::GlyphCreate(GlyphCreate {
                name: "both.new".into(),
                codepoints: vec![],
                width: 0.0,
            });
            let _ = doc.execute(&ExecCtx::new(Origin::Cli, 0), &create);
            let ctx = ExecCtx {
                sandbox: Some(id),
                ..ExecCtx::new(Origin::Cli, 0)
            };
            let _ = doc.execute(&ctx, &create);
        }
        let ours = doc.state().font.clone();
        let theirs = doc.sandbox_state(id).unwrap().font.clone();
        Session {
            doc,
            id,
            base: font,
            ours,
            theirs,
            sandbox_done,
        }
    }

    fn reason<'a>(report: &'a dto::MergeReport, pick: &Pick) -> Option<&'a ConflictReason> {
        let wanted = entity(pick);
        report
            .conflicts
            .iter()
            .find(|c| c.entity == wanted)
            .map(|c| &c.reason)
    }

    /// No reference that the merge broke: an oracle that scans the whole result,
    /// independent of the merge's own check. A reference may fail to resolve in `merged`
    /// only if it failed on a side it came from: theirs for what was taken, ours for what
    /// the document changed, either for what neither side changed.
    fn no_broken_references(
        s: &Session,
        edits: [&ChangeSet; 2],
        merged: &Font,
        taken: &BTreeSet<Pick>,
    ) -> Result<(), TestCaseError> {
        let (ours, theirs) = (&s.ours, &s.theirs);
        let [ours_edits, theirs_edits] = edits;
        let edited = |pick: &Pick| match pick {
            Pick::Glyph(id) => {
                ours_edits.glyphs.contains_key(id)
                    || ours_edits.created.iter().any(|(i, _)| i == id)
                    || theirs_edits.glyphs.contains_key(id)
            }
            Pick::NewGlyph(_) => true,
            Pick::Data(e) => ours_edits.data.contains_key(e) || theirs_edits.data.contains_key(e),
        };
        let origins = |pick: &Pick| -> Vec<&Font> {
            if taken.contains(pick) {
                vec![theirs]
            } else if edited(pick) {
                vec![ours]
            } else {
                vec![ours, theirs]
            }
        };
        for (id, glyph) in merged.glyphs().iter() {
            let new = Pick::NewGlyph(glyph.name.clone());
            let origins = if taken.contains(&new) {
                vec![theirs]
            } else {
                origins(&Pick::Glyph(id))
            };
            for base in bases(glyph) {
                let lost = !has_glyph(merged, base) && origins.iter().all(|f| has_glyph(f, base));
                prop_assert!(!lost, "{} lost its component {}", glyph.name, base);
            }
        }
        for (s, source) in merged.sources() {
            for (first, second) in source.kerning.keys() {
                let pick = Pick::Data(DataEntity::KerningPair(s, first.clone(), second.clone()));
                let origins = origins(&pick);
                for side in [first, second] {
                    let lost =
                        !has_side(merged, s, side) && origins.iter().all(|f| has_side(f, s, side));
                    prop_assert!(!lost, "pair ({first}, {second}) lost {side}");
                }
            }
            for (group, members) in source.groups.iter() {
                let origins = origins(&Pick::Data(DataEntity::Group(s, group.clone())));
                for member in members {
                    let lost =
                        !has_glyph(merged, member) && origins.iter().all(|f| has_glyph(f, member));
                    prop_assert!(!lost, "group {group} lost {member}");
                }
            }
        }
        Ok(())
    }

    /// The properties below mean something only if sessions hit every case often enough.
    /// The thresholds hold for this deterministic seed; a change of the generators may need
    /// new ones (they were about 70% of the counts when set).
    #[test]
    fn generated_sessions_cover_every_merge_case() {
        use proptest::strategy::ValueTree;
        use proptest::test_runner::TestRunner;

        let mut runner = TestRunner::deterministic();
        let mut counts = BTreeMap::<&str, usize>::new();
        for i in 0..300 {
            let (font, main, sandbox) = (tf_model::testing::font(), commands(), commands())
                .new_tree(&mut runner)
                .unwrap()
                .current();
            let mut s = session(font, &main, &sandbox, i % 4 == 0);
            let theirs = diff::diff(&s.base, &s.theirs);
            let ours = diff::diff(&s.base, &s.ours);
            let (_, report) = s.doc.merge(s.id, &ChangeSelection::default()).unwrap();
            let mut count = |key| *counts.entry(key).or_default() += 1;
            if report.conflicts.len() < picks(&theirs).len() {
                count("merged something");
            }
            if !theirs.created.is_empty() {
                count("sandbox created");
            }
            let disjoint = picks(&ours).iter().all(|p| !picks(&theirs).contains(p));
            if disjoint && !ours.is_empty() && !theirs.is_empty() {
                count("disjoint");
            }
            for c in &report.conflicts {
                count(match c.reason {
                    ConflictReason::BothChanged => "both changed",
                    ConflictReason::NameInUse => "name in use",
                    ConflictReason::DanglingReference { .. } => "dangling",
                    ConflictReason::Invalid { .. } => "invalid",
                });
            }
        }
        let at_least = |key: &str, n: usize| {
            let got = counts.get(key).copied().unwrap_or(0);
            assert!(got >= n, "{key}: {got} < {n} ({counts:?})");
        };
        at_least("merged something", 200);
        at_least("sandbox created", 100);
        at_least("disjoint", 50);
        at_least("both changed", 100);
        at_least("name in use", 50);
        at_least("dangling", 40);
        assert_eq!(counts.get("invalid"), None);
    }

    proptest! {
        /// Fork + discard leaves the document's state pointer-equal and its history alone.
        #[test]
        fn fork_then_discard_leaves_the_document_unchanged(
            font in tf_model::testing::font(),
            main in commands(),
            sandbox in commands(),
        ) {
            let mut doc = Document::new(font);
            run(&mut doc, None, &main);
            let before = Arc::clone(doc.state());
            let steps = (doc.history().undo_len(), doc.history().redo_len());
            let id = doc.fork("generated").map_err(|e| TestCaseError::fail(e.to_string()))?;
            run(&mut doc, Some(id), &sandbox);
            doc.discard(id).map_err(|e| TestCaseError::fail(e.to_string()))?;
            prop_assert!(Arc::ptr_eq(doc.state(), &before));
            prop_assert_eq!((doc.history().undo_len(), doc.history().redo_len()), steps);
            prop_assert!(doc.diff(id).is_err());
        }

        /// With no edits in the document, merging everything gives what replaying the
        /// sandbox's commands on the fork state gives, as one undo step.
        #[test]
        fn merging_everything_equals_replaying_the_sandbox(
            font in tf_model::testing::font(),
            sandbox in commands(),
        ) {
            let mut s = session(font.clone(), &[], &sandbox, false);
            let (outcome, report) = s.doc.merge(s.id, &ChangeSelection::default())
                .map_err(|e| TestCaseError::fail(e.to_string()))?;
            prop_assert!(report.conflicts.is_empty(), "{:?}", report.conflicts);
            prop_assert_eq!(s.doc.history().undo_len(), usize::from(!outcome.touched.is_empty()));

            let mut replay = Document::new(font.clone());
            for command in &s.sandbox_done {
                replay.execute(&ExecCtx::new(Origin::Cli, 0), command)
                    .map_err(|e| TestCaseError::fail(e.to_string()))?;
            }
            prop_assert_eq!(view(&s.doc.state().font), view(&replay.state().font));
            if !outcome.touched.is_empty() {
                let undo = Command::DocUndo(tf_commands::command::DocUndo {});
                s.doc.execute(&ExecCtx::new(Origin::User, 0), &undo)
                    .map_err(|e| TestCaseError::fail(e.to_string()))?;
                prop_assert_eq!(&s.doc.state().font, &font);
            }
        }

        /// When the document and the sandbox changed different entities, the merge holds
        /// both edit sets: the sandbox's value for what it changed, the document's for the
        /// rest, and nothing else. Only references the merge would break, or a name both
        /// sides use, keep a sandbox change out.
        #[test]
        fn disjoint_edits_merge_into_both(
            font in tf_model::testing::font(),
            main in commands(),
            sandbox in commands(),
        ) {
            let mut s = session(font, &main, &sandbox, false);
            let theirs = diff::diff(&s.base, &s.theirs);
            let ours = diff::diff(&s.base, &s.ours);
            let ours_picks = picks(&ours);
            if picks(&theirs).iter().any(|p| ours_picks.contains(p)) {
                return Ok(());
            }
            let (_, report) = s.doc.merge(s.id, &ChangeSelection::default())
                .map_err(|e| TestCaseError::fail(e.to_string()))?;
            let merged = s.doc.state().font.clone();
            for pick in picks(&theirs) {
                match reason(&report, &pick) {
                    None => prop_assert!(same(&merged, &s.theirs, &pick), "{pick:?}"),
                    Some(ConflictReason::DanglingReference { .. } | ConflictReason::NameInUse) => {
                        prop_assert!(same(&merged, &s.ours, &pick), "{pick:?}");
                    }
                    Some(other) => prop_assert!(false, "{pick:?}: {other:?}"),
                }
            }
            for pick in &ours_picks {
                prop_assert!(same(&merged, &s.ours, pick), "{pick:?}");
            }
            // Nothing else changed.
            let theirs_picks = picks(&theirs);
            for pick in picks(&diff::diff(&s.ours, &merged)) {
                prop_assert!(theirs_picks.contains(&pick), "{pick:?} changed, but not in the sandbox");
            }
        }

        /// For every change of the sandbox: `bothChanged` exactly when the document changed
        /// it to another value; otherwise it is merged, unless its name is taken or it
        /// would break a reference. A new glyph both sides created always conflicts, and
        /// the result breaks no reference.
        #[test]
        fn conflicts_are_exactly_the_clashes(
            font in tf_model::testing::font(),
            main in commands(),
            sandbox in commands(),
            both_new in any::<bool>(),
        ) {
            let mut s = session(font, &main, &sandbox, both_new);
            let theirs = diff::diff(&s.base, &s.theirs);
            let ours = diff::diff(&s.base, &s.ours);
            let (_, report) = s.doc.merge(s.id, &ChangeSelection::default())
                .map_err(|e| TestCaseError::fail(e.to_string()))?;
            let merged = s.doc.state().font.clone();
            let mut taken = BTreeSet::new();
            for pick in picks(&theirs) {
                let ours_changed = match &pick {
                    Pick::Glyph(id) => ours.glyphs.contains_key(id),
                    Pick::NewGlyph(_) => false,
                    Pick::Data(e) => ours.data.contains_key(e),
                };
                let both = ours_changed && !same(&s.ours, &s.theirs, &pick);
                let got = reason(&report, &pick);
                prop_assert_eq!(both, got == Some(&ConflictReason::BothChanged), "{:?}", pick);
                match got {
                    None => {
                        prop_assert!(same(&merged, &s.theirs, &pick), "{pick:?}");
                        if !same(&s.ours, &s.theirs, &pick) {
                            taken.insert(pick);
                        }
                    }
                    Some(ConflictReason::NameInUse) => {
                        // Another glyph of the result holds the name.
                        let (name, own) = match &pick {
                            Pick::NewGlyph(name) => (Some(name.clone()), None),
                            Pick::Glyph(id) => (s.theirs.glyph(*id).map(|g| g.name.clone()), Some(*id)),
                            Pick::Data(_) => (None, None),
                        };
                        let holder = name.and_then(|n| merged.glyphs().id_of(&n));
                        prop_assert!(holder.is_some() && holder != own, "{pick:?}");
                    }
                    Some(ConflictReason::DanglingReference { name }) => {
                        prop_assert!(same(&merged, &s.ours, &pick), "{pick:?}");
                        // Either the pick holds a reference to `name`, which the result
                        // lacks, or it is the sandbox change that removed or renamed
                        // `name`, which the result keeps.
                        let name = name_of(name);
                        let culprit = match &pick {
                            Pick::Glyph(id) => s.ours.glyph(*id).is_some_and(|g| g.name == name),
                            Pick::Data(DataEntity::Group(_, group)) => *group == name,
                            _ => false,
                        };
                        let missing = !has_glyph(&merged, &name);
                        prop_assert!(culprit || missing, "{pick:?} misses {name}");
                    }
                    Some(ConflictReason::Invalid { message, .. }) => {
                        return Err(TestCaseError::fail(format!("{pick:?}: {message}")));
                    }
                    Some(_) => prop_assert!(same(&merged, &s.ours, &pick), "{pick:?}"),
                }
            }
            if both_new && has_glyph(&s.ours, &name_of("both.new"))
                && theirs.created.iter().any(|(_, n)| n.as_str() == "both.new")
            {
                prop_assert_eq!(
                    reason(&report, &Pick::NewGlyph(name_of("both.new"))),
                    Some(&ConflictReason::NameInUse)
                );
            }
            no_broken_references(&s, [&ours, &theirs], &merged, &taken)?;
        }
    }

    fn name_of(s: &str) -> Name {
        Name::new(s).unwrap()
    }
}
