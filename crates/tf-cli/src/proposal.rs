//! `typefaced proposal`: a person reviews what an agent did without the app (M3 gate G1). The
//! work is in [`tf_engine::proposal`]; this file shows it and asks.
//!
//! Every text comes from a font or an agent, so all of it goes through [`plain`] or
//! [`plain_json`]: none can move the cursor, hide itself or swap the order of what is read.

use std::fmt::Write as _;
use std::io::{self, BufRead, IsTerminal as _};
use std::time::{SystemTime, UNIX_EPOCH};

use tf_commands::sandbox::{Change, DiffLine};
use tf_engine::Engine;
use tf_engine::proposal::{self, Accepted, Listed, Review};
use tf_io::ProposalFolder;
use tf_platform::AppDirs;

use crate::{Failure, Report, print, print_error};

/// The most characters of one text: a longer one could push the rest off the screen.
const MAX_SHOWN: usize = 200;
/// The most spaces in a row, for the same reason: they can wrap a line where a text wants.
const MAX_SPACES: usize = 16;

/// The folder to use instead of the user's own.
const DATA_DIR: &str = "TYPEFACED_DATA_DIR";

pub fn run(args: &[&str], engine: &Engine) -> Report {
    let result = match *args {
        ["list"] => store().and_then(|store| {
            let listed = proposal::list(&store).map_err(Failure::Engine)?;
            Ok(list_text(&listed, now_ms()))
        }),
        ["show", id] => show(engine, id).map(|review| review_text(&review)),
        ["show", id, "--json"] | ["show", "--json", id] => show(engine, id).and_then(|review| {
            let json = serde_json::to_string_pretty(&review)
                .map_err(|e| Failure::Refused(e.to_string()))?;
            Ok(plain_json(&json) + "\n")
        }),
        ["discard", id] => store().and_then(|store| {
            proposal::discard(&store, id).map_err(Failure::Engine)?;
            Ok(format!("discarded {id}\n"))
        }),
        ["accept", id] => return accept(engine, id),
        _ => Err(Failure::Usage(
            "proposal needs list, show <id>, accept <id> or discard <id>".to_owned(),
        )),
    };
    Report {
        result,
        warnings: Vec::new(),
    }
}

fn store() -> Result<ProposalFolder, Failure> {
    let dirs = match std::env::var_os(DATA_DIR).filter(|folder| !folder.is_empty()) {
        Some(folder) => {
            let dirs = AppDirs::at(folder);
            let folder = plain(&dirs.data().display().to_string());
            print_error(format_args!(
                "note: {DATA_DIR} is set, so the data folder is {folder}"
            ));
            Some(dirs)
        }
        None => AppDirs::for_user(),
    };
    dirs.map(|dirs| ProposalFolder::new(dirs.proposals()))
        .ok_or_else(|| Failure::Refused(format!("there is no data folder: set {DATA_DIR}")))
}

fn show(engine: &Engine, id: &str) -> Result<Review, Failure> {
    proposal::show(engine, &store()?, id).map_err(Failure::Engine)
}

fn accept(engine: &Engine, id: &str) -> Report {
    // A program could answer for the person, or keep the changes from them.
    if !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
        let message = "a person has to accept a proposal: run this in a terminal";
        return Failure::Refused(message.to_owned()).into();
    }
    let store = match store() {
        Ok(store) => store,
        Err(failure) => return failure.into(),
    };
    let confirm = |review: &Review| {
        let question = format!(
            "{}\n{}.\nApply this to {} and save it? [y/N] ",
            review_text(review),
            counts(review),
            plain(&review.project)
        );
        print(&question).is_ok() && is_yes(io::stdin().lock())
    };
    match proposal::accept(engine, &store, id, confirm) {
        Ok(Accepted::Saved(warnings)) => Report {
            result: Ok("saved\n".to_owned()),
            warnings,
        },
        Ok(Accepted::Declined) => Report {
            result: Ok("nothing changed; the proposal is kept\n".to_owned()),
            warnings: Vec::new(),
        },
        Err(error) => Failure::Engine(error).into(),
    }
}

