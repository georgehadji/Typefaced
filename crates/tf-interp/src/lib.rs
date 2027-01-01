//! Instances of a designspace: glyph data at any location between the masters.
//!
//! [`instance_glyphs`] interpolates every glyph with the OpenType variation model, and
//! [`check_compatibility`] lists what stops glyphs from interpolating. Pure: no I/O.

mod axes;
mod compat;
mod glyphs;
mod model;

pub use compat::{Incompatibility, Mismatch, check_compatibility};
pub use glyphs::instance_glyphs;

/// Why an instance cannot be made.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum InterpError {
    #[error("the font has no designspace")]
    NoDesignspace,
    #[error("no master is at the default location")]
    NoDefaultMaster,
    #[error("two masters are at the same location")]
    DuplicateLocation,
    #[error("the location is outside the range of axis {axis:?}")]
    OutOfRange { axis: String },
    #[error("the location names axis {axis:?}, which the designspace does not have")]
    UnknownAxis { axis: String },
    #[error("axis {axis:?} needs minimum <= default <= maximum in design coordinates")]
    InvalidAxis { axis: String },
    #[error("axis {axis:?} is discrete: its values do not interpolate")]
    DiscreteAxis { axis: String },
    #[error("the location has different x and y values on axis {axis:?}")]
    Anisotropic { axis: String },
    #[error("axis mappings (avar2) are not supported")]
    AxisMappings,
    #[error(transparent)]
    Incompatible(#[from] Incompatibility),
}
