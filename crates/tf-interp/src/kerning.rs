//! Kerning of an instance, over the union of the masters' pairs.

use std::collections::{BTreeMap, BTreeSet};

use tf_model::{Groups, Kerning, Name};

use crate::InterpError;
use crate::masters::{Masters, sum};

/// Interpolates every pair that a master has. Where a master lacks a pair, its value there is
/// what the pair gets from its groups, as in the UFO kerning lookup, or 0.
pub(crate) fn kerning(
    kernings: &[(usize, &Kerning)],
    groups: &Groups,
    masters: &mut Masters,
) -> Result<Kerning, InterpError> {
    let (first, second) = (
        sides(groups, "public.kern1."),
        sides(groups, "public.kern2."),
    );
    let pairs: BTreeSet<&(Name, Name)> = kernings.iter().flat_map(|(_, k)| k.keys()).collect();
    let mut out = Kerning::new();
    for pair in pairs {
        let (left, right) = pair;
        let groups = (first.get(left), second.get(right));
        let values: Vec<(usize, f64)> = kernings
            .iter()
            .map(|(master, kerning)| (*master, value(kerning, pair, groups)))
            .collect();
        out.insert(pair.clone(), sum(&masters.weigh(&values)?, |v| v));
    }
    Ok(out)
}

/// The kerning group of each glyph on one side.
fn sides<'a>(groups: &'a Groups, prefix: &str) -> BTreeMap<&'a Name, &'a Name> {
    let groups = groups.iter().filter(|(name, _)| name.starts_with(prefix));
    groups
        .flat_map(|(group, glyphs)| glyphs.iter().map(move |glyph| (glyph, group)))
        .collect()
}

fn value(
    kerning: &Kerning,
    (left, right): &(Name, Name),
    (left_group, right_group): (Option<&&Name>, Option<&&Name>),
) -> f64 {
    let get = |left: Option<&Name>, right: Option<&Name>| {
        kerning.get(&(left?.clone(), right?.clone())).copied()
    };
    let (left_group, right_group) = (left_group.copied(), right_group.copied());
    // In a pair with a group the other side can still be a glyph with a group of its own.
    get(Some(left), Some(right))
        .or_else(|| get(Some(left), right_group))
        .or_else(|| get(left_group, Some(right)))
        .or_else(|| get(left_group, right_group))
        .unwrap_or(0.0)
}