/// Anything but a yes is a no, the end of the input too.
fn is_yes(mut input: impl BufRead) -> bool {
    let mut line = String::new();
    let read = input.read_line(&mut line).is_ok();
    read && matches!(line.trim().to_lowercase().as_str(), "y" | "yes")
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn list_text(listed: &[Listed], now_ms: u64) -> String {
    if listed.is_empty() {
        return "no proposals\n".to_owned();
    }
    let mut out = String::new();
    for (id, file) in listed {
        let _ = match file {
            Ok(file) => writeln!(
                out,
                "{id}  {}  {}  {}\n  {}",
                age(now_ms.saturating_sub(file.created_ms)),
                quoted(&file.client),
                plain(&file.project),
                quoted(&file.summary)
            ),
            Err(error) => writeln!(out, "{id}  cannot be read: {}", plain(&error.message)),
        };
    }
    out
}

fn age(ms: u64) -> String {
    let minutes = ms / 60_000;
    let (count, unit) = match minutes {
        0..60 => (minutes, "minute"),
        60..1440 => (minutes / 60, "hour"),
        _ => (minutes / 1440, "day"),
    };
    let s = if count == 1 { "" } else { "s" };
    format!("{count} {unit}{s} ago")
}

fn review_text(review: &Review) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "project: {}", plain(&review.project));
    let _ = writeln!(out, "made by: {}", quoted(&review.client));
    let _ = writeln!(out, "it says: {}", quoted(&review.summary));
    for warning in &review.warnings {
        let _ = writeln!(out, "warning: {}", short(warning));
    }
    let _ = writeln!(out, "changes: {}", counts(review));
    for change in &review.changes {
        let sign = match change.change {
            Change::Added => "added",
            Change::Removed => "deleted",
            Change::Modified if change.loses() => "emptied",
            Change::Modified => "changed",
        };
        let (before, after) = (change.before.as_deref(), change.after.as_deref());
        let _ = writeln!(
            out,
            "  {sign} {}{}",
            short(&change.what),
            from_to(before, after)
        );
        for detail in &change.details {
            let (before, after) = (detail.before.as_deref(), detail.after.as_deref());
            let _ = writeln!(out, "    {}{}", short(&detail.what), from_to(before, after));
        }
        for line in &change.lines {
            let _ = match line {
                DiffLine::Removed { line, text } => writeln!(out, "    -{line}: {}", short(text)),
                DiffLine::Added { line, text } => writeln!(out, "    +{line}: {}", short(text)),
            };
        }
    }
    out
}

/// An old and a new value. Every value is in quotes, so none can pass for the words around it.
fn from_to(before: Option<&str>, after: Option<&str>) -> String {
    match (before, after) {
        (Some(old), Some(new)) if old == new => format!(": {} (edited)", quoted(new)),
        (Some(old), Some(new)) => format!(": {} -> {}", quoted(old), quoted(new)),
        (Some(old), None) => format!(": {} -> nothing", quoted(old)),
        (None, Some(new)) => format!(": {}", quoted(new)),
        (None, None) => String::new(),
    }
}

/// How many changes of each kind: a long list leaves the screen before the question comes.
fn counts(review: &Review) -> String {
    let count = |kind: Change| {
        let changes = review.changes.iter();
        changes.filter(|change| change.change == kind).count()
    };
    let emptied = review
        .changes
        .iter()
        .filter(|c| c.change == Change::Modified && c.loses());
    let emptied = emptied.count();
    format!(
        "{} deleted, {emptied} emptied, {} changed, {} added",
        count(Change::Removed),
        count(Change::Modified) - emptied,
        count(Change::Added)
    )
}

/// The start of [`plain`] `text`, and how much is left out.
fn cut(text: &str) -> (String, String) {
    let text = plain(text);
    let left = text.chars().count().saturating_sub(MAX_SHOWN);
    let note = match left {
        0 => String::new(),
        _ => format!("... ({left} more characters)"),
    };
    (text.chars().take(MAX_SHOWN).collect(), note)
}

fn short(text: &str) -> String {
    let (start, note) = cut(text);
    start + &note
}

fn quoted(text: &str) -> String {
    let (start, note) = cut(text);
    format!("\"{}\"{note}", start.replace('"', "\\\""))
}

