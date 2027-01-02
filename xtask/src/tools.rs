//! `cargo xtask tools fetch | verify`: the pinned programs the app runs, for development
//! (bundling them into the app comes in M4). This module holds the pins and the pure parts;
//! `main.rs` downloads and writes.

use std::io::Cursor;

use sevenz_rust2::{ArchiveReader, Password};
use sha2::{Digest, Sha256};

/// Upper bound for the decoder's dictionary, in KiB (256 MiB).
const MAX_DECODER_KB: usize = 256 * 1024;

/// One program inside a pinned 7z archive.
#[derive(Debug)]
pub struct Tool {
    /// The folder in the cache.
    pub name: &'static str,
    pub url: &'static str,
    pub archive_sha256: &'static str,
    /// The name in the archive and in the cache.
    pub program: &'static str,
    pub program_sha256: &'static str,
}

/// ttfautohint's project page (freetype.org/ttfautohint) names SourceForge as one of its two
/// download places. The build is for 32-bit Windows and needs no other files.
pub const TOOLS: [Tool; 1] = [Tool {
    name: "ttfautohint-1.8.4",
    url: "https://downloads.sourceforge.net/project/freetype/ttfautohint/1.8.4/ttfautohint-1.8.4-win32.7z",
    archive_sha256: "82e8025e1fbfa1a2f605b820847f80976844ce845e4dc65c1a09a21e4ce57f08",
    program: "ttfautohint.exe",
    program_sha256: "cf5e1ee3930b4246c7e371493946513ba52f42fd5bbe7efacf14a23d66fbfc2f",
}];

/// `Ok` when `bytes` has the pinned digest.
pub fn check_digest(what: &str, bytes: &[u8], pinned: &str) -> Result<(), String> {
    let actual = format!("{:x}", Sha256::digest(bytes));
    if actual == pinned {
        return Ok(());
    }
    Err(format!(
        "{what}: digest mismatch\n  pinned: {pinned}\n  file:   {actual}"
    ))
}

impl Tool {
    /// The program from the bytes of the archive. Nothing is decoded before the archive's
    /// digest matches.
    pub fn unpack(&self, archive: &[u8]) -> Result<Vec<u8>, String> {
        check_digest(self.url, archive, self.archive_sha256)?;
        let program = ArchiveReader::new_with_memory_limit(
            Cursor::new(archive),
            Password::empty(),
            MAX_DECODER_KB,
        )
        .and_then(|mut reader| reader.read_file(self.program))
        .map_err(|e| format!("cannot unpack {} from {}: {e}", self.program, self.url))?;
        self.check(&program)?;
        Ok(program)
    }

    /// `Ok` when `program` is the pinned one.
    pub fn check(&self, program: &[u8]) -> Result<(), String> {
        check_digest(self.program, program, self.program_sha256)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pins_are_well_formed() {
        for tool in TOOLS {
            assert!(tool.url.starts_with("https://"), "{tool:?}");
            for digest in [tool.archive_sha256, tool.program_sha256] {
                assert_eq!(digest.len(), 64, "{tool:?}");
                assert!(
                    digest
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                );
            }
        }
    }

    #[test]
    fn a_digest_must_match() {
        let pinned = format!("{:x}", Sha256::digest("program"));
        assert_eq!(check_digest("x", b"program", &pinned), Ok(()));
        let error = check_digest("x", b"other", &pinned).unwrap_err();
        assert!(error.contains("digest mismatch"), "{error}");
    }

    #[test]
    fn a_changed_archive_is_refused_before_it_is_read() {
        let error = TOOLS[0].unpack(b"not the archive").unwrap_err();
        assert!(error.contains("digest mismatch"), "{error}");
    }

    #[test]
    fn a_broken_archive_with_the_right_digest_is_an_error() {
        let digest: &'static str = format!("{:x}", Sha256::digest("broken")).leak();
        let tool = Tool {
            archive_sha256: digest,
            ..TOOLS[0]
        };
        let error = tool.unpack(b"broken").unwrap_err();
        assert!(error.contains("cannot unpack"), "{error}");
    }
}
