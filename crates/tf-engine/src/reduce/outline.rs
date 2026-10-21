//! Reducers of the outline family: `glyph.setOutline`, `glyph.movePoints`,
//! `glyph.insertPoint`, `glyph.deletePoints`, `glyph.toggleSmooth`, `glyph.transform`.
//!
//! Points are named by their index into the layer's packed outline: the contours' points
//! in order. Every edit keeps the UFO point rules (the model checks them); an edit that
//! would break them, or an index past the last point, fails with `E_INVALID_OUTLINE`.

use std::collections::BTreeSet;

use tf_commands::command::{
    GlyphDeletePoints, GlyphInsertPoint, GlyphMovePoints, GlyphSetOutline, GlyphToggleSmooth,
    GlyphTransform,
};
use tf_commands::{CommandError, ErrorCode};
use tf_model::{Contour, GlyphLayer, PointKind, Transform};

use super::{Reduced, Touched, write_layer};
use crate::document::DocState;
use crate::map;

/// The commands of this family that have a reducer (checked by the dispatch test).
#[cfg(test)]
pub(super) const IMPLEMENTED: &[tf_commands::CommandId] = &[
    tf_commands::CommandId::GlyphSetOutline,
    tf_commands::CommandId::GlyphMovePoints,
    tf_commands::CommandId::GlyphInsertPoint,
    tf_commands::CommandId::GlyphDeletePoints,
    tf_commands::CommandId::GlyphToggleSmooth,
    tf_commands::CommandId::GlyphTransform,
];

/// `glyph.setOutline`: replaces the contours of one layer. The new points have no names,
/// identifiers or libs.
pub(super) fn set_outline(state: &DocState, p: &GlyphSetOutline) -> Result<Reduced, CommandError> {
    p.outline.validate()?;
    let (id, layer) = (map::glyph_id(p.id), map::layer_id(p.layer));
    let (glyph, data) = map::glyph_layer(&state.font, id, layer)?;
    let contours = map::contours(&p.outline);
    if contours == data.contours {
        return Ok(Reduced::unchanged(state));
    }
    let data = GlyphLayer {
        contours,
        ..(**data).clone()
    };
    write_layer(
        state,
        (id, glyph),
        layer,
        data,
        Touched::GlyphLayer(id, layer),
    )
}

/// `glyph.movePoints`: moves points to absolute positions. Touches only the points whose
/// position changed.
pub(super) fn move_points(state: &DocState, p: &GlyphMovePoints) -> Result<Reduced, CommandError> {
    p.validate()?;
    let (id, layer) = (map::glyph_id(p.id), map::layer_id(p.layer));
    let (glyph, data) = map::glyph_layer(&state.font, id, layer)?;
    let mut next = (**data).clone();
    let mut moved = Vec::new();
    // `validate` checked that the indices increase.
    let targets = positions(&data.contours, &p.indices)?;
    let moves = p
        .indices
        .iter()
        .zip(&targets)
        .zip(p.coords.as_chunks::<2>().0);
    for ((&index, &(c, i)), &[x, y]) in moves {
        let point = &mut next.contours[c].points[i];
        if (point.x, point.y) != (x, y) {
            (point.x, point.y) = (x, y);
            moved.push(index);
        }
    }
    if moved.is_empty() {
        return Ok(Reduced::unchanged(state));
    }
    write_layer(
        state,
        (id, glyph),
        layer,
        next,
        Touched::Points(id, layer, moved),
    )
}

/// `glyph.insertPoint`: inserts a point into a contour, before the point at `index`.
pub(super) fn insert_point(
    state: &DocState,
    p: &GlyphInsertPoint,
) -> Result<Reduced, CommandError> {
    p.point.validate()?;
    let (id, layer) = (map::glyph_id(p.id), map::layer_id(p.layer));
    let (glyph, data) = map::glyph_layer(&state.font, id, layer)?;
    let mut next = (**data).clone();
    let contour = next
        .contours
        .get_mut(p.contour as usize)
        .ok_or_else(|| invalid(format!("the layer has no contour {}", p.contour)))?;
    let index = p.index as usize;
    if index > contour.points.len() {
        return Err(invalid(format!(
            "contour {} has {} points; cannot insert at {index}",
            p.contour,
            contour.points.len()
        )));
    }
    let point = map::point(p.point.x, p.point.y, p.point.flags);
    contour.points.insert(index, point);
    write_layer(
        state,
        (id, glyph),
        layer,
        next,
        Touched::GlyphLayer(id, layer),
    )
}

