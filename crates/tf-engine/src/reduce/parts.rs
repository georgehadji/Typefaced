//! Reducers of the components-and-anchors family: `glyph.addComponent`,
//! `glyph.removeComponent`, `glyph.decompose`, `glyph.addAnchor`, `glyph.moveAnchor`,
//! `glyph.removeAnchor`.
//!
//! A component in a layer draws its base glyph's data in the same layer, or, when the base
//! glyph is missing from it, in the default layer of the same source.

use std::collections::HashSet;

use tf_commands::command::{
    GlyphAddAnchor, GlyphAddComponent, GlyphDecompose, GlyphMoveAnchor, GlyphRemoveAnchor,
    GlyphRemoveComponent,
};
use tf_commands::{CommandError, ErrorCode};
use tf_model::{
    Anchor, Component, Contour, Font, GlyphId, GlyphLayer, LayerId, Name, Point, Transform,
};

use super::outline::{apply, compose, finite, parts};
use super::{Reduced, Touched, write_layer};
use crate::document::DocState;
use crate::map;

/// How deep `glyph.decompose` follows nested components.
pub(crate) const MAX_COMPONENT_DEPTH: usize = 32;

/// How much one `glyph.decompose` may expand: one unit per component visited and per point
/// drawn. Shared components are expanded once per reference, so a few dozen components
/// nested two by two would otherwise draw billions of contours.
pub(crate) const DECOMPOSE_BUDGET: usize = 1_000_000;

/// The commands of this family that have a reducer (checked by the dispatch test).
#[cfg(test)]
pub(super) const IMPLEMENTED: &[tf_commands::CommandId] = &[
    tf_commands::CommandId::GlyphAddComponent,
    tf_commands::CommandId::GlyphRemoveComponent,
    tf_commands::CommandId::GlyphDecompose,
    tf_commands::CommandId::GlyphAddAnchor,
    tf_commands::CommandId::GlyphMoveAnchor,
    tf_commands::CommandId::GlyphRemoveAnchor,
];

/// `glyph.addComponent`: adds a component. The base must be a glyph of the font
/// (`E_GLYPH_NOT_FOUND`) that does not draw this glyph (`E_COMPONENT_CYCLE`).
pub(super) fn add_component(
    state: &DocState,
    p: &GlyphAddComponent,
) -> Result<Reduced, CommandError> {
    let base = map::name(&p.base)?;
    let transform = map::model_transform("transform", &p.transform)?;
    let (id, layer) = (map::glyph_id(p.id), map::layer_id(p.layer));
    let font = &state.font;
    let (glyph, data) = map::glyph_layer(font, id, layer)?;
    let base_id = font.glyphs().id_of(base.as_str()).ok_or_else(|| {
        CommandError::new(ErrorCode::GlyphNotFound, format!("no glyph named {base}"))
    })?;
    if base_id == id || draws(font, base_id, &glyph.name) {
        return Err(CommandError::new(
            ErrorCode::ComponentCycle,
            format!(
                "{base} draws {}: the component would make a cycle",
                glyph.name
            ),
        ));
    }
    let mut next = (**data).clone();
    next.components.push(Component {
        base,
        transform,
        identifier: None,
        lib: None,
    });
    write_layer(
        state,
        (id, glyph),
        layer,
        next,
        Touched::GlyphLayer(id, layer),
    )
}

/// Whether glyph `from` draws `target` through its components, nested ones included, in
/// any layer.
fn draws(font: &Font, from: GlyphId, target: &Name) -> bool {
    let mut seen = HashSet::new();
    let mut todo = vec![from];
    while let Some(id) = todo.pop() {
        if !seen.insert(id) {
            continue;
        }
        let Some(glyph) = font.glyph(id) else {
            continue;
        };
        for component in glyph.layers.values().flat_map(|l| &l.components) {
            if &component.base == target {
                return true;
            }
            todo.extend(font.glyphs().id_of(component.base.as_str()));
        }
    }
    false
}

/// `glyph.removeComponent`: removes one component (`E_INVALID_FIELD` past the last one).
pub(super) fn remove_component(
    state: &DocState,
    p: &GlyphRemoveComponent,
) -> Result<Reduced, CommandError> {
    let (id, layer) = (map::glyph_id(p.id), map::layer_id(p.layer));
    let (glyph, data) = map::glyph_layer(&state.font, id, layer)?;
    let index = parts(&[p.index], data.components.len(), "component")?[0];
    let mut next = (**data).clone();
    next.components.remove(index);
    write_layer(
        state,
        (id, glyph),
        layer,
        next,
        Touched::GlyphLayer(id, layer),
    )
}

