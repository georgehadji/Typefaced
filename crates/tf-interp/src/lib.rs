//! Instances of a designspace: glyph data or a whole font at a location between the masters.
//!
//! [`instance`] makes a static font, [`instance_glyphs`] only its glyphs, both with the
//! OpenType variation model. [`check_compatibility`] lists what stops glyphs from
//! interpolating. Pure: no I/O.

mod axes;
mod compat;
mod glyphs;
mod info;
mod instance;
mod kerning;
mod masters;
mod model;
mod rules;

pub use compat::{Incompatibility, Mismatch, check_compatibility};
pub use glyphs::instance_glyphs;
pub use instance::{check_instance, instance, master};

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
    #[error("the instance names location label {label:?}, which the designspace does not have")]
    UnknownLabel { label: String },
    #[error("a designspace rule substitutes glyph {glyph:?}, which the default master lacks")]
    MissingSubstitute { glyph: String },
    #[error("designspace rules put glyph {glyph:?} in the place of two glyphs at this location")]
    SharedSubstitute { glyph: String },
    #[error(transparent)]
    Model(#[from] tf_model::ModelError),
    #[error(transparent)]
    Incompatible(#[from] Incompatibility),
}
