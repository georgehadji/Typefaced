//! The line diff of two texts, for the feature code of a [`Proposal`]: what a reviewer reads
//! instead of two whole texts.
//!
//! [`Proposal`]: tf_commands::sandbox::Proposal

use tf_commands::sandbox::DiffLine;

/// The largest table for the longest common subsequence: about 1,000 × 1,000 lines, 4 MB.
// shortcut: a larger change shows every line between the first and the last changed one as
// removed and added; use a linear-space diff (Myers) when feature files get that large.
const MAX_CELLS: usize = 1_000_000;

/// The lines of `old` that are gone and the lines of `new` that were added, in reading order.
pub(crate) fn diff(old: &str, new: &str) -> Vec<DiffLine> {
    let (old, new) = (lines(old), lines(new));
    let prefix = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let (old, new) = (&old[prefix..], &new[prefix..]);
    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (old, new) = (&old[..old.len() - suffix], &new[..new.len() - suffix]);

    let width = new.len() + 1;
    let cells = (old.len() + 1).saturating_mul(width);
    // `common[i * width + j]`: how many lines `old[i..]` and `new[j..]` have in common, in order.
    let mut common = vec![0_u32; if cells <= MAX_CELLS { cells } else { 0 }];
    if !common.is_empty() {
        for i in (0..old.len()).rev() {
            for j in (0..new.len()).rev() {
                common[i * width + j] = if old[i] == new[j] {
                    common[(i + 1) * width + j + 1] + 1
                } else {
                    common[(i + 1) * width + j].max(common[i * width + j + 1])
                };
            }
        }
    }

    let number = |index: usize| u32::try_from(prefix + index + 1).unwrap_or(u32::MAX);
    let mut changes = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < old.len() || j < new.len() {
        let both = i < old.len() && j < new.len();
        if both && !common.is_empty() && old[i] == new[j] {
            (i, j) = (i + 1, j + 1);
        } else if j == new.len()
            || (both
                && (common.is_empty() || common[(i + 1) * width + j] >= common[i * width + j + 1]))
        {
            changes.push(DiffLine::Removed {
                line: number(i),
                text: old[i].to_owned(),
            });
            i += 1;
        } else {
            changes.push(DiffLine::Added {
                line: number(j),
                text: new[j].to_owned(),
            });
            j += 1;
        }
    }
    changes
}

/// The lines of `text` without their `\n`. A `\n` at the end starts an empty last line, so a
/// change of it shows.
fn lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    text.split('\n').collect()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// `-2 b` for a removed line, `+3 c` for an added one.
    fn short(old: &str, new: &str) -> Vec<String> {
        diff(old, new)
            .into_iter()
            .map(|line| match line {
                DiffLine::Removed { line, text } => format!("-{line} {text}"),
                DiffLine::Added { line, text } => format!("+{line} {text}"),
            })
            .collect()
    }

    /// Applies a diff to `old`.
    fn apply(old: &str, changes: &[DiffLine]) -> String {
        let old = lines(old);
        let (mut next, mut out) = (0, Vec::new());
        for change in changes {
            match change {
                DiffLine::Removed { line, text } => {
                    let index = *line as usize - 1;
                    out.extend(&old[next..index]);
                    assert_eq!(old[index], text);
                    next = index + 1;
                }
                DiffLine::Added { line, text } => {
                    while out.len() < *line as usize - 1 {
                        out.push(old[next]);
                        next += 1;
                    }
                    out.push(text);
                }
            }
        }
        out.extend(&old[next..]);
        out.join("\n")
    }

    #[test]
    fn only_the_changed_lines_are_listed() {
        assert_eq!(short("a\nb\nc", "a\nb\nc"), [""; 0]);
        assert_eq!(short("", "a\nb"), ["+1 a", "+2 b"]);
        assert_eq!(short("a\nb", ""), ["-1 a", "-2 b"]);
        assert_eq!(
            short("a\nb\nc\nd", "a\nx\nc\nd\ne"),
            ["-2 b", "+2 x", "+5 e"]
        );
        assert_eq!(short("a", "a\n"), ["+2 "]);
    }

    #[test]
    fn a_change_too_large_for_the_table_is_still_right() {
        let text = |start: u32| {
            let numbers = (start..start + 1_500).map(|n| n.to_string());
            numbers.collect::<Vec<_>>().join("\n")
        };
        let (old, new) = (text(0), text(1));
        let changes = diff(&old, &new);
        assert_eq!(changes.len(), 3_000);
        assert_eq!(apply(&old, &changes), new);
    }

    proptest! {
        #[test]
        fn a_diff_turns_the_old_text_into_the_new_one(
            old in "[ab\n]{0,24}",
            new in "[ab\n]{0,24}",
        ) {
            let changes = diff(&old, &new);
            prop_assert_eq!(apply(&old, &changes), new.clone());
            prop_assert_eq!(changes.is_empty(), old == new);
        }
    }
}