/// `glyph.decompose`: replaces components with the contours they draw, nested components
/// resolved with their transforms. The new contours follow the existing ones, without
/// identifiers or libs. A cycle fails with `E_COMPONENT_CYCLE`, nesting deeper than
/// [`MAX_COMPONENT_DEPTH`] with `E_COMPONENT_DEPTH`, more than [`DECOMPOSE_BUDGET`] with
/// `E_LIMIT_EXCEEDED`, a base that is not in the font with `E_GLYPH_NOT_FOUND`.
pub(super) fn decompose(state: &DocState, p: &GlyphDecompose) -> Result<Reduced, CommandError> {
    let (id, layer) = (map::glyph_id(p.id), map::layer_id(p.layer));
    let font = &state.font;
    let (glyph, data) = map::glyph_layer(font, id, layer)?;
    let len = data.components.len();
    let selected = match &p.indices {
        None => (0..len).collect(),
        Some(indices) => parts(indices, len, "component")?,
    };
    if selected.is_empty() {
        return Ok(Reduced::unchanged(state));
    }
    let mut next = (**data).clone();
    let mut walk = Walk {
        stack: vec![glyph.name.clone()],
        budget: DECOMPOSE_BUDGET,
        out: &mut next.contours,
    };
    for &i in &selected {
        let component = &data.components[i];
        let base = (&component.base, &component.transform);
        flatten(font, layer, base, 1, &mut walk)?;
    }
    for &i in selected.iter().rev() {
        next.components.remove(i);
    }
    write_layer(
        state,
        (id, glyph),
        layer,
        next,
        Touched::GlyphLayer(id, layer),
    )
}

/// The state of one decomposition.
struct Walk<'a> {
    /// The glyphs being drawn, to find cycles.
    stack: Vec<Name>,
    /// What is left of [`DECOMPOSE_BUDGET`].
    budget: usize,
    /// Where the drawn contours go.
    out: &'a mut Vec<Contour>,
}

impl Walk<'_> {
    fn spend(&mut self, units: usize) -> Result<(), CommandError> {
        self.budget = self.budget.checked_sub(units).ok_or_else(|| {
            CommandError::new(
                ErrorCode::LimitExceeded,
                format!(
                    "decomposing would draw more than {DECOMPOSE_BUDGET} points and components"
                ),
            )
        })?;
        Ok(())
    }
}

/// Appends to `walk.out` the contours that `base` draws at `transform`, at nesting `depth`.
fn flatten(
    font: &Font,
    layer: LayerId,
    (base, transform): (&Name, &Transform),
    depth: usize,
    walk: &mut Walk<'_>,
) -> Result<(), CommandError> {
    walk.spend(1)?;
    if walk.stack.contains(base) {
        return Err(CommandError::new(
            ErrorCode::ComponentCycle,
            format!("{base} draws itself through its components"),
        ));
    }
    if depth > MAX_COMPONENT_DEPTH {
        return Err(CommandError::new(
            ErrorCode::ComponentDepth,
            format!("components nest deeper than {MAX_COMPONENT_DEPTH}"),
        ));
    }
    let data = base_layer(font, layer, base)?;
    walk.spend(data.contours.iter().map(|c| c.points.len()).sum())?;
    for contour in &data.contours {
        let points = contour
            .points
            .iter()
            .map(|point| {
                let (x, y) = finite(apply(transform, point.x, point.y))?;
                Ok(Point {
                    x,
                    y,
                    identifier: None,
                    lib: None,
                    ..point.clone()
                })
            })
            .collect::<Result<_, CommandError>>()?;
        walk.out.push(Contour::new(points));
    }
    walk.stack.push(base.clone());
    for component in &data.components {
        let nested = compose(transform, &component.transform);
        flatten(font, layer, (&component.base, &nested), depth + 1, walk)?;
    }
    walk.stack.pop();
    Ok(())
}