/// `glyph.deletePoints`: deletes points. A contour that loses every point is removed. An
/// open contour that loses its first point starts at the next one, which must be on-curve.
pub(super) fn delete_points(
    state: &DocState,
    p: &GlyphDeletePoints,
) -> Result<Reduced, CommandError> {
    let (id, layer) = (map::glyph_id(p.id), map::layer_id(p.layer));
    let (glyph, data) = map::glyph_layer(&state.font, id, layer)?;
    let targets = located(&data.contours, &p.indices)?;
    if targets.is_empty() {
        return Ok(Reduced::unchanged(state));
    }
    let mut next = (**data).clone();
    // From the back, so the positions still to remove stay valid.
    for &(c, i) in targets.iter().rev() {
        let contour = &mut next.contours[c];
        let was_open = !contour.is_closed();
        contour.points.remove(i);
        if was_open && i == 0 {
            reopen(contour, c)?;
        }
    }
    next.contours.retain(|c| !c.points.is_empty());
    write_layer(
        state,
        (id, glyph),
        layer,
        next,
        Touched::GlyphLayer(id, layer),
    )
}

/// Makes the new first point of an open contour its `move` point (not smooth: no segment
/// comes into it).
fn reopen(contour: &mut Contour, index: usize) -> Result<(), CommandError> {
    match contour.points.first_mut() {
        None => Ok(()),
        Some(first) if first.kind == PointKind::OffCurve => Err(invalid(format!(
            "contour {index} is open and would start with an off-curve point"
        ))),
        Some(first) => {
            first.kind = PointKind::Move;
            first.smooth = false;
            Ok(())
        }
    }
}

/// `glyph.toggleSmooth`: flips the smooth flag of on-curve points.
pub(super) fn toggle_smooth(
    state: &DocState,
    p: &GlyphToggleSmooth,
) -> Result<Reduced, CommandError> {
    let (id, layer) = (map::glyph_id(p.id), map::layer_id(p.layer));
    let (glyph, data) = map::glyph_layer(&state.font, id, layer)?;
    let targets = located(&data.contours, &p.indices)?;
    if targets.is_empty() {
        return Ok(Reduced::unchanged(state));
    }
    let mut next = (**data).clone();
    for (&(c, i), index) in targets.iter().zip(sorted(&p.indices)) {
        let point = &mut next.contours[c].points[i];
        if point.kind == PointKind::OffCurve {
            return Err(invalid(format!(
                "point {index} is off-curve; only on-curve points can be smooth"
            )));
        }
        point.smooth = !point.smooth;
    }
    write_layer(
        state,
        (id, glyph),
        layer,
        next,
        Touched::GlyphLayer(id, layer),
    )
}

/// `glyph.transform`: applies an affine transform to the selected points, components and
/// anchors, or to all of them. Components get the transform composed with their own.
pub(super) fn transform(state: &DocState, p: &GlyphTransform) -> Result<Reduced, CommandError> {
    let matrix = map::model_transform("matrix", &p.matrix)?;
    let (id, layer) = (map::glyph_id(p.id), map::layer_id(p.layer));
    let (glyph, data) = map::glyph_layer(&state.font, id, layer)?;
    let (points, components, anchors) = match &p.selection {
        None => (
            (0..point_count(&data.contours)).map(map::count).collect(),
            (0..data.components.len()).collect(),
            (0..data.anchors.len()).collect(),
        ),
        Some(s) => (
            sorted(&s.points),
            parts(&s.components, data.components.len(), "component")?,
            parts(&s.anchors, data.anchors.len(), "anchor")?,
        ),
    };
    if matrix == Transform::default()
        || points.is_empty() && components.is_empty() && anchors.is_empty()
    {
        return Ok(Reduced::unchanged(state));
    }
    let mut next = (**data).clone();
    for &(c, i) in &positions(&data.contours, &points)? {
        let point = &mut next.contours[c].points[i];
        (point.x, point.y) = finite(apply(&matrix, point.x, point.y))?;
    }
    for &i in &components {
        let component = &mut next.components[i];
        component.transform = compose(&matrix, &component.transform);
        let t = component.transform;
        let values = [
            t.x_scale, t.xy_scale, t.yx_scale, t.y_scale, t.x_offset, t.y_offset,
        ];
        if !values.iter().all(|v| v.is_finite()) {
            return Err(overflow());
        }
    }
    for &i in &anchors {
        let anchor = &mut next.anchors[i];
        (anchor.x, anchor.y) = finite(apply(&matrix, anchor.x, anchor.y))?;
    }
    let touched = if components.is_empty() && anchors.is_empty() {
        Touched::Points(id, layer, points)
    } else {
        Touched::GlyphLayer(id, layer)
    };
    write_layer(state, (id, glyph), layer, next, touched)
}

