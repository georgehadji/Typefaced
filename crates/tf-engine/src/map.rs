//! DTO ↔ model conversions (plan deviation 4: commands carry wire DTOs, the engine maps
//! them to `tf-model` types) and the mapping of model errors to stable error codes.
//! Conversions that only one command family needs live in that family's reducer file.

use std::sync::Arc;

use tf_commands::command as dto;
use tf_commands::{CommandError, ErrorCode, PackedOutline};
use tf_geometry::flags;
use tf_model::{
    Contour, Font, Glyph, GlyphId, LayerId, ModelError, Name, PointKind, Source, SourceId,
    Transform,
};

pub(crate) fn glyph_id(id: dto::GlyphId) -> GlyphId {
    GlyphId(id.0)
}

pub(crate) fn layer_id(id: dto::LayerId) -> LayerId {
    LayerId(id.0)
}

/// The live glyph `id`; `E_GLYPH_NOT_FOUND` when there is none.
pub(crate) fn glyph(font: &Font, id: GlyphId) -> Result<&Arc<Glyph>, CommandError> {
    font.glyph(id)
        .ok_or_else(|| CommandError::new(ErrorCode::GlyphNotFound, format!("no glyph {}", id.0)))
}

/// The source a font-data command or query names; the default source for `null`.
/// `E_SOURCE_NOT_FOUND` when there is no such source.
pub(crate) fn source(
    font: &Font,
    id: Option<dto::SourceId>,
) -> Result<(SourceId, &Arc<Source>), CommandError> {
    let id = id.map_or(font.default_source(), |id| SourceId(id.0));
    font.source(id)
        .map(|source| (id, source))
        .ok_or_else(|| CommandError::new(ErrorCode::SourceNotFound, format!("no source {}", id.0)))
}

/// Contours as a packed outline (§7.2). The packed form has no `move` type: the first point
/// of an open contour is packed as a line point.
// shortcut: open contours read back as closed; Step 6 decides how the packed form marks them.
pub(crate) fn packed_outline(contours: &[Contour]) -> PackedOutline {
    let mut packed = PackedOutline {
        coords: Vec::new(),
        flags: Vec::new(),
        contour_ends: Vec::new(),
    };
    for contour in contours {
        for point in &contour.points {
            packed.coords.extend([point.x, point.y]);
            let kind = match point.kind {
                PointKind::OffCurve => flags::OFF_CURVE,
                PointKind::Move | PointKind::Line => flags::LINE,
                PointKind::Curve => flags::CURVE,
                PointKind::QCurve => flags::QCURVE,
            };
            packed
                .flags
                .push(kind | if point.smooth { flags::SMOOTH } else { 0 });
        }
        // The model refuses empty contours, so every end is the index of a point.
        let end = packed.flags.len().saturating_sub(1);
        packed.contour_ends.push(count(end));
    }
    packed
}

/// A model transform as its wire form.
pub(crate) fn transform(t: &Transform) -> dto::Transform {
    dto::Transform {
        xx: t.x_scale,
        xy: t.xy_scale,
        yx: t.yx_scale,
        yy: t.y_scale,
        dx: t.x_offset,
        dy: t.y_offset,
    }
}

/// A count or index as a wire `u32` (IPC integers are 32 bits; nothing a client counts
/// comes near `u32::MAX`).
pub(crate) fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// A glyph name; `E_INVALID_NAME` when it breaks the UFO name rules.
pub(crate) fn name(name: &str) -> Result<Name, CommandError> {
    Name::new(name).map_err(model_error)
}

/// A Unicode scalar value; `E_INVALID_FIELD` for a surrogate or a value above U+10FFFF.
pub(crate) fn codepoint(value: u32) -> Result<char, CommandError> {
    char::from_u32(value).ok_or_else(|| {
        CommandError::new(
            ErrorCode::InvalidField,
            format!("U+{value:04X} is not a Unicode scalar value"),
        )
    })
}

/// A finite number of font units; `E_INVALID_FIELD` for NaN or an infinity (a NaN would
/// also make two equal fonts compare unequal).
pub(crate) fn units(field: &str, value: f64) -> Result<f64, CommandError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(CommandError::new(
            ErrorCode::InvalidField,
            format!("{field} must be a finite number, not {value}"),
        ))
    }
}

/// The stable code of a model error; the message is the model's.
pub(crate) fn model_error(error: ModelError) -> CommandError {
    use ModelError as M;
    // No wildcard: a new model error must pick its code here.
    let code = match &error {
        M::InvalidName(_) => ErrorCode::InvalidName,
        M::NameInUse(_) | M::DuplicateLayerName { .. } => ErrorCode::NameInUse,
        M::GlyphNotFound(_) => ErrorCode::GlyphNotFound,
        M::SourceNotFound(_) => ErrorCode::SourceNotFound,
        M::LayerNotFound(_) => ErrorCode::LayerNotFound,
        M::InvalidContour { .. } => ErrorCode::InvalidOutline,
        M::TableFull => ErrorCode::LimitExceeded,
        M::InvalidIdentifier(_)
        | M::InvalidColor(_)
        | M::LayerInUse(_)
        | M::DuplicateLayerId(_)
        | M::NoLayers(_)
        | M::SourceExists(_)
        | M::DuplicateCodepoint { .. }
        | M::DuplicateIdentifier { .. }
        | M::ObjectLibWithoutIdentifier { .. }
        | M::NoGlyphLayers(_)
        | M::ReservedKey(_) => ErrorCode::InvalidField,
    };
    CommandError::new(code, error.to_string())
}