/// The data a component in `layer` draws for `base`: the base glyph in `layer`, else in
/// the default layer of that layer's source.
fn base_layer<'a>(
    font: &'a Font,
    layer: LayerId,
    base: &Name,
) -> Result<&'a GlyphLayer, CommandError> {
    let glyph = font
        .glyphs()
        .id_of(base.as_str())
        .and_then(|id| font.glyph(id))
        .ok_or_else(|| {
            CommandError::new(
                ErrorCode::GlyphNotFound,
                format!("the component base {base} is not in the font"),
            )
        })?;
    let default = font
        .layer_source(layer)
        .and_then(|source| font.source(source))
        .and_then(|source| source.layers.first())
        .map(|l| l.id);
    glyph
        .layers
        .get(&layer)
        .or_else(|| default.and_then(|d| glyph.layers.get(&d)))
        .map(|data| &**data)
        .ok_or_else(|| {
            CommandError::new(
                ErrorCode::LayerNotFound,
                format!("the component base {base} has no layer {} to draw", layer.0),
            )
        })
}

/// `glyph.addAnchor`: adds a named anchor.
pub(super) fn add_anchor(state: &DocState, p: &GlyphAddAnchor) -> Result<Reduced, CommandError> {
    let name = map::name(&p.name)?;
    let (x, y) = (map::units("x", p.x)?, map::units("y", p.y)?);
    let (id, layer) = (map::glyph_id(p.id), map::layer_id(p.layer));
    let (glyph, data) = map::glyph_layer(&state.font, id, layer)?;
    let mut next = (**data).clone();
    next.anchors.push(Anchor {
        x,
        y,
        name: Some(name),
        color: None,
        identifier: None,
        lib: None,
    });
    write_layer(
        state,
        (id, glyph),
        layer,
        next,
        Touched::GlyphLayer(id, layer),
    )
}

/// `glyph.moveAnchor`: moves an anchor to an absolute position.
pub(super) fn move_anchor(state: &DocState, p: &GlyphMoveAnchor) -> Result<Reduced, CommandError> {
    let (x, y) = (map::units("x", p.x)?, map::units("y", p.y)?);
    let (id, layer) = (map::glyph_id(p.id), map::layer_id(p.layer));
    let (glyph, data) = map::glyph_layer(&state.font, id, layer)?;
    let index = parts(&[p.index], data.anchors.len(), "anchor")?[0];
    let anchor = &data.anchors[index];
    if (anchor.x, anchor.y) == (x, y) {
        return Ok(Reduced::unchanged(state));
    }
    let mut next = (**data).clone();
    (next.anchors[index].x, next.anchors[index].y) = (x, y);
    write_layer(
        state,
        (id, glyph),
        layer,
        next,
        Touched::GlyphLayer(id, layer),
    )
}

/// `glyph.removeAnchor`: removes one anchor (`E_INVALID_FIELD` past the last one).
pub(super) fn remove_anchor(
    state: &DocState,
    p: &GlyphRemoveAnchor,
) -> Result<Reduced, CommandError> {
    let (id, layer) = (map::glyph_id(p.id), map::layer_id(p.layer));
    let (glyph, data) = map::glyph_layer(&state.font, id, layer)?;
    let index = parts(&[p.index], data.anchors.len(), "anchor")?[0];
    let mut next = (**data).clone();
    next.anchors.remove(index);
    write_layer(
        state,
        (id, glyph),
        layer,
        next,
        Touched::GlyphLayer(id, layer),
    )
}

/// Generators of this family's commands for the history property tests.
#[cfg(test)]
pub(crate) mod testing {
    use proptest::strategy::BoxedStrategy;
    use tf_commands::Command;
    use tf_commands::command::{
        self as dto, GlyphAddAnchor, GlyphAddComponent, GlyphDecompose, GlyphMoveAnchor,
        GlyphRemoveAnchor, GlyphRemoveComponent,
    };
    use tf_model::Font;

    use crate::reduce::testing::{CommandGen, Pick, family, live_glyph, live_layer};

    pub fn commands() -> BoxedStrategy<CommandGen> {
        family(&[
            add_component,
            remove_component,
            decompose,
            add_anchor,
            move_anchor,
            move_anchor,
            remove_anchor,
        ])
    }

    fn target(font: &Font, pick: &Pick) -> (dto::GlyphId, dto::LayerId) {
        let id = live_glyph(font, &pick.a);
        let layer = live_layer(font, id, &pick.b);
        (dto::GlyphId(id.0), dto::LayerId(layer.0))
    }

