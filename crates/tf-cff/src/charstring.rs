//! Type 2 charstrings (TN #5177 §4.1) for rounded subpaths, without hints or subroutines.
//!
//! One path operator can draw several segments and leave out coordinates that are 0. Which
//! ones apply overlaps, so the encoder picks the combination that takes the fewest bytes.

use crate::OutlineError;
use crate::encode::{charstring_int, charstring_int_len};
use crate::outline::{IntPoint, Segment, Subpath};

const VMOVETO: u8 = 4;
const ENDCHAR: u8 = 14;
const RMOVETO: u8 = 21;
const HMOVETO: u8 = 22;

/// TN #5177 Appendix B: the longest charstring.
const MAX_CHARSTRING_LEN: usize = 65_535;
/// TN #5177 Appendix B: the most operands on the stack.
const MAX_OPERANDS: usize = 48;

/// A segment relative to its start: the deltas between its points.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Line(IntPoint),
    Curve(IntPoint, IntPoint, IntPoint),
}

/// The operators that draw segments, by their names in the specification.
#[allow(clippy::enum_variant_names)]
#[derive(Debug, Clone, Copy, PartialEq)]
enum PathOp {
    /// Any lines.
    RLineTo,
    /// Lines that alternate between horizontal and vertical, the first one horizontal.
    HLineTo,
    /// The same, the first one vertical.
    VLineTo,
    /// Any curves.
    RRCurveTo,
    /// Curves that start and end horizontally; the first may start in any direction.
    HHCurveTo,
    /// Curves that start and end vertically; the first may start in any direction.
    VVCurveTo,
    /// Curves that start horizontally and end vertically, then the other way round, and so
    /// on; the last may end in any direction.
    HVCurveTo,
    /// The same, the first one starting vertically.
    VHCurveTo,
}

/// Whether an operator can draw a segment.
#[derive(Debug, PartialEq)]
enum Fit {
    No,
    Yes,
    /// Yes, but no other segment after it.
    Last,
}

impl PathOp {
    const ALL: [Self; 8] = [
        Self::HLineTo,
        Self::VLineTo,
        Self::RLineTo,
        Self::HHCurveTo,
        Self::VVCurveTo,
        Self::HVCurveTo,
        Self::VHCurveTo,
        Self::RRCurveTo,
    ];

    fn code(self) -> u8 {
        match self {
            Self::RLineTo => 5,
            Self::HLineTo => 6,
            Self::VLineTo => 7,
            Self::RRCurveTo => 8,
            Self::VVCurveTo => 26,
            Self::HHCurveTo => 27,
            Self::VHCurveTo => 30,
            Self::HVCurveTo => 31,
        }
    }

    /// Appends the operands for `step`, the `nth` segment this operator draws (from 0).
    fn push(self, nth: usize, step: Step, operands: &mut Vec<i64>) -> Fit {
        let even = nth.is_multiple_of(2);
        match (self, step) {
            (Self::RLineTo, Step::Line((dx, dy))) => operands.extend([dx, dy]),
            (Self::HLineTo | Self::VLineTo, Step::Line((dx, dy))) => {
                let horizontal = even == (self == Self::HLineTo);
                let (along, across) = if horizontal { (dx, dy) } else { (dy, dx) };
                if across != 0 {
                    return Fit::No;
                }
                operands.push(along);
            }
            (Self::RRCurveTo, Step::Curve(a, b, c)) => {
                operands.extend([a.0, a.1, b.0, b.1, c.0, c.1]);
            }
            (Self::HHCurveTo | Self::VVCurveTo, Step::Curve(a, b, c)) => {
                let flip = |(x, y)| {
                    if self == Self::HHCurveTo {
                        (x, y)
                    } else {
                        (y, x)
                    }
                };
                let ((along, across), (end, end_across)) = (flip(a), flip(c));
                if end_across != 0 || (across != 0 && nth > 0) {
                    return Fit::No;
                }
                if across != 0 {
                    operands.push(across);
                }
                operands.extend([along, b.0, b.1, end]);
            }
            (Self::HVCurveTo | Self::VHCurveTo, Step::Curve(a, b, c)) => {
                let horizontal = even == (self == Self::HVCurveTo);
                let flip = |(x, y)| if horizontal { (x, y) } else { (y, x) };
                let ((along, across), (end_across, end)) = (flip(a), flip(c));
                if across != 0 {
                    return Fit::No;
                }
                operands.extend([along, b.0, b.1, end]);
                if end_across != 0 {
                    operands.push(end_across);
                    return Fit::Last;
                }
            }
            _ => return Fit::No,
        }
        Fit::Yes
    }
}

