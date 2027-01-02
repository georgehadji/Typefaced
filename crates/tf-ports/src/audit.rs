//! The record of what agents did (M3 Step 2.1): [`AuditLog`].

use std::io;
use std::path::Path;

/// Who called a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditCaller<'a> {
    /// A session of the in-app agent.
    App { session: u32 },
    /// An MCP client, by the name it gave itself.
    Mcp { client: &'a str },
}

/// One tool call, refused ones included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditEntry<'a> {
    /// When it began, in milliseconds since the Unix epoch.
    pub at_ms: u64,
    pub caller: AuditCaller<'a>,
    pub project: &'a Path,
    pub tool: &'a str,
    /// The arguments, as JSON text.
    pub input: &'a str,
    /// What the caller got: the result as JSON text, or the error.
    pub outcome: Result<&'a str, &'a str>,
    pub duration_ms: u64,
}

/// An append-only log of tool calls. It holds data of the user's fonts, so it stays on this
/// machine.
pub trait AuditLog: Send + Sync {
    /// Appends one entry. An error means that it is not in the log.
    fn record(&self, entry: &AuditEntry<'_>) -> io::Result<()>;
}