/// Where `(x, y)` lands under `t`.
pub(super) fn apply(t: &Transform, x: f64, y: f64) -> (f64, f64) {
    (
        t.x_scale * x + t.yx_scale * y + t.x_offset,
        t.xy_scale * x + t.y_scale * y + t.y_offset,
    )
}

/// `outer` after `inner`: the transform that applies `inner` first.
pub(super) fn compose(outer: &Transform, inner: &Transform) -> Transform {
    let (x_offset, y_offset) = apply(outer, inner.x_offset, inner.y_offset);
    Transform {
        x_scale: outer.x_scale * inner.x_scale + outer.yx_scale * inner.xy_scale,
        xy_scale: outer.xy_scale * inner.x_scale + outer.y_scale * inner.xy_scale,
        yx_scale: outer.x_scale * inner.yx_scale + outer.yx_scale * inner.y_scale,
        y_scale: outer.xy_scale * inner.yx_scale + outer.y_scale * inner.y_scale,
        x_offset,
        y_offset,
    }
}

pub(super) fn finite((x, y): (f64, f64)) -> Result<(f64, f64), CommandError> {
    if x.is_finite() && y.is_finite() {
        Ok((x, y))
    } else {
        Err(overflow())
    }
}

fn overflow() -> CommandError {
    CommandError::new(
        ErrorCode::InvalidField,
        "the transform moves a value past the finite range",
    )
}

fn point_count(contours: &[Contour]) -> usize {
    contours.iter().map(|c| c.points.len()).sum()
}

/// `indices` without repeats, increasing.
fn sorted(indices: &[u32]) -> Vec<u32> {
    BTreeSet::from_iter(indices.iter().copied())
        .into_iter()
        .collect()
}

/// The positions of `indices` (any order, repeats allowed), in point order.
fn located(contours: &[Contour], indices: &[u32]) -> Result<Vec<(usize, usize)>, CommandError> {
    positions(contours, &sorted(indices))
}

/// The contour and the position in it of each packed point index of `increasing`, in one
/// pass over the contours.
fn positions(
    contours: &[Contour],
    increasing: &[u32],
) -> Result<Vec<(usize, usize)>, CommandError> {
    map::positions(contours, increasing).ok_or_else(|| {
        invalid(format!(
            "a point index is out of range: the layer has {} points",
            point_count(contours)
        ))
    })
}

/// Component or anchor indices without repeats, increasing; `E_INVALID_FIELD` past `len`.
pub(super) fn parts(indices: &[u32], len: usize, what: &str) -> Result<Vec<usize>, CommandError> {
    sorted(indices)
        .into_iter()
        .map(|index| {
            let i = index as usize;
            if i < len {
                Ok(i)
            } else {
                Err(CommandError::new(
                    ErrorCode::InvalidField,
                    format!("no {what} {index}: the layer has {len}"),
                ))
            }
        })
        .collect()
}

fn invalid(message: String) -> CommandError {
    CommandError::new(ErrorCode::InvalidOutline, message)
}

/// Generators of this family's commands for the history property tests.
#[cfg(test)]
pub(crate) mod testing {
    use proptest::strategy::BoxedStrategy;
    use tf_commands::command::{
        self as dto, GlyphDeletePoints, GlyphInsertPoint, GlyphMovePoints, GlyphSetOutline,
        GlyphToggleSmooth, GlyphTransform,
    };
    use tf_commands::{Command, PackedOutline};
    use tf_geometry::flags;
    use tf_model::Font;