/// The Type 2 charstring: the width delta (if any) first, then the subpaths, relative to
/// the current point, then `endchar`.
pub(crate) fn charstring(
    subpaths: &[Subpath],
    width: Option<i64>,
) -> Result<Vec<u8>, OutlineError> {
    let mut out = Vec::new();
    numbers(&mut out, width.as_slice())?;
    let mut current = (0, 0);
    for subpath in subpaths {
        match minus(subpath.start, current) {
            (dx, 0) => operator(&mut out, &[dx], HMOVETO)?,
            (0, dy) => operator(&mut out, &[dy], VMOVETO)?,
            (dx, dy) => operator(&mut out, &[dx, dy], RMOVETO)?,
        }
        current = subpath.start;
        let mut steps = Vec::with_capacity(subpath.segments.len());
        for segment in &subpath.segments {
            let (step, end) = match *segment {
                Segment::Line(p) => (Step::Line(minus(p, current)), p),
                Segment::Curve(a, b, c) => {
                    let step = Step::Curve(minus(a, current), minus(b, a), minus(c, b));
                    (step, c)
                }
            };
            steps.push(step);
            current = end;
        }
        draw(&mut out, &steps)?;
    }
    out.push(ENDCHAR);
    if out.len() > MAX_CHARSTRING_LEN {
        return Err(OutlineError::TooLong(out.len()));
    }
    Ok(out)
}

/// Writes the segments with the fewest bytes. From the last segment to the first, it finds
/// the operator to use there: the one whose bytes, plus the fewest for the segments after
/// it, are least.
fn draw(out: &mut Vec<u8>, steps: &[Step]) -> Result<(), OutlineError> {
    // For each segment: the bytes from there to the end, the operator, and where it stops.
    let mut best = vec![(usize::MAX, PathOp::RLineTo, 0); steps.len()];
    let mut operands = Vec::with_capacity(MAX_OPERANDS + 6);
    for start in (0..steps.len()).rev() {
        for op in PathOp::ALL {
            operands.clear();
            let (mut bytes, mut counted) = (1, 0);
            for (nth, &step) in steps[start..].iter().enumerate() {
                let fit = op.push(nth, step, &mut operands);
                if fit == Fit::No || operands.len() > MAX_OPERANDS {
                    break;
                }
                let new = operands[counted..].iter();
                bytes += new.map(|&v| charstring_int_len(v)).sum::<usize>();
                counted = operands.len();
                let end = start + nth + 1;
                let total = bytes + best.get(end).map_or(0, |next| next.0);
                // Of two equally short ways, the one with the longer run.
                let (shortest, _, longest) = best[start];
                if total < shortest || (total == shortest && end > longest) {
                    best[start] = (total, op, end);
                }
                if fit == Fit::Last {
                    break;
                }
            }
        }
    }
    let mut start = 0;
    while let Some(&(_, op, end)) = best.get(start) {
        operands.clear();
        for (nth, &step) in steps[start..end].iter().enumerate() {
            op.push(nth, step, &mut operands);
        }
        operator(out, &operands, op.code())?;
        start = end;
    }
    Ok(())
}

fn operator(out: &mut Vec<u8>, operands: &[i64], code: u8) -> Result<(), OutlineError> {
    numbers(out, operands)?;
    out.push(code);
    Ok(())
}

fn numbers(out: &mut Vec<u8>, values: &[i64]) -> Result<(), OutlineError> {
    values
        .iter()
        .try_for_each(|&v| charstring_int(out, v).map_err(OutlineError::OutOfRange))
}

