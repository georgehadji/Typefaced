//! Locations: user to design values through the axis `<map>` (avar), then to normalised
//! values, −1 to 1 with 0 at the default, one per axis in axis order.

use tf_model::{Axis, Designspace, Dimension};

use crate::InterpError;

/// `location` in normalised coordinates. An axis it does not name is at its default.
pub(crate) fn normalise(
    designspace: &Designspace,
    location: &[Dimension],
) -> Result<Vec<f64>, InterpError> {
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
        .map(|axis| normalise_axis(axis, location.iter().find(|d| d.name == axis.name)))
        .collect()
}

fn normalise_axis(axis: &Axis, value: Option<&Dimension>) -> Result<f64, InterpError> {
    let name = || axis.name.clone();
    if axis.values.is_some() {
        return Err(InterpError::DiscreteAxis { axis: name() });
    }
    let default = to_design(axis, axis.default);
    let minimum = to_design(axis, axis.minimum.unwrap_or(axis.default));
    let maximum = to_design(axis, axis.maximum.unwrap_or(axis.default));
    if !(minimum <= default && default <= maximum) {
        return Err(InterpError::InvalidAxis { axis: name() });
    }
    let Some(value) = value else { return Ok(0.0) };
    if value.yvalue.is_some_and(|y| Some(y) != value.xvalue) {
        return Err(InterpError::Anisotropic { axis: name() });
    }
    let design = value
        .xvalue
        .or_else(|| value.uservalue.map(|user| to_design(axis, user)))
        .unwrap_or(default);
    if !(minimum..=maximum).contains(&design) {
        return Err(InterpError::OutOfRange { axis: name() });
    }
    Ok(if design < default {
        (design - default) / (default - minimum)
    } else if design > default {
        (design - default) / (maximum - default)
    } else {
        0.0
    })
}

/// The design value of a user value: piecewise linear between the `<map>` points. Beyond the
/// first or last point it keeps that point's offset.
fn to_design(axis: &Axis, user: f64) -> f64 {
    let mut points = axis.map.clone().unwrap_or_default();
    points.sort_by(|a, b| a.input.total_cmp(&b.input));
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return user;
    };
    if user <= first.input {
        return user + (first.output - first.input);
    }
    if user >= last.input {
        return user + (last.output - last.input);
    }
    points
        .windows(2)
        .find(|pair| user < pair[1].input)
        .map_or(user, |pair| {
            let t = (user - pair[0].input) / (pair[1].input - pair[0].input);
            pair[0].output + t * (pair[1].output - pair[0].output)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tf_model::{AxisMapping, AxisMappingEntry, AxisMappings};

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
