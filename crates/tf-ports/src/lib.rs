//! Ports: the traits the application layer calls and adapters implement (implementation
//! plan §5.10), added as they are needed: [`JournalStore`] and [`FontRepository`] in M1,
//! [`FontCompiler`], [`Woff2Codec`], [`Hinter`] and [`OutputSink`] in M2, [`AuditLog`] and
//! [`ProposalStore`] in M3.
//! No engine type appears here; model types (`tf_model::Font`) do.

use std::io;
use std::path::PathBuf;

mod audit;
mod compiler;
mod output;
mod packaging;
mod proposal;
mod repository;

pub use audit::{AuditCaller, AuditEntry, AuditLog};
pub use compiler::{CompileRequest, FontCompiler};
pub use output::OutputSink;
pub use packaging::{HintOptions, Hinter, Woff2Codec};
pub use proposal::ProposalStore;
pub use repository::{FontRepository, Format, Loaded, PortError, Saved, SessionId};

/// An append-only store of opaque lines: the command journal of one document (ADR-0003).
/// The engine writes one serialized entry per line and parses them itself; the store never
/// looks inside a line.
pub trait JournalStore: Send {
    /// Appends one line. `line` holds no newline; the store adds the separator.
    fn append(&mut self, line: &[u8]) -> io::Result<()>;

    /// Makes every line appended so far durable.
    fn flush(&mut self) -> io::Result<()>;

    /// Every complete line, in append order. A torn last line (a crash during `append`) is
    /// dropped.
    fn read_all(&self) -> io::Result<Vec<Vec<u8>>>;

    /// A new, empty folder for a copy of the document as it was first opened: a save replaces
    /// the file the journal starts from. It lasts as long as the lines do, and a second call
    /// empties it. An error means that the document cannot be recovered once it was saved.
    fn new_base_folder(&mut self) -> io::Result<PathBuf>;

    /// Removes every line, durably, and then the base folder: nothing is left to recover.
    fn clear(&mut self) -> io::Result<()>;
}

/// The complete lines of a journal's bytes, for stores that keep `line\n` records. The `\n`
/// is not part of a line. Bytes after the last `\n` are a torn line and are dropped.
pub fn complete_lines(bytes: &[u8]) -> Vec<&[u8]> {
    let end = bytes.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
    let mut lines: Vec<&[u8]> = bytes[..end].split(|&b| b == b'\n').collect();
    // The split after the last `\n` (or of no bytes at all) is empty.
    lines.pop();
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_lines_drop_a_torn_tail() {
        assert!(complete_lines(b"").is_empty());
        assert!(complete_lines(b"torn").is_empty());
        assert_eq!(complete_lines(b"a\n"), [b"a" as &[u8]]);
        assert_eq!(complete_lines(b"a\n\nb\nto"), [b"a" as &[u8], b"", b"b"]);
    }
}