fn minus(a: IntPoint, b: IntPoint) -> IntPoint {
    (a.0 - b.0, a.1 - b.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The charstring of one subpath from (0, 0), as numbers and operator names. It drops
    /// the `0 hmoveto` and the `endchar`.
    fn encoded(steps: &[Step]) -> String {
        let mut segments = Vec::new();
        let mut at = (0, 0);
        let mut go = |d: IntPoint| {
            at = (at.0 + d.0, at.1 + d.1);
            at
        };
        for step in steps {
            segments.push(match *step {
                Step::Line(d) => Segment::Line(go(d)),
                Step::Curve(a, b, c) => Segment::Curve(go(a), go(b), go(c)),
            });
        }
        let start = (0, 0);
        let bytes = charstring(&[Subpath { start, segments }], None).unwrap();
        assert_eq!(bytes[..2], [139, 22]);
        let (mut words, mut i) = (Vec::new(), 2);
        while bytes[i] != ENDCHAR {
            let op = PathOp::ALL.into_iter().find(|op| op.code() == bytes[i]);
            words.push(match op {
                Some(op) => format!("{op:?}"),
                None => {
                    assert!((32..=246).contains(&bytes[i]), "only small numbers here");
                    (i32::from(bytes[i]) - 139).to_string()
                }
            });
            i += 1;
        }
        words.join(" ")
    }

    use Step::{Curve, Line};

    #[test]
    fn slanted_lines_share_one_operator() {
        assert_eq!(
            encoded(&[Line((1, 2)), Line((3, 4)), Line((5, 6))]),
            "1 2 3 4 5 6 RLineTo"
        );
    }

    #[test]
    fn lines_along_the_axes_take_one_number_each() {
        let (h, v) = (Line((7, 0)), Line((0, 8)));
        assert_eq!(encoded(&[h, v, h]), "7 8 7 HLineTo");
        assert_eq!(encoded(&[v, h, v]), "8 7 8 VLineTo");
        // Two in the same direction do not alternate.
        assert_eq!(encoded(&[h, h]), "7 HLineTo 7 HLineTo");
    }

    #[test]
    fn a_single_short_zero_does_not_split_a_run() {
        // `3 4 rlineto 7 hlineto 5 6 rlineto` would take one byte more.
        assert_eq!(
            encoded(&[Line((3, 4)), Line((7, 0)), Line((5, 6))]),
            "3 4 7 0 5 6 RLineTo"
        );
    }

    #[test]
    fn curves_use_the_form_that_leaves_out_their_zeros() {
        let any = Curve((1, 2), (3, 4), (5, 6));
        let (hh, vv) = (Curve((1, 0), (3, 4), (5, 0)), Curve((0, 2), (3, 4), (0, 6)));
        let (hv, vh) = (Curve((1, 0), (3, 4), (0, 6)), Curve((0, 2), (3, 4), (5, 0)));
        assert_eq!(encoded(&[any, any]), "1 2 3 4 5 6 1 2 3 4 5 6 RRCurveTo");
        assert_eq!(encoded(&[hh, hh]), "1 3 4 5 1 3 4 5 HHCurveTo");
        assert_eq!(encoded(&[vv, vv]), "2 3 4 6 2 3 4 6 VVCurveTo");
        assert_eq!(encoded(&[hv, vh, hv]), "1 3 4 6 2 3 4 5 1 3 4 6 HVCurveTo");
        assert_eq!(encoded(&[vh, hv]), "2 3 4 5 1 3 4 6 VHCurveTo");
    }

    #[test]
    fn the_odd_end_of_a_curve_run_takes_one_more_number() {
        let (into_h, into_v) = (Curve((1, 2), (3, 4), (5, 0)), Curve((1, 2), (3, 4), (0, 6)));
        assert_eq!(encoded(&[into_h]), "2 1 3 4 5 HHCurveTo");
        assert_eq!(encoded(&[into_v]), "1 2 3 4 6 VVCurveTo");
        let (from_h, from_v) = (Curve((1, 0), (3, 4), (5, 6)), Curve((0, 2), (3, 4), (5, 6)));
        assert_eq!(encoded(&[from_h]), "1 3 4 6 5 HVCurveTo");
        assert_eq!(encoded(&[from_v]), "2 3 4 5 6 VHCurveTo");
        // After such an end the run is over.
        assert_eq!(
            encoded(&[from_h, from_h]),
            "1 3 4 6 5 HVCurveTo 1 3 4 6 5 HVCurveTo"
        );
    }

    #[test]
    fn runs_split_at_48_operands() {
        let counts = |step, n| {
            let text = encoded(&vec![step; n]);
            let runs = text.split_inclusive("To");
            runs.map(|run| run.split_whitespace().count() - 1)
                .collect::<Vec<_>>()
        };
        assert_eq!(counts(Line((1, 2)), 25), [48, 2]);
        assert_eq!(counts(Curve((1, 2), (3, 4), (5, 6)), 9), [48, 6]);
        assert_eq!(counts(Curve((1, 0), (3, 4), (5, 0)), 13), [48, 4]);
    }

    #[test]
    fn moves_along_an_axis_take_one_number() {
        let at = |start| Subpath {
            start,
            segments: vec![Segment::Line((50, 60))],
        };
        let first = |start| charstring(&[at(start)], None).unwrap()[..3].to_vec();
        assert_eq!(first((9, 0))[..2], [148, HMOVETO]);
        assert_eq!(first((0, 9))[..2], [148, VMOVETO]);
        assert_eq!(first((9, 9)), [148, 148, RMOVETO]);
    }

    #[test]
    fn the_width_comes_first() {
        let square = Subpath {
            start: (10, 20),
            segments: vec![Segment::Line((110, 20)), Segment::Line((110, 120))],
        };
        // -5 | 10 20 rmoveto | 100 100 hlineto | endchar
        assert_eq!(
            charstring(&[square], Some(-5)).unwrap(),
            [134, 149, 159, 21, 239, 239, 6, 14]
        );
    }
}
