//! The OpenType variation model (*OpenType Font Variations Overview*): one region per master,
//! and how much each master counts at a location.
//!
//! The order of the masters and the way regions shrink around earlier masters follow
//! fontTools `varLib.models` (MIT), so an instance matches the variable font built from the
//! same masters.

use std::cmp::{Ordering, Reverse};

use crate::InterpError;

/// A tent on one axis: 0 at `lower` and `upper`, 1 at `peak`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tent {
    lower: f64,
    peak: f64,
    upper: f64,
}

impl Tent {
    fn scalar(self, v: f64) -> f64 {
        if v == self.peak {
            1.0
        } else if v <= self.lower || v >= self.upper {
            0.0
        } else if v < self.peak {
            (v - self.lower) / (self.peak - self.lower)
        } else {
            (self.upper - v) / (self.upper - self.peak)
        }
    }
}

/// One tent per axis; `None` on the axes the region does not depend on.
type Region = Vec<Option<Tent>>;

fn scalar(region: &Region, location: &[f64]) -> f64 {
    let tents = region.iter().zip(location);
    tents
        .filter_map(|(tent, v)| tent.map(|tent| tent.scalar(*v)))
        .product()
}

/// The variation model of a set of masters.
#[derive(Clone, Debug)]
pub(crate) struct VariationModel {
    /// Model order: position → index of the master in the caller's order.
    order: Vec<usize>,
    regions: Vec<Region>,
    /// `deltas[i][j]`: the scalar of region `j < i` at master `i`.
    deltas: Vec<Vec<f64>>,
}

impl VariationModel {
    /// A model of masters at these normalised locations, which all have the same axes. One
    /// must be the origin, and no two may be equal.
    pub(crate) fn new(locations: &[&[f64]]) -> Result<Self, InterpError> {
        if !locations.iter().any(|l| l.iter().all(|v| *v == 0.0)) {
            return Err(InterpError::NoDefaultMaster);
        }
        let order = model_order(locations);
        let sorted: Vec<&[f64]> = order.iter().map(|i| locations[*i]).collect();
        if sorted.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(InterpError::DuplicateLocation);
        }
        let mut regions: Vec<Region> = Vec::with_capacity(sorted.len());
        let mut deltas = Vec::with_capacity(sorted.len());
        for location in &sorted {
            let mut region = widest_region(location);
            for earlier in &regions {
                shrink(&mut region, earlier);
            }
            deltas.push(regions.iter().map(|r| scalar(r, location)).collect());
            regions.push(region);
        }
        Ok(Self {
            order,
            regions,
            deltas,
        })
    }

    /// What to multiply each master's value by, in the caller's order, to get the value at
    /// `location`. At a master's own location its weight is exactly 1 and the others are 0.
    pub(crate) fn weights(&self, location: &[f64]) -> Vec<f64> {
        let mut weights: Vec<f64> = self.regions.iter().map(|r| scalar(r, location)).collect();
        // Region `i` scales a delta: master `i` minus what the earlier regions give there.
        for (i, deltas) in self.deltas.iter().enumerate().rev() {
            let weight = weights[i];
            for (earlier, delta) in weights.iter_mut().zip(deltas) {
                *earlier -= weight * delta;
            }
        }
        let mut by_master = vec![0.0; weights.len()];
        for (master, weight) in self.order.iter().zip(weights) {
            by_master[*master] = weight;
        }
        by_master
    }
}

/// Masters by how many axes they are off the default on, fewest first; then those that share
/// the most values with single-axis masters; then by axis, side and distance.
fn model_order(locations: &[&[f64]]) -> Vec<usize> {
    let used = |l: &[f64]| -> Vec<usize> { (0..l.len()).filter(|a| l[*a] != 0.0).collect() };
    let on_axis: Vec<(usize, f64)> = locations
        .iter()
        .filter_map(|l| match used(l)[..] {
            [axis] => Some((axis, l[axis])),
            _ => None,
        })
        .collect();
    let key = |l: &[f64]| {
        let axes = used(l);
        let shared = axes.iter().filter(|a| on_axis.contains(&(**a, l[**a])));
        let shared = Reverse(shared.count());
        let sides: Vec<bool> = axes.iter().map(|a| l[*a] > 0.0).collect();
        (axes.len(), shared, axes, sides)
    };
    let distances = |l: &[f64]| -> Vec<f64> { l.iter().map(|v| v.abs()).collect() };
    let mut order: Vec<usize> = (0..locations.len()).collect();
    order.sort_by(|a, b| {
        let (a, b) = (locations[*a], locations[*b]);
        key(a).cmp(&key(b)).then_with(|| {
            distances(a)
                .partial_cmp(&distances(b))
                .unwrap_or(Ordering::Equal)
        })
    });
    order
}

