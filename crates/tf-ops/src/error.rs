//! Why an operation refuses a font.

use tf_geometry::BooleanError;
use tf_model::{LayerId, ModelError, Name};

/// An operation failed on a glyph; the font it was given is unchanged.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum OpError {
    #[error("glyph {glyph}: its components nest too deeply or form a cycle")]
    ComponentCycle { glyph: Name },
    /// The component's base does not exist, or not in the layer that uses it (a sparse
    /// master): its outline there is not known.
    #[error("glyph {glyph}, {layer}: the component base {base} is missing")]
    MissingBase {
        glyph: Name,
        layer: LayerId,
        base: Name,
    },
    #[error("glyph {glyph}: its components add up to too many points")]
    TooLarge { glyph: Name },
    #[error("glyph {glyph}: {reason}")]
    Boolean { glyph: Name, reason: BooleanError },
    /// The result breaks a model rule, such as a coordinate that became infinite.
    #[error(transparent)]
    Model(#[from] ModelError),
}