    use crate::reduce::testing::{CommandGen, Pick, family, live_glyph, live_layer};

    pub fn commands() -> BoxedStrategy<CommandGen> {
        family(&[
            set_outline,
            move_points,
            move_points,
            insert_point,
            delete_points,
            toggle_smooth,
            transform,
        ])
    }

    /// A live glyph, one of its layers, and that layer's point count.
    fn target(font: &Font, pick: &Pick) -> (dto::GlyphId, dto::LayerId, u32) {
        let id = live_glyph(font, &pick.a);
        let layer = live_layer(font, id, &pick.b);
        let points = font
            .glyph(id)
            .and_then(|g| g.layers.get(&layer))
            .map_or(0, |l| l.contours.iter().map(|c| c.points.len()).sum());
        (dto::GlyphId(id.0), dto::LayerId(layer.0), points as u32)
    }

    /// A point index picked by the value: valid unless the layer has no points.
    fn index(points: u32, pick: &Pick) -> u32 {
        u32::from(pick.value.unsigned_abs()) % points.max(1)
    }

    /// A triangle, open every second time.
    fn set_outline(font: &Font, pick: &Pick) -> Command {
        let (id, layer, _) = target(font, pick);
        let first = flags::LINE | if pick.value % 2 == 0 { flags::OPEN } else { 0 };
        let v = f64::from(pick.value);
        Command::GlyphSetOutline(GlyphSetOutline {
            id,
            layer,
            outline: PackedOutline {
                coords: vec![0.0, 0.0, v, 0.0, v / 2.0, 700.0],
                flags: vec![first, flags::LINE, flags::LINE],
                contour_ends: vec![2],
            },
        })
    }

    fn move_points(font: &Font, pick: &Pick) -> Command {
        let (id, layer, points) = target(font, pick);
        let v = f64::from(pick.value);
        Command::GlyphMovePoints(GlyphMovePoints {
            id,
            layer,
            indices: vec![index(points, pick)],
            coords: vec![v, -v],
        })
    }

    /// A line point at the end of the first contour (fails after trailing off-curves).
    fn insert_point(font: &Font, pick: &Pick) -> Command {
        let (id, layer, _) = target(font, pick);
        let end = font
            .glyph(tf_model::GlyphId(id.0))
            .and_then(|g| g.layers.get(&tf_model::LayerId(layer.0)))
            .and_then(|l| l.contours.first())
            .map_or(0, |c| c.points.len() as u32);
        Command::GlyphInsertPoint(GlyphInsertPoint {
            id,
            layer,
            contour: 0,
            index: end,
            point: dto::Point {
                x: f64::from(pick.value),
                y: 0.0,
                flags: flags::LINE,
            },
        })
    }

    fn delete_points(font: &Font, pick: &Pick) -> Command {
        let (id, layer, points) = target(font, pick);
        Command::GlyphDeletePoints(GlyphDeletePoints {
            id,
            layer,
            indices: vec![index(points, pick)],
        })
    }

    /// Fails on an off-curve point.
    fn toggle_smooth(font: &Font, pick: &Pick) -> Command {
        let (id, layer, points) = target(font, pick);
        Command::GlyphToggleSmooth(GlyphToggleSmooth {
            id,
            layer,
            indices: vec![index(points, pick)],
        })
    }

