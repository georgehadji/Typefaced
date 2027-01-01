//! Locations: user to design values through the axis `<map>` (avar), then to normalised
//! values, −1 to 1 with 0 at the default, one per axis in axis order.

use tf_model::{Axis, Designspace, Dimension};

use crate::InterpError;

/// A place on one axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AxisValue {
    pub(crate) user: f64,
    pub(crate) design: f64,
    /// −1 to 1, with 0 at the default.
    pub(crate) normal: f64,
}

/// `location` on every axis, in axis order. An axis it does not name is at its default.
pub(crate) fn locate(
    designspace: &Designspace,
    location: &[Dimension],
) -> Result<Vec<AxisValue>, InterpError> {
    if designspace
        .axis_mappings
        .as_ref()
        .is_some_and(|m| !m.mappings.is_empty())
    {
        return Err(InterpError::AxisMappings);
    }
    if let Some(unknown) = location
        .iter()
        .find(|d| designspace.axes.iter().all(|a| a.name != d.name))
    {
        return Err(InterpError::UnknownAxis {
            axis: unknown.name.clone(),
        });
    }
    designspace
        .axes
        .iter()
        .map(|axis| locate_on(axis, location.iter().find(|d| d.name == axis.name)))
        .collect()
}

fn locate_on(axis: &Axis, value: Option<&Dimension>) -> Result<AxisValue, InterpError> {
    let name = || axis.name.clone();
    if axis.values.is_some() {
        return Err(InterpError::DiscreteAxis { axis: name() });
    }
    let map: Vec<(f64, f64)> = axis
        .map
        .iter()
        .flatten()
        .map(|m| (m.input, m.output))
        .collect();
    let default = through(&map, axis.default);
    let minimum = through(&map, axis.minimum.unwrap_or(axis.default));
    let maximum = through(&map, axis.maximum.unwrap_or(axis.default));
    if !(minimum <= default && default <= maximum) {
        return Err(InterpError::InvalidAxis { axis: name() });
    }
    let value = value.cloned().unwrap_or_default();
    if value.yvalue.is_some_and(|y| Some(y) != value.xvalue) {
        return Err(InterpError::Anisotropic { axis: name() });
    }
    let (user, design) = match (value.xvalue, value.uservalue) {
        (Some(design), _) => {
            let back: Vec<(f64, f64)> = map.iter().map(|(user, design)| (*design, *user)).collect();
            (through(&back, design), design)
        }
        (None, Some(user)) => (user, through(&map, user)),
        (None, None) => (axis.default, default),
    };
    if !(minimum..=maximum).contains(&design) {
        return Err(InterpError::OutOfRange { axis: name() });
    }
    let normal = if design < default {
        (design - default) / (default - minimum)
    } else if design > default {
        (design - default) / (maximum - default)
    } else {
        0.0
    };
    Ok(AxisValue {
        user,
        design,
        normal,
    })
}

