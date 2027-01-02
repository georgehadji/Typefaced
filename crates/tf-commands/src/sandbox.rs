//! Sandbox DTOs (ADR-0010, implementation plan §5.12): the [`ChangeSet`] that `query.diff`
//! returns, the [`ChangeSelection`] a merge takes and the [`MergeReport`] it returns.
//!
//! Entities are what a merge works on: a glyph that existed at the fork (by ID), a glyph the
//! sandbox created (by name: the document may have given its ID to another glyph), font data
//! of a source, and the designspace.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::command::{Command, GlyphId, LayerId, SourceId};
use crate::error::ErrorCode;
use crate::patch::FontEntity;

/// One entity of a sandbox's changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Entity {
    /// A glyph that existed when the sandbox was forked.
    Glyph {
        /// The glyph.
        glyph: GlyphId,
    },
    /// A glyph the sandbox created.
    NewGlyph {
        /// Its name.
        name: String,
    },
    /// Font data of one source.
    FontData {
        /// The source.
        source: SourceId,
        /// What.
        entity: FontEntity,
    },
    /// The designspace.
    Designspace,
}

/// How an entity differs from the fork.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Change {
    /// It is new.
    Added,
    /// It is gone.
    Removed,
    /// It changed.
    Modified,
}

/// One changed entity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct EntityChange {
    /// The entity.
    pub entity: Entity,
    /// How it differs.
    pub change: Change,
    /// A modified glyph: whether its name changed.
    pub renamed: bool,
    /// A modified glyph: the layers added, removed or edited; empty for other entities.
    pub layers: Vec<LayerId>,
}

/// Response of `query.diff`: what a sandbox changed since it was forked.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChangeSet {
    /// Glyphs by ID, then new glyphs in the order the sandbox created them, then font data.
    pub changes: Vec<EntityChange>,
}

/// What to merge from a sandbox.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChangeSelection {
    /// The changed entities to merge; `null` merges every change.
    #[serde(deserialize_with = "Option::deserialize")]
    #[specta(type = Option<Vec<Entity>>)]
    pub entities: Option<Vec<Entity>>,
    /// Changed entities that the document changed too, to take from the sandbox anyway
    /// (naming one the sandbox did not change is an error). A new glyph whose name the
    /// document uses cannot be taken.
    pub take_theirs: Vec<Entity>,
}

/// Why an entity was not merged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ConflictReason {
    /// The document changed it too, to another value.
    BothChanged,
    /// The document already has a glyph with this name.
    NameInUse,
    /// After the merge, it would refer to a glyph or kerning group that is missing, or it
    /// would leave such a reference behind.
    DanglingReference {
        /// The missing glyph or group.
        name: String,
    },
    /// The document refused the change.
    Invalid {
        /// The stable code of the refusal.
        code: ErrorCode,
        /// Why, in plain words.
        message: String,
    },
}

/// An entity that was not merged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Conflict {
    /// The entity.
    pub entity: Entity,
    /// Why.
    pub reason: ConflictReason,
}

/// A new glyph that a merge added to the document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreatedGlyph {
    /// Its name.
    pub name: String,
    /// Its ID in the document.
    pub glyph: GlyphId,
}

/// What a merge did. The sandbox is closed after it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Type, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct MergeReport {
    /// The selected entities that were not merged.
    pub conflicts: Vec<Conflict>,
    /// The new glyphs that were merged, in creation order.
    pub created: Vec<CreatedGlyph>,
}

/// One line that a text lost or got. Lines count from 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DiffLine {
    /// It was in the old text.
    Removed {
        /// Its number in the old text.
        line: u32,
        /// The line, without its end.
        text: String,
    },
    /// It is in the new text.
    Added {
        /// Its number in the new text.
        line: u32,
        /// The line, without its end.
        text: String,
    },
}

/// How a proposal changes the feature code of one source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct FeatureChange {
    /// The source.
    pub source: SourceId,
    /// The changed lines, in reading order.
    pub lines: Vec<DiffLine>,
}

/// What an agent wants to change, for the user to review. Nothing of it is in the document.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    /// What the agent says it did. Its own words: the changes below are what counts.
    pub summary: String,
    /// The changed entities, deletions first.
    pub changes: Vec<EntityChange>,
    /// The feature code among the changes, line by line.
    pub features: Vec<FeatureChange>,
    /// The commands that made the changes, in order.
    pub commands: Vec<Command>,
    /// The document's revision that the changes started from.
    pub base: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn entities_serialize_with_their_kind() {
        let entities = [
            Entity::Glyph { glyph: GlyphId(3) },
            Entity::NewGlyph { name: "B".into() },
            Entity::FontData {
                source: SourceId(1),
                entity: FontEntity::KerningPair {
                    left: "A".into(),
                    right: "V".into(),
                },
            },
            Entity::FontData {
                source: SourceId(0),
                entity: FontEntity::Layers,
            },
            Entity::Designspace,
        ];
        let value = serde_json::to_value(&entities).unwrap();
        assert_eq!(
            value,
            json!([
                { "kind": "glyph", "glyph": 3 },
                { "kind": "newGlyph", "name": "B" },
                { "kind": "fontData", "source": 1,
                  "entity": { "kind": "kerningPair", "left": "A", "right": "V" } },
                { "kind": "fontData", "source": 0, "entity": { "kind": "layers" } },
                { "kind": "designspace" },
            ])
        );
        assert_eq!(
            serde_json::from_value::<Vec<Entity>>(value).unwrap(),
            entities
        );
    }

    #[test]
    fn a_selection_needs_both_fields() {
        let all: ChangeSelection =
            serde_json::from_value(json!({ "entities": null, "takeTheirs": [] })).unwrap();
        assert_eq!(all, ChangeSelection::default());
        assert!(serde_json::from_value::<ChangeSelection>(json!({ "takeTheirs": [] })).is_err());
        assert!(
            serde_json::from_value::<ChangeSelection>(
                json!({ "entities": null, "takeTheirs": [], "extra": 1 })
            )
            .is_err()
        );
    }

    #[test]
    fn a_report_names_conflicts_and_new_glyphs() {
        let report = MergeReport {
            conflicts: vec![Conflict {
                entity: Entity::Glyph { glyph: GlyphId(0) },
                reason: ConflictReason::DanglingReference { name: "a".into() },
            }],
            created: vec![CreatedGlyph {
                name: "b".into(),
                glyph: GlyphId(9),
            }],
        };
        assert_eq!(
            serde_json::to_value(&report).unwrap(),
            json!({
                "conflicts": [{
                    "entity": { "kind": "glyph", "glyph": 0 },
                    "reason": { "kind": "danglingReference", "name": "a" },
                }],
                "created": [{ "name": "b", "glyph": 9 }],
            })
        );
        let change = EntityChange {
            entity: Entity::Designspace,
            change: Change::Modified,
            renamed: false,
            layers: vec![],
        };
        assert_eq!(
            serde_json::to_value(ChangeSet {
                changes: vec![change]
            })
            .unwrap(),
            json!({ "changes": [{
                "entity": { "kind": "designspace" },
                "change": "modified", "renamed": false, "layers": [],
            }] })
        );
    }
}
