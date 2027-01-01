//! The masters of a font and how much each counts at one location.

use std::collections::BTreeMap;

use tf_model::{Designspace, Dimension, Font, LayerId};

use crate::InterpError;
use crate::axes::{AxisValue, locate};
use crate::compat::master_layers;
use crate::model::VariationModel;

/// The masters of a font, weighted for a target location.
pub(crate) struct Masters {
    /// The layer of each master, in the designspace's order.
    pub(crate) layers: Vec<LayerId>,
    /// Index of the master at the default location.
    pub(crate) default: usize,
    /// The target on each axis, in axis order.
    pub(crate) target: Vec<AxisValue>,
    locations: Vec<Vec<f64>>,
    /// Most values are in the same masters, so the weights are kept per set of masters.
    known: BTreeMap<Vec<usize>, Vec<f64>>,
}

impl Masters {
    pub(crate) fn new(
        font: &Font,
        designspace: &Designspace,
        target: &[Dimension],
    ) -> Result<Self, InterpError> {
        let locations = designspace
            .masters
            .iter()
            .map(|master| Ok(normal(&locate(designspace, &master.location)?)))
            .collect::<Result<Vec<_>, InterpError>>()?;
        Ok(Self {
            layers: master_layers(font),
            default: locations
                .iter()
                .position(|l| l.iter().all(|v| *v == 0.0))
                .ok_or(InterpError::NoDefaultMaster)?,
            target: locate(designspace, target)?,
            locations,
            known: BTreeMap::new(),
        })
    }

    /// Pairs the value of each master with its weight, without the masters that do not count.
    pub(crate) fn weigh<T: Copy>(
        &mut self,
        values: &[(usize, T)],
    ) -> Result<Vec<(f64, T)>, InterpError> {
        let masters: Vec<usize> = values.iter().map(|(master, _)| *master).collect();
        if !self.known.contains_key(&masters) {
            let at: Vec<&[f64]> = masters.iter().map(|m| &*self.locations[*m]).collect();
            let weights = VariationModel::new(&at)?.weights(&normal(&self.target));
            self.known.insert(masters.clone(), weights);
        }
        let weights = self.known[&masters].iter().zip(values);
        Ok(weights
            .filter(|(weight, _)| **weight != 0.0)
            .map(|(weight, (_, value))| (*weight, *value))
            .collect())
    }
}

fn normal(location: &[AxisValue]) -> Vec<f64> {
    location.iter().map(|value| value.normal).collect()
}

/// The weighted sum of one number of every value.
pub(crate) fn sum<T: Copy>(values: &[(f64, T)], number: impl Fn(T) -> f64) -> f64 {
    values.iter().map(|(w, value)| w * number(*value)).sum()
}
