//! The rules both the preflight and the compiler adapter apply: what a font file cannot hold,
//! and what would crash fontc 3.0.0 or make it write another font than the source describes.
//!
//! They look at plain data, a [`Project`], which each caller fills from what it has: the
//! preflight from a [`tf_model::Font`], `tf-compile` from the files fontc will read (which may
//! hold numbers a model refuses, such as NaN).

mod components;
mod graph;
mod numbers;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use kurbo::Affine;

pub use components::components;
pub use graph::{Extent, Loop, Measured, Node, measure};
pub use numbers::numbers;
pub(crate) use numbers::{Reach, reaches};

/// One master as fontc reads it: a UFO, or one layer of it.
#[derive(Clone, Debug, Default)]
pub struct Master {
    /// What messages call it: a name or a path.
    pub label: String,
    pub glyphs: BTreeMap<String, Glyph>,
    /// `None` for a source that is only a layer: fontc reads metrics and kerning from the
    /// others.
    pub font: Option<FontData>,
}

/// The numbers of a glyph in one master.
#[derive(Clone, Debug, Default)]
pub struct Glyph {
    pub width: f64,
    pub height: f64,
    /// The y in `public.verticalOrigin`.
    pub vertical_origin: Option<f64>,
    /// The points of all contours.
    pub points: Vec<(f64, f64)>,
    pub anchors: Vec<(Option<String>, (f64, f64))>,
    /// The base glyphs and their transforms.
    pub components: Vec<(String, Affine)>,
}

/// The font-wide numbers of a master.
#[derive(Clone, Debug, Default)]
pub struct FontData {
    /// The numbers under each `fontinfo.plist` key: one, or those of a list. For
    /// `openTypeGaspRangeRecords` the `rangeMaxPPEM` of every record.
    pub info: BTreeMap<String, Vec<f64>>,
    /// First side, second side, value.
    pub kerning: Vec<(String, String, f64)>,
}

/// What the rules look at.
#[derive(Clone, Debug)]
pub struct Project {
    /// The sources of a designspace, or the one UFO; each pair of UFO and layer once.
    pub(crate) masters: Vec<Master>,
    /// The master whose glyph set and font-wide values the font gets. `None` when no source is
    /// at the default location; fontc refuses such a designspace.
    pub(crate) default: Option<usize>,
    /// The glyphs fontc compiles, by name: those of the default master. It ignores any other.
    pub(crate) glyphs: Glyphs,
    /// How these glyphs use each other, over all masters.
    pub(crate) components: Measured,
}

/// One problem, which stops an export.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// Index of the master.
    pub master: usize,
    /// The glyph with the problem, if it is in a glyph.
    pub glyph: Option<String>,
    /// What is wrong.
    pub problem: String,
    /// What the user can do about it.
    pub fix: String,
}

/// Glyph names with their numbers in [`Project::components`].
#[derive(Clone, Debug, Default)]
pub(crate) struct Glyphs {
    names: Vec<String>,
    index: HashMap<String, usize>,
}

impl Glyphs {
    pub(crate) fn name(&self, index: usize) -> Option<&str> {
        self.names.get(index).map(String::as_str)
    }

    pub(crate) fn index(&self, name: &str) -> Option<usize> {
        self.index.get(name).copied()
    }
}

impl Project {
    /// `default` is the index of the master at the default location, if there is one.
    pub fn new(masters: Vec<Master>, default: Option<usize>) -> Self {
        let exporting = match default.and_then(|index| masters.get(index)) {
            Some(master) => std::slice::from_ref(master),
            None => &masters,
        };
        let names: BTreeSet<&String> = exporting.iter().flat_map(|m| m.glyphs.keys()).collect();
        let names: Vec<String> = names.into_iter().cloned().collect();
        let index = names.iter().cloned().zip(0..).collect();
        let glyphs = Glyphs { names, index };
        let components = measure(component_nodes(&masters, &glyphs));
        Self {
            masters,
            default,
            glyphs,
            components,
        }
    }

    /// Every glyph fontc compiles, in every master that has it.
    pub(crate) fn glyph_layers(&self) -> impl Iterator<Item = (usize, &str, &Glyph)> {
        self.masters.iter().enumerate().flat_map(|(index, master)| {
            self.glyphs.names.iter().filter_map(move |name| {
                let glyph = master.glyphs.get(name)?;
                Some((index, name.as_str(), glyph))
            })
        })
    }
}

/// The component graph over all masters. fontc follows the components of every master, so a
/// loop that only two masters together close counts too. A glyph gets the most points, and the
/// most uses of each base, that it has in any master.
fn component_nodes(masters: &[Master], glyphs: &Glyphs) -> Vec<Node> {
    let node = |name: &String| {
        let mut own = 0;
        let mut uses: BTreeMap<usize, u64> = BTreeMap::new();
        for glyph in masters.iter().filter_map(|m| m.glyphs.get(name)) {
            own = own.max(glyph.points.len() as u64);
            let mut here: BTreeMap<usize, u64> = BTreeMap::new();
            for (base, _) in &glyph.components {
                if let Some(base) = glyphs.index(base) {
                    *here.entry(base).or_default() += 1;
                }
            }
            for (base, count) in here {
                let most = uses.entry(base).or_default();
                *most = count.max(*most);
            }
        }
        Node {
            own,
            uses: uses.into_iter().collect(),
        }
    };
    glyphs.names.iter().map(node).collect()
}
