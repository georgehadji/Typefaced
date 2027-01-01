//! The `BooleanEngine` port: boolean operations on outlines (implementation plan §5.2,
//! ADR-0008, M1 deviation 6).
//!
//! Every operation reads its inputs under the non-zero fill rule, the rule of TrueType and
//! CFF outlines, and returns closed contours that do not overlap, wound for that rule
//! (outer contours counter-clockwise in a y-up system, counters clockwise). The engine
//! itself lives in an adapter crate (`tf-boolean`), so this kernel stays free of it and
//! keeps compiling to WASM.

use std::fmt;

use kurbo::BezPath;

/// Why an engine returned no outline.
///
/// Non-exhaustive: an engine may gain a reason to refuse input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum BooleanError {
    /// A coordinate is NaN or infinite.
    NonFinite,
    /// A contour does not end where it starts.
    OpenContour,
    /// A coordinate is finite but larger than the engine handles reliably.
    OutOfRange,
    /// The engine found no result that matches its input.
    Unreliable,
}

impl fmt::Display for BooleanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NonFinite => "a coordinate is NaN or infinite",
            Self::OpenContour => "a contour is not closed",
            Self::OutOfRange => "a coordinate is too large for the engine",
            Self::Unreliable => "the shapes could not be combined reliably",
        })
    }
}

impl std::error::Error for BooleanError {}

/// A boolean operation on two outlines `a` and `b`. Removing the overlaps of an outline is
/// its union with an empty one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BooleanOp {
    Union,
    Intersection,
    Difference,
}

impl BooleanOp {
    /// Whether the result fills a point, given whether `a` and `b` fill it.
    pub fn fills(self, in_a: bool, in_b: bool) -> bool {
        match self {
            Self::Union => in_a || in_b,
            Self::Intersection => in_a && in_b,
            Self::Difference => in_a && !in_b,
        }
    }
}

/// Boolean operations on outlines under the non-zero fill rule.
///
/// `Send + Sync`: glyphs are independent, so export runs them in parallel (ADR-0008).
pub trait BooleanEngine: Send + Sync {
    /// The outline with its overlaps removed: the region where its winding number is not
    /// zero, as contours that do not overlap. Counters stay holes. The output segments
    /// match the input only to within the engine's accuracy.
    fn remove_overlap(&self, path: &BezPath) -> Result<BezPath, BooleanError>;
    /// The area inside `a` or `b`.
    fn union(&self, a: &BezPath, b: &BezPath) -> Result<BezPath, BooleanError>;
    /// The area inside both `a` and `b`.
    fn intersection(&self, a: &BezPath, b: &BezPath) -> Result<BezPath, BooleanError>;
    /// The area inside `a` and outside `b`.
    fn difference(&self, a: &BezPath, b: &BezPath) -> Result<BezPath, BooleanError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_say_what_is_wrong() {
        assert_eq!(
            BooleanError::NonFinite.to_string(),
            "a coordinate is NaN or infinite"
        );
        assert_eq!(
            BooleanError::OpenContour.to_string(),
            "a contour is not closed"
        );
        assert_eq!(
            BooleanError::OutOfRange.to_string(),
            "a coordinate is too large for the engine"
        );
        assert_eq!(
            BooleanError::Unreliable.to_string(),
            "the shapes could not be combined reliably"
        );
    }

    #[test]
    fn operations_fill_what_their_names_say() {
        let table = |op: BooleanOp| {
            [(false, false), (true, false), (false, true), (true, true)]
                .map(|(a, b)| op.fills(a, b))
        };
        assert_eq!(table(BooleanOp::Union), [false, true, true, true]);
        assert_eq!(table(BooleanOp::Intersection), [false, false, false, true]);
        assert_eq!(table(BooleanOp::Difference), [false, true, false, false]);
    }
}