/// From the default to the end of each axis that `location` uses.
fn widest_region(location: &[f64]) -> Region {
    let tent = |&peak: &f64| match peak {
        0.0 => None,
        peak if peak > 0.0 => Some(Tent {
            lower: 0.0,
            peak,
            upper: 1.0,
        }),
        peak => Some(Tent {
            lower: -1.0,
            peak,
            upper: 0.0,
        }),
    };
    location.iter().map(tent).collect()
}

/// Cuts `region` at the peak of an `earlier` region inside it, on the axis (or equal axes)
/// where that removes the least.
fn shrink(region: &mut Region, earlier: &Region) {
    let pairs = || region.iter().zip(earlier);
    if pairs().any(|(a, b)| a.is_some() != b.is_some()) {
        return;
    }
    let tents = || {
        pairs()
            .enumerate()
            .filter_map(|(axis, (a, b))| Some((axis, (*a)?, (*b)?.peak)))
    };
    if tents().any(|(_, t, cut)| cut != t.peak && !(t.lower < cut && cut < t.upper)) {
        return;
    }
    let cuts: Vec<(usize, Tent, f64)> = tents()
        .filter_map(|(axis, tent, cut)| match cut.partial_cmp(&tent.peak)? {
            Ordering::Less => {
                let kept = (cut - tent.peak) / (tent.lower - tent.peak);
                Some((axis, Tent { lower: cut, ..tent }, kept))
            }
            Ordering::Greater => {
                let kept = (cut - tent.peak) / (tent.upper - tent.peak);
                Some((axis, Tent { upper: cut, ..tent }, kept))
            }
            Ordering::Equal => None,
        })
        .collect();
    let most = cuts.iter().map(|c| c.2).fold(0.0, f64::max);
    for (axis, tent, kept) in cuts {
        if kept == most {
            region[axis] = Some(tent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn weights(masters: &[&[f64]], location: &[f64]) -> Vec<f64> {
        VariationModel::new(masters).unwrap().weights(location)
    }

    #[test]
    fn three_masters_on_one_axis_interpolate_on_each_side() {
        let masters: [&[f64]; 3] = [&[-1.0], &[0.0], &[1.0]];
        assert_eq!(weights(&masters, &[-0.25]), [0.25, 0.75, 0.0]);
        assert_eq!(weights(&masters, &[0.5]), [0.0, 0.5, 0.5]);
    }

    #[test]
    fn an_intermediate_master_splits_its_side() {
        let masters: [&[f64]; 3] = [&[0.0], &[1.0], &[0.5]];
        assert_eq!(weights(&masters, &[0.25]), [0.5, 0.0, 0.5]);
        assert_eq!(weights(&masters, &[0.75]), [0.0, 0.5, 0.5]);
    }

    #[test]
    fn a_master_off_the_corner_adds_to_the_single_axis_masters() {
        let masters: [&[f64]; 4] = [&[0.0, 0.0], &[1.0, 0.0], &[0.0, 1.0], &[0.5, 1.0]];
        // Spec: at (0.25, 0.5) the scalars are 0.25 (x), 0.5 (y) and 0.5 * 0.5 = 0.25 for the
        // tent 0..0.5..1 by 0..1..1. The delta of master 3 is m3 - m0 - 0.5 (m1 - m0)
        // - (m2 - m0), so m1 gets 0.25 - 0.125, m2 0.5 - 0.25, and m0 the rest.
        assert_eq!(weights(&masters, &[0.25, 0.5]), [0.375, 0.125, 0.25, 0.25]);
        // Its region is back to 0 at the corner, so there the axes just add up.
        assert_eq!(weights(&masters, &[1.0, 1.0]), [-1.0, 1.0, 1.0, 0.0]);
    }

    #[test]
    fn masters_need_a_default_and_distinct_locations() {
        let none = VariationModel::new(&[&[1.0]]);
        assert_eq!(none.unwrap_err(), InterpError::NoDefaultMaster);
        let twice = VariationModel::new(&[&[1.0], &[0.0], &[1.0]]);
        assert_eq!(twice.unwrap_err(), InterpError::DuplicateLocation);
    }

    #[test]
    fn regions_reach_the_end_of_the_axis_not_the_outermost_master() {
        let masters: [&[f64]; 3] = [&[0.0], &[0.25], &[0.5]];
        // Past the last master its region falls back to 0 at the end of the axis.
        assert_eq!(weights(&masters, &[0.75]), [0.5, 0.0, 0.5]);
        assert_eq!(weights(&masters, &[1.0]), [1.0, 0.0, 0.0]);
    }
}
