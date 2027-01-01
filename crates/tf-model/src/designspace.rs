//! A designspace 5 document, mirroring norad 0.19.2's `designspace` types field for field.
//!
//! M1 loads and saves designspaces but does not edit them, so these are plain values. Numbers
//! are `f64`, as norad reads them, so a round trip is exact. A `<source>` element is a
//! [`Master`]: it points at a model [`Source`](crate::Source) (one UFO) and optionally one of
//! its layers, because several masters may share a UFO (sparse masters).

use crate::{LayerId, LibDict, Name, SourceId};

/// A designspace document.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Designspace {
    /// The `format` attribute (`5.0`, `4.1`, …) of the file it was read from. norad writes the
    /// lowest version that holds the document's data.
    pub format: f32,
    /// The `elidedfallbackname` attribute of `<axes>`: the style name of a location whose
    /// labels are all elidable.
    pub elided_fallback_name: Option<String>,
    pub axes: Vec<Axis>,
    pub axis_mappings: Option<AxisMappings>,
    /// Names of single locations (the top-level `<labels>`).
    pub location_labels: Vec<LocationLabel>,
    pub rules: Rules,
    pub masters: Vec<Master>,
    /// The variable fonts to build (`<variable-fonts>`). Empty: one font of the whole space.
    pub variable_fonts: Vec<VariableFont>,
    pub instances: Vec<Instance>,
    pub lib: LibDict,
}

/// An `<axis>`: continuous (`minimum`, `maximum`) or discrete (`values`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Axis {
    pub name: String,
    pub tag: String,
    pub default: f64,
    pub hidden: bool,
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
    /// Discrete axis values.
    pub values: Option<Vec<f64>>,
    pub map: Option<Vec<AxisMapping>>,
    pub label_names: Vec<LocalizedString>,
    /// The axis's place in the STAT table (the `ordering` attribute of its `<labels>`).
    pub axis_ordering: Option<u32>,
    pub axis_labels: Vec<AxisLabel>,
}

/// A STAT label: the name of a value or a range on one axis, in user coordinates.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AxisLabel {
    pub name: String,
    pub user_value: f64,
    pub user_minimum: Option<f64>,
    pub user_maximum: Option<f64>,
    /// Whether a style name may leave the label out.
    pub elidable: bool,
    pub older_sibling: bool,
    /// The value of the label it is linked to (Regular to Bold).
    pub linked_user_value: Option<f64>,
    pub label_names: Vec<LocalizedString>,
}

/// The name of one location, in user coordinates (STAT format 4).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocationLabel {
    pub name: String,
    pub elidable: bool,
    pub older_sibling: bool,
    pub label_names: Vec<LocalizedString>,
    pub location: Vec<Dimension>,
}

/// A `<variable-font>`: one font to build from part of the space.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VariableFont {
    pub name: String,
    pub filename: Option<String>,
    pub axis_subsets: Vec<AxisSubset>,
    pub lib: LibDict,
}

/// How much of one axis a variable font has.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AxisSubset {
    /// The axis's name.
    pub name: String,
    pub value: SubsetValue,
}

/// A range or a single value of an axis, in user coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SubsetValue {
    /// A missing end or default is the axis's own.
    Range {
        minimum: Option<f64>,
        default: Option<f64>,
        maximum: Option<f64>,
    },
    Discrete(f64),
}

impl Default for SubsetValue {
    /// The whole axis.
    fn default() -> Self {
        Self::Range {
            minimum: None,
            default: None,
            maximum: None,
        }
    }
}

/// A label in one language.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalizedString {
    pub language: String,
    pub string: String,
}

/// One `<map>` point of an axis: user value to design value.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AxisMapping {
    pub input: f64,
    pub output: f64,
}

/// Designspace 5.1 `<mappings>` (avar2).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AxisMappings {
    pub description: Option<String>,
    pub mappings: Vec<AxisMappingEntry>,
}

/// One avar2 mapping from an input to an output location.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AxisMappingEntry {
    pub description: Option<String>,
    pub input: Vec<Dimension>,
    pub output: Vec<Dimension>,
}

/// The `<rules>` element.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules {
    pub processing: RuleProcessing,
    pub rules: Vec<Rule>,
}

/// When rules apply: at the first or the last substitution feature.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum RuleProcessing {
    #[default]
    First,
    Last,
}

/// norad folds legacy bare `<condition>` elements into one condition set on load.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rule {
    pub name: Option<String>,
    pub condition_sets: Vec<ConditionSet>,
    pub substitutions: Vec<Substitution>,
}

/// One glyph swap of a rule.
#[derive(Clone, Debug, PartialEq)]
pub struct Substitution {
    pub name: Name,
    pub with: Name,
}

/// Conditions that must all hold.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConditionSet {
    pub conditions: Vec<Condition>,
}

/// A range on one axis.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Condition {
    pub name: String,
    pub minimum: Option<f64>,
    pub maximum: Option<f64>,
}

/// A `<source>` element.
#[derive(Clone, Debug, PartialEq)]
pub struct Master {
    pub name: Option<String>,
    pub familyname: Option<String>,
    pub stylename: Option<String>,
    /// The `filename` attribute, verbatim (path of the UFO relative to the designspace).
    pub filename: String,
    /// The UFO it loads.
    pub source: SourceId,
    /// The `layer` attribute resolved to a layer of `source`; `None` when the attribute is
    /// absent (the UFO's default layer).
    pub layer: Option<LayerId>,
    pub localised_family_names: Vec<LocalizedString>,
    pub location: Vec<Dimension>,
}

/// An `<instance>` element.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Instance {
    pub name: Option<String>,
    pub familyname: Option<String>,
    pub stylename: Option<String>,
    pub filename: Option<String>,
    pub postscriptfontname: Option<String>,
    pub stylemapfamilyname: Option<String>,
    pub stylemapstylename: Option<String>,
    /// The [`LocationLabel`] that gives the location; `location` is then empty.
    pub location_label: Option<String>,
    pub localised_style_names: Vec<LocalizedString>,
    pub localised_family_names: Vec<LocalizedString>,
    pub localised_style_map_style_names: Vec<LocalizedString>,
    pub localised_style_map_family_names: Vec<LocalizedString>,
    pub location: Vec<Dimension>,
    pub lib: LibDict,
}

/// One axis coordinate of a location.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dimension {
    pub name: String,
    pub uservalue: Option<f64>,
    pub xvalue: Option<f64>,
    pub yvalue: Option<f64>,
}
