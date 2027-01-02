//! The audit log as a JSON-lines file: the [`AuditLog`] adapter.

use std::borrow::Cow;
use std::io;
use std::path::PathBuf;

use serde::Serialize;
use tf_ports::{AuditCaller, AuditEntry, AuditLog};

use crate::JsonLines;

/// Most bytes of a text that are written; the rest is cut, with a mark.
// shortcut: the file itself grows without a limit; rotate it when the audit viewer comes (M5).
const MAX_TEXT: usize = 64 * 1024;

/// The audit log in one file.
#[derive(Debug)]
pub struct AuditFile {
    lines: JsonLines,
}

impl AuditFile {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            lines: JsonLines::new(path),
        }
    }
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum CallerLine<'a> {
    App { session: u32 },
    Mcp { client: Cow<'a, str> },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Line<'a> {
    at_ms: u64,
    caller: CallerLine<'a>,
    project: Cow<'a, str>,
    tool: Cow<'a, str>,
    input: Cow<'a, str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Cow<'a, str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<Cow<'a, str>>,
    duration_ms: u64,
}

fn cut(text: &str) -> Cow<'_, str> {
    if text.len() <= MAX_TEXT {
        return text.into();
    }
    let kept = &text[..text.floor_char_boundary(MAX_TEXT)];
    format!("{kept}… [cut: {} bytes in all]", text.len()).into()
}

impl AuditLog for AuditFile {
    fn record(&self, entry: &AuditEntry<'_>) -> io::Result<()> {
        self.lines.append(&Line {
            at_ms: entry.at_ms,
            caller: match entry.caller {
                AuditCaller::App { session } => CallerLine::App { session },
                AuditCaller::Mcp { client } => CallerLine::Mcp {
                    client: cut(client),
                },
            },
            project: entry.project.to_string_lossy(),
            // A client may send any text as a tool name.
            tool: cut(entry.tool),
            input: cut(entry.input),
            result: entry.outcome.ok().map(cut),
            error: entry.outcome.err().map(cut),
            duration_ms: entry.duration_ms,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_folder::TestFolder;
    use serde_json::{Value, json};
    use std::path::Path;

    fn logged(name: &str, entries: &[AuditEntry<'_>]) -> Vec<Value> {
        let folder = TestFolder::new(name);
        let path = folder.join("ai-audit.jsonl");
        let log = AuditFile::new(&path);
        for entry in entries {
            log.record(entry).unwrap();
        }
        let text = std::fs::read_to_string(&path).unwrap();
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn entry<'a>() -> AuditEntry<'a> {
        AuditEntry {
            at_ms: 5,
            caller: AuditCaller::App { session: 3 },
            project: Path::new("a.ufo"),
            tool: "glyph_create",
            input: "{\"name\":\"a\"}",
            outcome: Ok("{}"),
            duration_ms: 7,
        }
    }

    #[test]
    fn a_call_is_one_line_with_its_result_or_its_error() {
        let refused = AuditEntry {
            caller: AuditCaller::Mcp { client: "x\ny" },
            outcome: Err("E_UNKNOWN_TOOL: no"),
            ..entry()
        };
        assert_eq!(
            logged("audit-lines", &[entry(), refused]),
            [
                json!({
                    "atMs": 5, "caller": {"kind": "app", "session": 3}, "project": "a.ufo",
                    "tool": "glyph_create", "input": "{\"name\":\"a\"}", "result": "{}",
                    "durationMs": 7
                }),
                json!({
                    "atMs": 5, "caller": {"kind": "mcp", "client": "x\ny"}, "project": "a.ufo",
                    "tool": "glyph_create", "input": "{\"name\":\"a\"}",
                    "error": "E_UNKNOWN_TOOL: no", "durationMs": 7
                }),
            ]
        );
    }

    #[test]
    fn long_texts_are_cut_between_characters_and_marked() {
        // The limit falls inside an `é`.
        let long = format!("x{}", "é".repeat(MAX_TEXT));
        let fits = "y".repeat(MAX_TEXT);
        let lines = logged(
            "audit-cut",
            &[AuditEntry {
                input: &long,
                outcome: Ok(&fits),
                ..entry()
            }],
        );
        let input = lines[0]["input"].as_str().unwrap();
        let mark = format!("… [cut: {} bytes in all]", long.len());
        let kept = input.strip_suffix(&mark).unwrap();
        assert_eq!(kept.len(), MAX_TEXT - 1);
        assert!(long.starts_with(kept));
        assert_eq!(lines[0]["result"], fits);
    }
}