#[cfg(test)]
mod tests {
    use tf_model::{ContourError, Identifier, ObjectOwner, SourceId};

    use super::*;

    fn n(s: &str) -> Name {
        Name::new(s).unwrap()
    }

    #[test]
    fn ids_and_values_map_to_the_model() {
        assert_eq!(glyph_id(dto::GlyphId(3)), GlyphId(3));
        assert_eq!(layer_id(dto::LayerId(2)), LayerId(2));
        assert_eq!(name("A.alt").unwrap().as_str(), "A.alt");
        assert_eq!(name("").unwrap_err().code, ErrorCode::InvalidName);
        assert_eq!(codepoint(0x41), Ok('A'));
        let surrogate = codepoint(0xD800).unwrap_err();
        assert_eq!(surrogate.code, ErrorCode::InvalidField);
        assert!(surrogate.message.contains("U+D800"));
        assert_eq!(
            codepoint(0x11_0000).unwrap_err().code,
            ErrorCode::InvalidField
        );
        assert_eq!(units("width", -5.5), Ok(-5.5));
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                units("width", bad).unwrap_err().code,
                ErrorCode::InvalidField
            );
        }
    }

    #[test]
    fn contours_pack_with_their_flags_and_ends() {
        use tf_model::Point;
        let point = |x, kind, smooth| Point {
            smooth,
            ..Point::new(x, -x, kind)
        };
        let open = Contour::new(vec![
            point(1.0, PointKind::Move, false),
            point(2.0, PointKind::Line, false),
        ]);
        let curve = Contour::new(vec![
            point(3.0, PointKind::OffCurve, false),
            point(4.0, PointKind::OffCurve, false),
            point(5.0, PointKind::Curve, true),
            point(6.0, PointKind::QCurve, false),
        ]);
        let packed = packed_outline(&[open, curve]);
        assert_eq!(
            packed.coords,
            [
                1.0, -1.0, 2.0, -2.0, 3.0, -3.0, 4.0, -4.0, 5.0, -5.0, 6.0, -6.0
            ]
        );
        assert_eq!(
            packed.flags,
            [
                flags::LINE,
                flags::LINE,
                flags::OFF_CURVE,
                flags::OFF_CURVE,
                flags::CURVE | flags::SMOOTH,
                flags::QCURVE
            ]
        );
        assert_eq!(packed.contour_ends, [1, 5]);
        assert_eq!(packed.validate(), Ok(()));
        assert_eq!(packed_outline(&[]).point_count(), 0);
    }

    #[test]
    fn transforms_and_counts_map_to_the_wire() {
        let t = Transform {
            x_scale: 1.0,
            xy_scale: 2.0,
            yx_scale: 3.0,
            y_scale: 4.0,
            x_offset: 5.0,
            y_offset: 6.0,
        };
        assert_eq!(
            transform(&t),
            dto::Transform {
                xx: 1.0,
                xy: 2.0,
                yx: 3.0,
                yy: 4.0,
                dx: 5.0,
                dy: 6.0
            }
        );
        assert_eq!(count(7), 7);
        assert_eq!(count(usize::MAX), u32::MAX);
    }

    #[test]
    fn every_model_error_has_a_code() {
        let owner = ObjectOwner::FontInfo(SourceId(0));
        let cases = [
            (M::InvalidName("".into()), ErrorCode::InvalidName),
            (M::NameInUse(n("A")), ErrorCode::NameInUse),
            (
                M::DuplicateLayerName {
                    source_id: SourceId(0),
                    name: n("l"),
                },
                ErrorCode::NameInUse,
            ),
            (M::GlyphNotFound(GlyphId(1)), ErrorCode::GlyphNotFound),
            (M::SourceNotFound(SourceId(1)), ErrorCode::SourceNotFound),
            (M::LayerNotFound(LayerId(1)), ErrorCode::LayerNotFound),
            (
                M::InvalidContour {
                    glyph: n("A"),
                    layer: LayerId(0),
                    contour: 0,
                    reason: ContourError::Empty,
                },
                ErrorCode::InvalidOutline,
            ),
            (M::TableFull, ErrorCode::LimitExceeded),
            (M::InvalidIdentifier("x".into()), ErrorCode::InvalidField),
            (M::InvalidColor(2.0), ErrorCode::InvalidField),
            (M::LayerInUse(LayerId(0)), ErrorCode::InvalidField),
            (M::DuplicateLayerId(LayerId(0)), ErrorCode::InvalidField),
            (M::NoLayers(SourceId(0)), ErrorCode::InvalidField),
            (M::SourceExists(SourceId(0)), ErrorCode::InvalidField),
            (
                M::DuplicateCodepoint {
                    glyph: n("A"),
                    layer: LayerId(0),
                    codepoint: 'A',
                },
                ErrorCode::InvalidField,
            ),
            (
                M::DuplicateIdentifier {
                    owner: owner.clone(),
                    identifier: Identifier::new("i").unwrap(),
                },
                ErrorCode::InvalidField,
            ),
            (
                M::ObjectLibWithoutIdentifier { owner },
                ErrorCode::InvalidField,
            ),
            (M::NoGlyphLayers(n("A")), ErrorCode::InvalidField),
            (M::ReservedKey("k".into()), ErrorCode::InvalidField),
        ];
        for (error, code) in cases {
            let message = error.to_string();
            let mapped = model_error(error);
            assert_eq!((mapped.code, mapped.message), (code, message));
        }
    }

    use ModelError as M;
}