    /// Another live glyph as the base; fails on a cycle.
    fn add_component(font: &Font, pick: &Pick) -> Command {
        let (id, layer) = target(font, pick);
        let base = live_glyph(font, &pick.b);
        Command::GlyphAddComponent(GlyphAddComponent {
            id,
            layer,
            base: font
                .glyph(base)
                .map_or_else(String::new, |g| g.name.as_str().to_owned()),
            transform: dto::Transform {
                xx: 1.0,
                xy: 0.0,
                yx: 0.0,
                yy: 1.0,
                dx: f64::from(pick.value),
                dy: 0.0,
            },
        })
    }

    /// Fails when the layer has no component.
    fn remove_component(font: &Font, pick: &Pick) -> Command {
        let (id, layer) = target(font, pick);
        Command::GlyphRemoveComponent(GlyphRemoveComponent {
            id,
            layer,
            index: 0,
        })
    }

    /// Fails on a dangling component.
    fn decompose(font: &Font, pick: &Pick) -> Command {
        let (id, layer) = target(font, pick);
        Command::GlyphDecompose(GlyphDecompose {
            id,
            layer,
            indices: None,
        })
    }

    fn add_anchor(font: &Font, pick: &Pick) -> Command {
        let (id, layer) = target(font, pick);
        Command::GlyphAddAnchor(GlyphAddAnchor {
            id,
            layer,
            name: "top".into(),
            x: f64::from(pick.value),
            y: 700.0,
        })
    }

    /// Fails when the layer has no anchor.
    fn move_anchor(font: &Font, pick: &Pick) -> Command {
        let (id, layer) = target(font, pick);
        Command::GlyphMoveAnchor(GlyphMoveAnchor {
            id,
            layer,
            index: 0,
            x: f64::from(pick.value),
            y: -f64::from(pick.value),
        })
    }