/// Whether a terminal obeys the character instead of showing it, or shows nothing for it: a
/// control code, a format character that hides text or turns its direction, or a space that is
/// not the usual one.
fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{2800}'
            | '\u{3000}' | '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
            | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e0fff}')
}

/// `text` for the terminal, on one line: hidden characters become `\u{…}`, so that a person
/// sees them. A tab becomes spaces.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut spaces = 0;
    for c in text.chars() {
        spaces = if c == ' ' { spaces + 1 } else { 0 };
        if c == '\t' {
            out.push_str("    ");
        } else if is_hidden(c) || spaces > MAX_SPACES {
            out.extend(c.escape_unicode());
        } else {
            out.push(c);
        }
    }
    out
}

/// The same for JSON, which stays the same JSON: outside its strings are no hidden characters
/// but line feeds.
fn plain_json(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if c != '\n' && is_hidden(c) {
            for unit in c.encode_utf16(&mut [0; 2]) {
                let _ = write!(out, "\\u{unit:04x}");
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tf_engine::proposal::{Detail, ReviewChange};

    const EVIL: &str = "a\u{1b}[2J\u{9b}1A\r\nb\u{202e}c\u{e0041}";

    #[test]
    fn nothing_in_a_review_can_steer_the_terminal() {
        let line = DiffLine::Added {
            line: 1,
            text: EVIL.into(),
        };
        let review = Review {
            created_ms: 0,
            client: EVIL.into(),
            project: EVIL.into(),
            summary: EVIL.into(),
            changes: vec![ReviewChange {
                what: EVIL.into(),
                change: Change::Removed,
                before: Some(EVIL.into()),
                after: Some(EVIL.into()),
                lines: vec![line],
                details: vec![Detail {
                    what: EVIL.into(),
                    before: Some(EVIL.into()),
                    after: None,
                }],
            }],
            warnings: vec![EVIL.into()],
        };
        let text = review_text(&review);
        assert!(!text.chars().any(|c| c != '\n' && is_hidden(c)), "{text:?}");
        assert_eq!(text.lines().count(), 8);
        assert!(text.contains(r"a\u{1b}[2J\u{9b}1A\u{d}\u{a}b\u{202e}c\u{e0041}"));

        let json = plain_json(&serde_json::to_string_pretty(&review).unwrap());
        assert!(!json.chars().any(|c| c != '\n' && is_hidden(c)), "{json:?}");
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["summary"], EVIL);
    }

    #[test]
    fn a_long_text_cannot_hide_the_others() {
        let text = quoted(&format!("say \"{}", "x".repeat(1_000)));
        assert!(text.starts_with(r#""say \"xx"#), "{text}");
        assert!(text.ends_with(r#"xx"... (805 more characters)"#), "{text}");
        assert_eq!(plain("\ta"), "    a");
        let wide = plain(&" ".repeat(MAX_SPACES + 1));
        assert_eq!(wide, " ".repeat(MAX_SPACES) + r"\u{20}");
        assert_eq!(plain("\u{3000}\u{a0}"), r"\u{3000}\u{a0}");
        assert_eq!(from_to(Some("a"), Some("a")), r#": "a" (edited)"#);
        assert_eq!(from_to(Some("a"), None), r#": "a" -> nothing"#);
    }

    #[test]
    fn only_a_yes_is_a_yes() {
        for yes in ["y\n", "Y\r\n", " yes \n", "YES"] {
            assert!(is_yes(yes.as_bytes()), "{yes:?}");
        }
        for no in ["", "\n", "n\n", "yess\n", "\ny\n"] {
            assert!(!is_yes(no.as_bytes()), "{no:?}");
        }
        assert!(!is_yes(&b"\xff\n"[..]));
    }

    #[test]
    fn ages_are_in_the_largest_unit() {
        let minute = 60_000;
        for (ms, text) in [
            (0, "0 minutes ago"),
            (minute, "1 minute ago"),
            (119 * minute, "1 hour ago"),
            (72 * 60 * minute, "3 days ago"),
        ] {
            assert_eq!(age(ms), text);
        }
    }
}