    /// A translation of the whole layer.
    fn transform(font: &Font, pick: &Pick) -> Command {
        let (id, layer, _) = target(font, pick);
        Command::GlyphTransform(GlyphTransform {
            id,
            layer,
            matrix: dto::Transform {
                xx: 1.0,
                xy: 0.0,
                yx: 0.0,
                yy: 1.0,
                dx: f64::from(pick.value),
                dy: 1.0,
            },
            selection: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tf_commands::command::{self as dto, Selection};
    use tf_commands::{Command, PackedOutline};
    use tf_geometry::flags;
    use tf_model::{Anchor, Font, GlyphId, LayerId, Point};

    use super::*;
    use crate::reduce::{fixture, reduce};

    const A: dto::GlyphId = dto::GlyphId(0);
    const L0: dto::LayerId = dto::LayerId(0);

    /// The fixture with two contours on `A`, layer 0: a closed square (points 0–3) and an
    /// open curve (points 4–7: move, two off-curves, a curve point); and an anchor `top`.
    fn font() -> Font {
        let mut font = fixture::font();
        let mut glyph = (**font.glyph(GlyphId(0)).unwrap()).clone();
        let square = Contour::new(
            [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]
                .map(|(x, y)| Point::new(x, y, PointKind::Line))
                .into(),
        );
        let open = Contour::new(vec![
            Point::new(200.0, 0.0, PointKind::Move),
            Point::new(200.0, 50.0, PointKind::OffCurve),
            Point::new(250.0, 100.0, PointKind::OffCurve),
            Point::new(300.0, 100.0, PointKind::Curve),
        ]);
        let layer = GlyphLayer {
            contours: vec![square, open],
            anchors: vec![Anchor {
                x: 50.0,
                y: 700.0,
                name: Some(fixture::name("top")),
                color: None,
                identifier: None,
                lib: None,
            }],
            ..(*glyph.layers[&LayerId(0)]).clone()
        };
        glyph.layers.insert(LayerId(0), Arc::new(layer));
        font.replace_glyph(GlyphId(0), Arc::new(glyph)).unwrap();
        font
    }

    fn state() -> DocState {
        DocState::new(font(), crate::Revision(0))
    }

    fn run(command: Command) -> Result<Reduced, CommandError> {
        reduce(&state(), &command)
    }

    fn layer(reduced: &Reduced) -> Arc<GlyphLayer> {
        Arc::clone(&reduced.state.font.glyph(GlyphId(0)).unwrap().layers[&LayerId(0)])
    }

    fn code(result: Result<Reduced, CommandError>) -> ErrorCode {
        result.unwrap_err().code
    }

    fn touched_layer() -> BTreeSet<Touched> {
        BTreeSet::from([Touched::GlyphLayer(GlyphId(0), LayerId(0))])
    }

    fn move_points(indices: Vec<u32>, coords: Vec<f64>) -> Command {
        Command::GlyphMovePoints(GlyphMovePoints {
            id: A,
            layer: L0,
            indices,
            coords,
        })
    }

    #[test]
    fn set_outline_replaces_the_contours_and_keeps_open_ones_open() {
        let outline = PackedOutline {
            coords: vec![0.0, 0.0, 10.0, 0.0, 5.0, 8.0, 20.0, 0.0, 30.0, 0.0],
            flags: vec![
                flags::LINE,
                flags::LINE | flags::SMOOTH,
                flags::LINE,
                flags::LINE | flags::OPEN,
                flags::LINE,
            ],
            contour_ends: vec![2, 4],
        };
        let set = |outline: PackedOutline| {
            Command::GlyphSetOutline(GlyphSetOutline {
                id: A,
                layer: L0,
                outline,
            })
        };

        let reduced = run(set(outline.clone())).unwrap();

        let data = layer(&reduced);
        assert_eq!(data.contours.len(), 2);
        assert!(data.contours[0].is_closed() && !data.contours[1].is_closed());
        assert!(data.contours[0].points[1].smooth);
        assert_eq!(map::packed_outline(&data.contours), outline);
        assert_eq!(data.anchors.len(), 1, "anchors are kept");
        assert_eq!(reduced.touched, touched_layer());
        let again = reduce(&reduced.state, &set(outline.clone())).unwrap();
        assert!(again.touched.is_empty());
        let same =
            map::packed_outline(&font().glyph(GlyphId(0)).unwrap().layers[&LayerId(0)].contours);
        assert!(run(set(same)).unwrap().touched.is_empty());
        let bad_flags = PackedOutline {
            flags: vec![0b1_0000; 5],
            ..outline.clone()
        };
        assert_eq!(code(run(set(bad_flags))), ErrorCode::InvalidOutline);
        // Three off-curves before a curve point break the UFO rules.
        let rules = PackedOutline {
            coords: vec![0.0; 8],
            flags: vec![
                flags::OFF_CURVE,
                flags::OFF_CURVE,
                flags::OFF_CURVE,
                flags::CURVE,
            ],
            contour_ends: vec![3],
        };
        assert_eq!(code(run(set(rules))), ErrorCode::InvalidOutline);
    }

    #[test]
    fn move_points_touches_only_the_points_that_moved() {
        let reduced = run(move_points(
            vec![1, 4, 7],
            vec![100.0, 0.0, 210.0, 5.0, 1.0, 2.0],
        ))
        .unwrap();

        let data = layer(&reduced);
        assert_eq!(
            (data.contours[0].points[1].x, data.contours[0].points[1].y),
            (100.0, 0.0)
        );
        assert_eq!(
            (data.contours[1].points[0].x, data.contours[1].points[0].y),
            (210.0, 5.0)
        );
        assert_eq!(
            (data.contours[1].points[3].x, data.contours[1].points[3].y),
            (1.0, 2.0)
        );
        assert_eq!(data.contours[1].points[0].kind, PointKind::Move);
        assert_eq!(
            reduced.touched,
            BTreeSet::from([Touched::Points(GlyphId(0), LayerId(0), vec![4, 7])])
        );
        assert!(
            run(move_points(vec![0], vec![0.0, 0.0]))
                .unwrap()
                .touched
                .is_empty()
        );
    }

    #[test]
    fn move_points_refuses_bad_indices_coordinates_and_targets() {
        assert_eq!(
            code(run(move_points(vec![8], vec![0.0, 0.0]))),
            ErrorCode::InvalidOutline
        );
        assert_eq!(
            code(run(move_points(vec![2, 1], vec![0.0; 4]))),
            ErrorCode::InvalidOutline
        );
        assert_eq!(
            code(run(move_points(vec![0], vec![f64::NAN, 0.0]))),
            ErrorCode::InvalidOutline
        );
        assert_eq!(
            code(run(move_points(vec![0], vec![0.0]))),
            ErrorCode::InvalidOutline
        );
        let missing = Command::GlyphMovePoints(GlyphMovePoints {
            id: dto::GlyphId(99),
            layer: L0,
            indices: vec![],
            coords: vec![],
        });
        assert_eq!(code(run(missing)), ErrorCode::GlyphNotFound);
        let no_layer = Command::GlyphMovePoints(GlyphMovePoints {
            id: dto::GlyphId(1),
            layer: dto::LayerId(2),
            indices: vec![],
            coords: vec![],
        });
        assert_eq!(code(run(no_layer)), ErrorCode::LayerNotFound);
    }

    fn insert(contour: u32, index: u32, flags: u8) -> Command {
        Command::GlyphInsertPoint(GlyphInsertPoint {
            id: A,
            layer: L0,
            contour,
            index,
            point: dto::Point {
                x: 50.0,
                y: -10.0,
                flags,
            },
        })
    }

    #[test]
    fn insert_point_adds_a_point_where_the_rules_allow_it() {
        let reduced = run(insert(0, 1, flags::LINE)).unwrap();
        let data = layer(&reduced);
        assert_eq!(data.contours[0].points.len(), 5);
        assert_eq!(
            data.contours[0].points[1],
            Point::new(50.0, -10.0, PointKind::Line)
        );
        assert_eq!(reduced.touched, touched_layer());

        let end = layer(&run(insert(0, 4, flags::CURVE | flags::SMOOTH)).unwrap());
        assert_eq!(end.contours[0].points[4].kind, PointKind::Curve);
        assert!(end.contours[0].points[4].smooth);

        // Before the `move` point, or a line after off-curves: the UFO rules refuse it.
        assert_eq!(
            code(run(insert(1, 0, flags::LINE))),
            ErrorCode::InvalidOutline
        );
        assert_eq!(
            code(run(insert(1, 2, flags::LINE))),
            ErrorCode::InvalidOutline
        );
        assert_eq!(
            code(run(insert(0, 5, flags::LINE))),
            ErrorCode::InvalidOutline
        );
        assert_eq!(
            code(run(insert(2, 0, flags::LINE))),
            ErrorCode::InvalidOutline
        );
        assert_eq!(code(run(insert(0, 0, 0b1_0000))), ErrorCode::InvalidOutline);
    }

    fn delete(indices: Vec<u32>) -> Command {
        Command::GlyphDeletePoints(GlyphDeletePoints {
            id: A,
            layer: L0,
            indices,
        })
    }

    #[test]
    fn delete_points_removes_points_and_empty_contours() {
        let reduced = run(delete(vec![3, 1, 3])).unwrap();
        let data = layer(&reduced);
        let xs: Vec<f64> = data.contours[0].points.iter().map(|p| p.x).collect();
        assert_eq!(xs, [0.0, 100.0]);
        assert_eq!(reduced.touched, touched_layer());

        let square_gone = layer(&run(delete(vec![0, 1, 2, 3])).unwrap());
        assert_eq!(square_gone.contours.len(), 1);
        assert!(!square_gone.contours[0].is_closed());
        assert!(run(delete(vec![])).unwrap().touched.is_empty());
        assert_eq!(code(run(delete(vec![8]))), ErrorCode::InvalidOutline);
    }

    #[test]
    fn deleting_the_first_point_of_an_open_contour_moves_its_start() {
        // Points 4 to 6 go: the curve point becomes the `move` point.
        let data = layer(&run(delete(vec![4, 5, 6])).unwrap());
        assert_eq!(
            data.contours[1].points,
            [Point::new(300.0, 100.0, PointKind::Move)]
        );
        // Point 4 alone: the open contour would start with an off-curve point.
        assert_eq!(code(run(delete(vec![4]))), ErrorCode::InvalidOutline);
        // A smooth point that becomes the start is no longer smooth.
        let smoothed = run(smooth(vec![7])).unwrap();
        let data = reduce(&smoothed.state, &delete(vec![4, 5, 6])).unwrap();
        assert!(!layer(&data).contours[1].points[0].smooth);
    }

    #[test]
    fn indices_past_the_last_point_or_contour_are_refused() {
        assert_eq!(map::positions(&[], &[0]), None);
        let contours = &layer(&run(smooth(vec![])).unwrap()).contours.clone();
        assert_eq!(
            map::positions(contours, &[3, 4, 7]),
            Some(vec![(0, 3), (1, 0), (1, 3)])
        );
        assert_eq!(map::positions(contours, &[8]), None);
    }

    fn smooth(indices: Vec<u32>) -> Command {
        Command::GlyphToggleSmooth(GlyphToggleSmooth {
            id: A,
            layer: L0,
            indices,
        })
    }

    #[test]
    fn toggle_smooth_flips_on_curve_points_only() {
        let reduced = run(smooth(vec![7, 0, 0])).unwrap();
        let data = layer(&reduced);
        assert!(data.contours[0].points[0].smooth && data.contours[1].points[3].smooth);
        assert!(!data.contours[0].points[1].smooth);
        assert_eq!(reduced.touched, touched_layer());
        let back = reduce(&reduced.state, &smooth(vec![0, 7])).unwrap();
        assert_eq!(back.state.font, font());

        assert_eq!(code(run(smooth(vec![5]))), ErrorCode::InvalidOutline);
        assert_eq!(code(run(smooth(vec![8]))), ErrorCode::InvalidOutline);
        assert!(run(smooth(vec![])).unwrap().touched.is_empty());
    }

    fn matrix(xx: f64, yx: f64, dx: f64, dy: f64) -> dto::Transform {
        dto::Transform {
            xx,
            xy: 0.0,
            yx,
            yy: 1.0,
            dx,
            dy,
        }
    }

    fn transform_cmd(matrix: dto::Transform, selection: Option<Selection>) -> Command {
        Command::GlyphTransform(GlyphTransform {
            id: A,
            layer: L0,
            matrix,
            selection,
        })
    }

    #[test]
    fn transform_moves_everything_without_a_selection() {
        let reduced = run(transform_cmd(matrix(2.0, 0.0, 10.0, -5.0), None)).unwrap();

        let data = layer(&reduced);
        let p = &data.contours[0].points[2];
        assert_eq!((p.x, p.y), (210.0, 95.0));
        assert_eq!((data.anchors[0].x, data.anchors[0].y), (110.0, 695.0));
        assert_eq!(reduced.touched, touched_layer());
    }

    #[test]
    fn transform_of_points_only_touches_those_points() {
        let selection = Selection {
            points: vec![2, 1, 2],
            ..Selection::default()
        };

        let reduced = run(transform_cmd(matrix(1.0, 0.5, 0.0, 0.0), Some(selection))).unwrap();

        let data = layer(&reduced);
        let (p1, p2) = (&data.contours[0].points[1], &data.contours[0].points[2]);
        assert_eq!((p1.x, p1.y, p2.x, p2.y), (100.0, 0.0, 150.0, 100.0));
        assert_eq!(data.anchors[0].x, 50.0);
        assert_eq!(
            reduced.touched,
            BTreeSet::from([Touched::Points(GlyphId(0), LayerId(0), vec![1, 2])])
        );
    }

    #[test]
    fn transform_composes_with_component_transforms() {
        // Glyph 2 (`Aacute`), layer 0: components `A` and `acute`, both at the identity.
        let selection = Selection {
            components: vec![1],
            ..Selection::default()
        };
        let command = Command::GlyphTransform(GlyphTransform {
            id: dto::GlyphId(2),
            layer: L0,
            matrix: matrix(1.0, 0.0, 30.0, 40.0),
            selection: Some(selection),
        });
        let once = reduce(&state(), &command).unwrap();
        let twice = reduce(&once.state, &command).unwrap();

        let data = &twice.state.font.glyph(GlyphId(2)).unwrap().layers[&LayerId(0)];
        let t = data.components[1].transform;
        assert_eq!((t.x_offset, t.y_offset), (60.0, 80.0));
        assert_eq!(data.components[0].transform, Transform::default());
        assert_eq!(
            once.touched,
            BTreeSet::from([Touched::GlyphLayer(GlyphId(2), LayerId(0))])
        );
    }

    #[test]
    fn transform_refuses_bad_matrices_and_selections() {
        let identity = matrix(1.0, 0.0, 0.0, 0.0);
        assert!(
            run(transform_cmd(identity, None))
                .unwrap()
                .touched
                .is_empty()
        );
        let nothing = Some(Selection::default());
        assert!(
            run(transform_cmd(matrix(2.0, 0.0, 0.0, 0.0), nothing))
                .unwrap()
                .touched
                .is_empty()
        );
        let nan = matrix(f64::NAN, 0.0, 0.0, 0.0);
        assert_eq!(code(run(transform_cmd(nan, None))), ErrorCode::InvalidField);
        let huge = matrix(f64::MAX, 0.0, 0.0, 0.0);
        assert_eq!(
            code(run(transform_cmd(huge, None))),
            ErrorCode::InvalidField
        );
        let huge_component = Command::GlyphTransform(GlyphTransform {
            id: dto::GlyphId(2),
            layer: L0,
            matrix: matrix(1.0, 0.0, f64::MAX, 0.0),
            selection: None,
        });
        let twice =
            reduce(&state(), &huge_component).and_then(|r| reduce(&r.state, &huge_component));
        assert_eq!(code(twice), ErrorCode::InvalidField);
        let select = |points: Vec<u32>, components: Vec<u32>, anchors: Vec<u32>| {
            Some(Selection {
                points,
                components,
                anchors,
            })
        };
        let m = matrix(2.0, 0.0, 0.0, 0.0);
        assert_eq!(
            code(run(transform_cmd(m, select(vec![8], vec![], vec![])))),
            ErrorCode::InvalidOutline
        );
        assert_eq!(
            code(run(transform_cmd(m, select(vec![], vec![0], vec![])))),
            ErrorCode::InvalidField
        );
        assert_eq!(
            code(run(transform_cmd(m, select(vec![], vec![], vec![1])))),
            ErrorCode::InvalidField
        );
    }

    #[test]
    fn apply_and_compose_follow_the_ufo_matrix_order() {
        let t = Transform {
            x_scale: 1.0,
            xy_scale: 2.0,
            yx_scale: 3.0,
            y_scale: 4.0,
            x_offset: 5.0,
            y_offset: 6.0,
        };
        let u = Transform {
            x_scale: 0.5,
            xy_scale: -1.0,
            yx_scale: 0.25,
            y_scale: 2.0,
            x_offset: -3.0,
            y_offset: 7.0,
        };
        assert_eq!(apply(&t, 1.0, 1.0), (9.0, 12.0));
        let (x, y) = apply(&u, 2.0, -1.0);
        assert_eq!(apply(&compose(&t, &u), 2.0, -1.0), apply(&t, x, y));
    }
}
