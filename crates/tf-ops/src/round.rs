//! Rounding to whole font units.

use tf_model::{Font, GlyphLayer};

use crate::{Changed, OpError, edit_layers};

/// Rounds points, anchors, component offsets and advances to whole units, as OpenType tools
/// do (`floor(v + 0.5)`). Point types and the other parts of a component's transform stay.
pub fn round(font: &Font) -> Result<Changed, OpError> {
    edit_layers(font, |_, _, layer| Ok(Some(rounded(layer))))
}

fn rounded(layer: &GlyphLayer) -> GlyphLayer {
    let mut layer = layer.clone();
    let points = layer.contours.iter_mut().flat_map(|c| &mut c.points);
    let points = points.flat_map(|p| [&mut p.x, &mut p.y]);
    let anchors = layer.anchors.iter_mut().flat_map(|a| [&mut a.x, &mut a.y]);
    let offsets = layer
        .components
        .iter_mut()
        .flat_map(|c| [&mut c.transform.x_offset, &mut c.transform.y_offset]);
    for value in points
        .chain(anchors)
        .chain(offsets)
        .chain([&mut layer.width, &mut layer.height])
    {
        // A value this large has no fraction, and adding 0.5 could change it.
        if value.abs() < 2f64.powi(52) {
            *value = (*value + 0.5).floor();
        }
    }
    layer
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fonts::{component, coords, get, id, layer, one_layer, square};
    use tf_model::{Anchor, Contour, Point, PointKind, Transform};

    #[test]
    fn rounding_moves_coordinates_and_keeps_everything_else() {
        let kinds = [
            PointKind::Curve,
            PointKind::OffCurve,
            PointKind::OffCurve,
            PointKind::Curve,
            PointKind::OffCurve,
            PointKind::QCurve,
            PointKind::Line,
        ];
        let mut contour = Contour::new(kinds.map(|k| Point::new(0.5, -0.5, k)).to_vec());
        contour.points[0].smooth = true;
        let transform = Transform {
            x_scale: 0.75,
            x_offset: 1.5,
            y_offset: -1.6,
            ..Transform::default()
        };
        let mut data = layer(vec![contour], vec![component("b", transform)]);
        data.width = 500.4;
        data.anchors.push(Anchor {
            x: 249.5,
            y: -2.5,
            name: None,
            color: None,
            identifier: None,
            lib: None,
        });
        let font = one_layer(vec![
            ("a", data),
            ("b", layer(vec![square(0.0, 0.0, 10.0)], vec![])),
        ]);

        let out = round(&font).unwrap();

        assert_eq!(out.glyphs, [id(&font, "a")]);
        let a = get(&out.font, "a");
        let points = &a.contours[0].points;
        assert!(points.iter().all(|p| (p.x, p.y) == (1.0, 0.0)));
        assert!(points.iter().map(|p| p.kind).eq(kinds));
        assert!(points[0].smooth);
        let t = a.components[0].transform;
        assert_eq!((t.x_scale, t.x_offset, t.y_offset), (0.75, 2.0, -2.0));
        assert_eq!(
            (a.width, a.anchors[0].x, a.anchors[0].y),
            (500.0, 250.0, -2.0)
        );
        assert_eq!(coords(&get(&out.font, "b").contours[0])[2], (10.0, 10.0));
    }

    #[test]
    fn huge_values_do_not_change() {
        let odd = 2f64.powi(53) - 1.0;
        let font = one_layer(vec![("a", layer(vec![square(odd, 0.0, 0.0)], vec![]))]);
        assert!(round(&font).unwrap().glyphs.is_empty());
    }
}
