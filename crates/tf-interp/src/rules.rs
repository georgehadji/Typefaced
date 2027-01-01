//! Designspace rules at a location. A static font has no substitutions by location, so a glyph
//! and its substitute trade places: everything except name and code points.

use std::collections::{BTreeMap, BTreeSet};

use tf_model::{Designspace, GlyphLayer, Groups, Kerning, Name, Rule};

use crate::InterpError;
use crate::axes::AxisValue;

/// Which glyphs change places.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Swaps {
    /// Glyph → the glyph whose drawing it gets.
    source: BTreeMap<Name, Name>,
    /// Glyph → the glyph that gets its drawing.
    place: BTreeMap<Name, Name>,
}

impl Swaps {
    /// The swaps of the rules that hold at `target`. `exists` says whether the font has a
    /// glyph. As in a variable font, each rule applies to what the rules before it gave.
    pub(crate) fn new(
        designspace: &Designspace,
        target: &[AxisValue],
        exists: impl Fn(&Name) -> bool,
    ) -> Result<Self, InterpError> {
        let mut rules = Vec::new();
        for rule in &designspace.rules.rules {
            if holds(rule, designspace, target)? {
                rules.push(rule);
            }
        }
        let names: BTreeSet<&Name> = rules
            .iter()
            .flat_map(|rule| rule.substitutions.iter().map(|sub| &sub.name))
            .filter(|name| exists(name))
            .collect();
        let mut swaps = Self::default();
        for name in names {
            let with = rules.iter().fold(name, |name, rule| {
                let sub = rule.substitutions.iter().find(|sub| sub.name == *name);
                sub.map_or(name, |sub| &sub.with)
            });
            if with == name {
                continue;
            }
            let glyph = || with.as_str().to_owned();
            if !exists(with) {
                return Err(InterpError::MissingSubstitute { glyph: glyph() });
            }
            if swaps.place.insert(with.clone(), name.clone()).is_some() {
                return Err(InterpError::SharedSubstitute { glyph: glyph() });
            }
            swaps.source.insert(name.clone(), with.clone());
        }
        // A substitute that is not replaced itself gets the drawing its chain leaves over.
        let free: Vec<Name> = swaps
            .place
            .keys()
            .filter(|name| !swaps.source.contains_key(*name))
            .cloned()
            .collect();
        for name in free {
            let mut left_over = &name;
            while let Some(earlier) = swaps.place.get(left_over) {
                left_over = earlier;
            }
            let left_over = left_over.clone();
            swaps.source.insert(name.clone(), left_over.clone());
            swaps.place.insert(left_over, name);
        }
        Ok(swaps)
    }

    /// Moves the drawings. A component follows the drawing it refers to, so composites that no
    /// rule names keep their look.
    pub(crate) fn glyphs(&self, glyphs: &mut [(Name, GlyphLayer)]) {
        let drawings: BTreeMap<Name, GlyphLayer> = glyphs
            .iter()
            .filter(|(name, _)| self.place.contains_key(name))
            .cloned()
            .collect();
        for (name, layer) in glyphs {
            if let Some(drawing) = self.source.get(name).and_then(|from| drawings.get(from)) {
                let codepoints = std::mem::take(&mut layer.codepoints);
                *layer = GlyphLayer {
                    codepoints,
                    ..drawing.clone()
                };
            }
            for component in &mut layer.components {
                self.follow(&mut component.base);
            }
        }
    }

    /// Kerning belongs to the drawing too, through its pairs and its groups.
    pub(crate) fn kerning(&self, kerning: &mut Kerning, groups: &mut Groups) {
        if self.place.is_empty() {
            return;
        }
        *kerning = std::mem::take(kerning)
            .into_iter()
            .map(|((mut left, mut right), value)| {
                self.follow(&mut left);
                self.follow(&mut right);
                ((left, right), value)
            })
            .collect();
        *groups = std::mem::take(groups)
            .into_iter()
            .map(|(group, mut glyphs)| {
                glyphs.iter_mut().for_each(|glyph| self.follow(glyph));
                (group, glyphs)
            })
            .collect();
    }

    fn follow(&self, name: &mut Name) {
        if let Some(place) = self.place.get(name) {
            *name = place.clone();
        }
    }
}

/// Whether one condition set of the rule holds. A set without conditions always does.
fn holds(
    rule: &Rule,
    designspace: &Designspace,
    target: &[AxisValue],
) -> Result<bool, InterpError> {
    for set in &rule.condition_sets {
        let mut all = true;
        for condition in &set.conditions {
            let mut axes = designspace.axes.iter().zip(target);
            let (_, value) = axes
                .find(|(axis, _)| axis.name == condition.name)
                .ok_or_else(|| InterpError::UnknownAxis {
                    axis: condition.name.clone(),
                })?;
            all &= condition.minimum.is_none_or(|min| value.design >= min)
                && condition.maximum.is_none_or(|max| value.design <= max);
        }
        if all {
            return Ok(true);
        }
    }
    Ok(false)
}