    fn remove_anchor(font: &Font, pick: &Pick) -> Command {
        let (id, layer) = target(font, pick);
        Command::GlyphRemoveAnchor(GlyphRemoveAnchor {
            id,
            layer,
            index: 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::sync::Arc;

    use tf_commands::Command;
    use tf_commands::command::{self as dto};
    use tf_model::{Glyph, PointKind};

    use super::*;
    use crate::reduce::{fixture, reduce};

    const AACUTE: dto::GlyphId = dto::GlyphId(2);
    const L0: dto::LayerId = dto::LayerId(0);

    fn shift(dx: f64, dy: f64) -> Transform {
        Transform {
            x_offset: dx,
            y_offset: dy,
            ..Transform::default()
        }
    }

    fn component(base: &str, transform: Transform) -> Component {
        Component {
            base: fixture::name(base),
            transform,
            identifier: None,
            lib: None,
        }
    }

    /// Sets `contours` and `components` of glyph `name` in `layer`, adding the glyph or the
    /// layer when missing.
    fn put(
        font: &mut Font,
        name: &str,
        layer: u32,
        contours: Vec<Contour>,
        components: Vec<Component>,
    ) {
        let data = Arc::new(GlyphLayer {
            contours,
            components,
            ..GlyphLayer::default()
        });
        match font.glyphs().id_of(name) {
            Some(id) => {
                let mut glyph = (**font.glyph(id).unwrap()).clone();
                glyph.layers.insert(LayerId(layer), data);
                font.replace_glyph(id, Arc::new(glyph)).unwrap();
            }
            None => {
                let mut glyph = Glyph::new(fixture::name(name));
                glyph.layers.insert(LayerId(layer), data);
                font.insert_glyph(Arc::new(glyph)).unwrap();
            }
        }
    }

    fn dot(x: f64) -> Contour {
        let mut point = Point::new(x, 0.0, PointKind::Line);
        point.identifier = Some(tf_model::Identifier::new("p").unwrap());
        Contour::new(vec![point, Point::new(x + 1.0, 0.0, PointKind::Line)])
    }

    /// The fixture with contours: `A` has a dot at 0 (layers 0 and 2), `acute` a dot at 100.
    /// `Aacute` (layer 0) has components `A` and `acute` shifted by (10, 0), plus a dot at
    /// 50. `ring` (layer 1, a background layer) uses `acute`, which has no layer 1.
    fn font() -> Font {
        let mut font = fixture::font();
        put(&mut font, "A", 0, vec![dot(0.0)], vec![]);
        put(&mut font, "A", 2, vec![dot(0.0)], vec![]);
        put(&mut font, "acute", 0, vec![dot(100.0)], vec![]);
        put(
            &mut font,
            "Aacute",
            0,
            vec![dot(50.0)],
            vec![
                component("A", Transform::default()),
                component("acute", shift(10.0, 0.0)),
            ],
        );
        put(
            &mut font,
            "ring",
            1,
            vec![],
            vec![component("acute", shift(0.0, 5.0))],
        );
        font
    }

    fn state() -> DocState {
        DocState::new(font(), crate::Revision(0))
    }

    fn run(command: Command) -> Result<Reduced, CommandError> {
        reduce(&state(), &command)
    }

    fn code(result: Result<Reduced, CommandError>) -> ErrorCode {
        result.unwrap_err().code
    }

    fn layer_of(reduced: &Reduced, glyph: &str, layer: u32) -> Arc<GlyphLayer> {
        let font = &reduced.state.font;
        let id = font.glyphs().id_of(glyph).unwrap();
        Arc::clone(&font.glyph(id).unwrap().layers[&LayerId(layer)])
    }

    fn xs(data: &GlyphLayer) -> Vec<f64> {
        data.contours.iter().map(|c| c.points[0].x).collect()
    }

    fn decompose_cmd(id: dto::GlyphId, layer: u32, indices: Option<Vec<u32>>) -> Command {
        Command::GlyphDecompose(GlyphDecompose {
            id,
            layer: dto::LayerId(layer),
            indices,
        })
    }

    #[test]
    fn decompose_draws_components_with_their_transforms() {
        let reduced = run(decompose_cmd(AACUTE, 0, None)).unwrap();

        let data = layer_of(&reduced, "Aacute", 0);
        assert!(data.components.is_empty());
        assert_eq!(xs(&data), [50.0, 0.0, 110.0]);
        assert!(
            data.contours[1].points[0].identifier.is_none(),
            "identifiers are dropped"
        );
        assert_eq!(
            reduced.touched,
            BTreeSet::from([Touched::GlyphLayer(GlyphId(2), LayerId(0))])
        );
    }

    #[test]
    fn decompose_takes_selected_components_only() {
        let reduced = run(decompose_cmd(AACUTE, 0, Some(vec![1, 1]))).unwrap();

        let data = layer_of(&reduced, "Aacute", 0);
        assert_eq!(data.components, [component("A", Transform::default())]);
        assert_eq!(xs(&data), [50.0, 110.0]);
        assert!(
            run(decompose_cmd(AACUTE, 0, Some(vec![])))
                .unwrap()
                .touched
                .is_empty()
        );
        assert_eq!(
            code(run(decompose_cmd(AACUTE, 0, Some(vec![2])))),
            ErrorCode::InvalidField
        );
    }

    #[test]
    fn decompose_resolves_nested_components_and_falls_back_to_the_default_layer() {
        let mut font = font();
        // `ringacute` (layer 1) uses `ring` shifted by (0, 1); `ring` uses `acute` at (0, 5);
        // `acute` has no layer 1, so its layer 0 is drawn.
        put(
            &mut font,
            "ringacute",
            1,
            vec![],
            vec![component("ring", shift(0.0, 1.0))],
        );
        let state = DocState::new(font, crate::Revision(0));
        let id = dto::GlyphId(state.font.glyphs().id_of("ringacute").unwrap().0);

        let reduced = reduce(&state, &decompose_cmd(id, 1, None)).unwrap();

        let data = layer_of(&reduced, "ringacute", 1);
        let p = &data.contours[0].points[0];
        assert_eq!((data.contours.len(), p.x, p.y), (1, 100.0, 6.0));
    }

    #[test]
    fn decompose_refuses_cycles_depth_and_missing_bases() {
        let mut font = font();
        put(
            &mut font,
            "x",
            0,
            vec![],
            vec![component("y", Transform::default())],
        );
        put(
            &mut font,
            "y",
            0,
            vec![],
            vec![component("x", Transform::default())],
        );
        put(
            &mut font,
            "dangling",
            0,
            vec![],
            vec![component("nothing", Transform::default())],
        );
        put(&mut font, "level0", 0, vec![dot(0.0)], vec![]);
        for level in 1..=MAX_COMPONENT_DEPTH + 1 {
            let base = format!("level{}", level - 1);
            put(
                &mut font,
                &format!("level{level}"),
                0,
                vec![],
                vec![component(&base, shift(1.0, 0.0))],
            );
        }
        let state = DocState::new(font, crate::Revision(0));
        let id = |name: &str| dto::GlyphId(state.font.glyphs().id_of(name).unwrap().0);
        let code = |name: &str| {
            reduce(&state, &decompose_cmd(id(name), 0, None))
                .unwrap_err()
                .code
        };

        assert_eq!(code("x"), ErrorCode::ComponentCycle);
        assert_eq!(code("dangling"), ErrorCode::GlyphNotFound);
        assert_eq!(
            code(&format!("level{}", MAX_COMPONENT_DEPTH + 1)),
            ErrorCode::ComponentDepth
        );
        let deepest = reduce(
            &state,
            &decompose_cmd(id(&format!("level{MAX_COMPONENT_DEPTH}")), 0, None),
        )
        .unwrap();
        let data = layer_of(&deepest, &format!("level{MAX_COMPONENT_DEPTH}"), 0);
        assert_eq!(xs(&data), [MAX_COMPONENT_DEPTH as f64]);
        // `acute` has no layer 2 and source 1's default layer is layer 2 itself.
        let mut missing = state.font.clone();
        put(
            &mut missing,
            "Aacute",
            2,
            vec![],
            vec![component("acute", Transform::default())],
        );
        let missing = DocState::new(missing, crate::Revision(0));
        let result = reduce(&missing, &decompose_cmd(AACUTE, 2, None));
        assert_eq!(result.unwrap_err().code, ErrorCode::LayerNotFound);
    }

    #[test]
    fn decompose_stops_at_the_budget_on_shared_components() {
        // `d{k}` draws `d{k-1}` twice: decomposing `d40` would visit 2^40 components.
        let mut font = font();
        put(&mut font, "d0", 0, vec![dot(0.0)], vec![]);
        for k in 1..=30 {
            let base = format!("d{}", k - 1);
            let twice = vec![
                component(&base, Transform::default()),
                component(&base, shift(1.0, 0.0)),
            ];
            put(&mut font, &format!("d{k}"), 0, vec![], twice);
        }
        let state = DocState::new(font, crate::Revision(0));
        let id = |name: &str| dto::GlyphId(state.font.glyphs().id_of(name).unwrap().0);

        let error = reduce(&state, &decompose_cmd(id("d30"), 0, None)).unwrap_err();
        assert_eq!(error.code, ErrorCode::LimitExceeded);
        // Small diamonds stay well inside the budget.
        let small = reduce(&state, &decompose_cmd(id("d4"), 0, None)).unwrap();
        assert_eq!(layer_of(&small, "d4", 0).contours.len(), 16);
    }

    #[test]
    fn decompose_refuses_a_transform_that_overflows() {
        let mut font = font();
        put(
            &mut font,
            "far",
            0,
            vec![],
            vec![component("A", shift(f64::MAX, 0.0))],
        );
        put(
            &mut font,
            "farther",
            0,
            vec![],
            vec![component("far", shift(f64::MAX, 0.0))],
        );
        let state = DocState::new(font, crate::Revision(0));
        let id = dto::GlyphId(state.font.glyphs().id_of("farther").unwrap().0);
        let error = reduce(&state, &decompose_cmd(id, 0, None)).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidField);
    }

    fn add_component_cmd(id: dto::GlyphId, base: &str) -> Command {
        Command::GlyphAddComponent(GlyphAddComponent {
            id,
            layer: L0,
            base: base.into(),
            transform: dto::Transform {
                xx: 1.0,
                xy: 0.0,
                yx: 0.0,
                yy: 1.0,
                dx: 180.0,
                dy: 0.0,
            },
        })
    }

    #[test]
    fn add_component_appends_and_refuses_cycles_and_missing_bases() {
        let reduced = run(add_component_cmd(dto::GlyphId(3), "Aacute")).unwrap();
        let data = layer_of(&reduced, "space", 0);
        assert_eq!(data.components, [component("Aacute", shift(180.0, 0.0))]);
        assert_eq!(
            reduced.touched,
            BTreeSet::from([Touched::GlyphLayer(GlyphId(3), LayerId(0))])
        );

        // `A` → `Aacute` would close a cycle (`Aacute` draws `A`); so would `A` → `A`.
        assert_eq!(
            code(run(add_component_cmd(dto::GlyphId(0), "Aacute"))),
            ErrorCode::ComponentCycle
        );
        assert_eq!(
            code(run(add_component_cmd(dto::GlyphId(0), "A"))),
            ErrorCode::ComponentCycle
        );
        assert_eq!(
            code(run(add_component_cmd(dto::GlyphId(0), "nothing"))),
            ErrorCode::GlyphNotFound
        );
        assert_eq!(
            code(run(add_component_cmd(dto::GlyphId(0), ""))),
            ErrorCode::InvalidName
        );
        let nan = Command::GlyphAddComponent(GlyphAddComponent {
            id: dto::GlyphId(3),
            layer: L0,
            base: "A".into(),
            transform: dto::Transform {
                dx: f64::NAN,
                ..map::transform(&Transform::default())
            },
        });
        assert_eq!(code(run(nan)), ErrorCode::InvalidField);
    }

    #[test]
    fn draws_follows_components_through_dangling_and_repeated_bases() {
        let mut font = font();
        let bases = ["nothing", "Aacute", "Aacute"].map(|b| component(b, Transform::default()));
        put(&mut font, "both", 0, vec![], bases.into());
        let both = font.glyphs().id_of("both").unwrap();
        assert!(draws(&font, both, &fixture::name("acute")));
        assert!(!draws(&font, both, &fixture::name("space")));
    }

    #[test]
    fn remove_component_removes_by_index() {
        let remove = |index| {
            Command::GlyphRemoveComponent(GlyphRemoveComponent {
                id: AACUTE,
                layer: L0,
                index,
            })
        };
        let data = layer_of(&run(remove(0)).unwrap(), "Aacute", 0);
        assert_eq!(data.components, [component("acute", shift(10.0, 0.0))]);
        assert_eq!(code(run(remove(2))), ErrorCode::InvalidField);
    }

    #[test]
    fn anchors_are_added_moved_and_removed() {
        let add = |name: &str| {
            Command::GlyphAddAnchor(GlyphAddAnchor {
                id: AACUTE,
                layer: L0,
                name: name.into(),
                x: 300.0,
                y: 720.0,
            })
        };
        let added = run(add("top")).unwrap();
        let data = layer_of(&added, "Aacute", 0);
        assert_eq!(data.anchors[0].name.as_ref().map(Name::as_str), Some("top"));
        assert_eq!((data.anchors[0].x, data.anchors[0].y), (300.0, 720.0));
        assert_eq!(
            added.touched,
            BTreeSet::from([Touched::GlyphLayer(GlyphId(2), LayerId(0))])
        );
        assert_eq!(code(run(add(""))), ErrorCode::InvalidName);
        assert_eq!(code(run(add("top\u{fffe}"))), ErrorCode::InvalidName);

        let move_to = |x: f64, index| {
            Command::GlyphMoveAnchor(GlyphMoveAnchor {
                id: AACUTE,
                layer: L0,
                index,
                x,
                y: 720.0,
            })
        };
        let moved = reduce(&added.state, &move_to(310.0, 0)).unwrap();
        assert_eq!(layer_of(&moved, "Aacute", 0).anchors[0].x, 310.0);
        assert!(
            reduce(&added.state, &move_to(300.0, 0))
                .unwrap()
                .touched
                .is_empty()
        );
        assert_eq!(
            reduce(&added.state, &move_to(0.0, 1)).unwrap_err().code,
            ErrorCode::InvalidField
        );
        assert_eq!(
            reduce(&added.state, &move_to(f64::NAN, 0))
                .unwrap_err()
                .code,
            ErrorCode::InvalidField
        );

        let remove = |index| {
            Command::GlyphRemoveAnchor(GlyphRemoveAnchor {
                id: AACUTE,
                layer: L0,
                index,
            })
        };
        let removed = reduce(&moved.state, &remove(0)).unwrap();
        assert!(layer_of(&removed, "Aacute", 0).anchors.is_empty());
        assert_eq!(
            reduce(&removed.state, &remove(0)).unwrap_err().code,
            ErrorCode::InvalidField
        );
    }
}