/// `value` through a piecewise linear map. Beyond its first or last point the map keeps that
/// point's offset.
pub(crate) fn through(map: &[(f64, f64)], value: f64) -> f64 {
    let mut points = map.to_vec();
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return value;
    };
    if value <= first.0 {
        return value + (first.1 - first.0);
    }
    if value >= last.0 {
        return value + (last.1 - last.0);
    }
    points
        .windows(2)
        .find(|pair| value < pair[1].0)
        .map_or(value, |pair| {
            let t = (value - pair[0].0) / (pair[1].0 - pair[0].0);
            pair[0].1 + t * (pair[1].1 - pair[0].1)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tf_model::{AxisMapping, AxisMappingEntry, AxisMappings};

    fn normalise(designspace: &Designspace, at: &[Dimension]) -> Result<Vec<f64>, InterpError> {
        Ok(locate(designspace, at)?.iter().map(|v| v.normal).collect())
    }

    fn axis() -> Axis {
        let map = [(100.0, 20.0), (400.0, 80.0), (700.0, 180.0)];
        Axis {
            name: "Weight".into(),
            minimum: Some(100.0),
            default: 400.0,
            maximum: Some(700.0),
            map: Some(
                map.into_iter()
                    .map(|(input, output)| AxisMapping { input, output })
                    .collect(),
            ),
            ..Axis::default()
        }
    }

    fn at(axis: &Axis, uservalue: Option<f64>, xvalue: Option<f64>) -> Result<f64, InterpError> {
        let designspace = Designspace {
            axes: vec![axis.clone()],
            ..Designspace::default()
        };
        let location = Dimension {
            name: "Weight".into(),
            uservalue,
            xvalue,
            yvalue: None,
        };
        normalise(&designspace, &[location]).map(|l| l[0])
    }

    #[test]
    fn user_values_go_through_the_map_and_design_values_do_not() {
        // User 250 is halfway from 100 to 400, so design 50; user 550 is design 130.
        for (user, design, expected) in [
            (100.0, 20.0, -1.0),
            (250.0, 50.0, -0.5),
            (400.0, 80.0, 0.0),
            (550.0, 130.0, 0.5),
            (700.0, 180.0, 1.0),
        ] {
            assert_eq!(at(&axis(), Some(user), None), Ok(expected));
            assert_eq!(at(&axis(), None, Some(design)), Ok(expected));
        }
        assert_eq!(at(&axis(), None, None), Ok(0.0));
    }

    #[test]
    fn design_values_go_back_through_the_map() {
        let designspace = Designspace {
            axes: vec![axis()],
            ..Designspace::default()
        };
        let at = Dimension {
            name: "Weight".into(),
            xvalue: Some(130.0),
            ..Dimension::default()
        };
        assert_eq!(locate(&designspace, &[at]).unwrap()[0].user, 550.0);
        assert_eq!(locate(&designspace, &[]).unwrap()[0].user, 400.0);
    }

    #[test]
    fn a_map_bends_the_axis() {
        // Without the middle point user 400 would be design 100.
        let mut bent = axis();
        bent.map.as_mut().unwrap().swap(0, 2);
        bent.map.as_mut().unwrap()[1].input = 300.0;
        // Default 400 is a quarter of the way from 300 to 700: 80 + 25.
        assert_eq!(at(&bent, None, Some(105.0)), Ok(0.0));
        assert_eq!(at(&bent, Some(300.0), None), Ok(-25.0 / 85.0));
    }

    #[test]
    fn locations_outside_the_axis_are_refused() {
        let out = Err(InterpError::OutOfRange {
            axis: "Weight".into(),
        });
        assert_eq!(at(&axis(), Some(99.0), None), out);
        assert_eq!(at(&axis(), Some(701.0), None), out);
        assert_eq!(at(&axis(), None, Some(f64::NAN)), out);
        let mut plain = axis();
        plain.map = None;
        plain.minimum = None;
        assert_eq!(at(&plain, None, Some(399.0)), out);
        assert_eq!(at(&plain, None, Some(550.0)), Ok(0.5));
    }

    #[test]
    fn what_cannot_be_normalised_is_refused() {
        let name = || "Weight".to_owned();
        let mut discrete = axis();
        discrete.values = Some(vec![0.0, 1.0]);
        assert_eq!(
            at(&discrete, None, None),
            Err(InterpError::DiscreteAxis { axis: name() })
        );
        let mut reversed = axis();
        reversed.map.as_mut().unwrap()[0].output = 200.0;
        assert_eq!(
            at(&reversed, None, None),
            Err(InterpError::InvalidAxis { axis: name() })
        );

        let mut designspace = Designspace {
            axes: vec![axis()],
            ..Designspace::default()
        };
        let mut location = Dimension {
            name: name(),
            xvalue: Some(80.0),
            yvalue: Some(81.0),
            uservalue: None,
        };
        assert_eq!(
            normalise(&designspace, std::slice::from_ref(&location)),
            Err(InterpError::Anisotropic { axis: name() })
        );
        location.name = "Width".into();
        assert_eq!(
            normalise(&designspace, &[location]),
            Err(InterpError::UnknownAxis {
                axis: "Width".into()
            })
        );
        designspace.axis_mappings = Some(AxisMappings::default());
        assert_eq!(normalise(&designspace, &[]), Ok(vec![0.0]));
        designspace.axis_mappings = Some(AxisMappings {
            mappings: vec![AxisMappingEntry::default()],
            ..AxisMappings::default()
        });
        assert_eq!(normalise(&designspace, &[]), Err(InterpError::AxisMappings));
    }
}
