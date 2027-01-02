//! [`FontRepository`]: where documents come from and go to (implementation plan §5.10; M1
//! Step 13). The adapter keeps its own load and save state per document (shadow fonts,
//! stamps, work folders); the engine only holds a [`SessionId`].

use std::fmt;
use std::path::Path;

use tf_model::Font;

/// A document's load and save state inside the repository.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(pub u32);

/// A file format the repository reads and writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// A UFO 3 folder (one source).
    Ufo,
    /// A designspace file and its master UFOs.
    Designspace,
    /// A `.typefaced` package.
    Typefaced,
}

/// A loaded document.
#[derive(Clone, Debug)]
pub struct Loaded {
    pub font: Font,
    /// What the load accepted but the user should know (dangling components, files a save
    /// will drop), one line each.
    pub warnings: Vec<String>,
    /// The file is of a newer format: it may be read and saved elsewhere, not saved over.
    pub read_only: bool,
    pub session: SessionId,
}

/// A document saved at a new place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    /// The session of the new place.
    pub session: SessionId,
    /// What the file does not hold, one line each.
    pub warnings: Vec<String>,
}

/// A failed repository call, with the stable error code of `tf_commands::ErrorCode`
/// (`E_IO`, `E_EXTERNAL_CHANGE`, …) as text: ports know no application error type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortError {
    pub code: &'static str,
    pub message: String,
}

impl PortError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    /// This error with a message that does not name the absolute path `folder`: paths in it
    /// become relative. For a folder that is gone, and for a reader who must not learn it.
    #[must_use]
    pub fn without_folder(mut self, folder: &Path) -> Self {
        // A root names nothing, and a relative path can be a word of the message.
        if !folder.is_absolute() || folder.file_name().is_none() {
            return self;
        }
        let plain = folder.display().to_string();
        // As `{:?}` writes it, without the quotes.
        let escaped = format!("{plain:?}").trim_matches('"').to_owned();
        for folder in [escaped, plain] {
            for separator in ["\\\\", "\\", "/"] {
                self.message = self.message.replace(&format!("{folder}{separator}"), "");
            }
            self.message = self.message.replace(&folder, ".");
        }
        self
    }
}

impl fmt::Display for PortError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for PortError {}

/// Loads and saves documents. Calls block (file I/O); implementations are shared between
/// document actors, so they synchronise their sessions themselves.
pub trait FontRepository: Send + Sync {
    /// Loads the document at `path`; the format follows the path (a `.ufo` folder, a
    /// `.designspace` file, a `.typefaced` package).
    fn load(&self, path: &str) -> Result<Loaded, PortError>;

    /// A hash of the content of every file of the document at `path`, in hex: it differs when
    /// one byte does, and is the same in every version of the program. Files that feature code
    /// includes from outside the document are not part of it.
    fn fingerprint(&self, path: &str) -> Result<String, PortError>;

    /// Saves `font` where `session` was loaded or last saved, incrementally where it can.
    /// `force` overwrites files another program changed since. Returns what this save left out
    /// of the file, one line each.
    fn save(&self, session: SessionId, font: &Font, force: bool) -> Result<Vec<String>, PortError>;

    /// Saves `font` as `format` at `path` and returns the session of the new location, with
    /// what the file there does not hold.
    /// `session` is the document's current one, if any (it keeps file names and kept
    /// files); it stays open. An existing `path` needs `overwrite`, else `E_TARGET_EXISTS`.
    fn save_as(
        &self,
        session: Option<SessionId>,
        font: &Font,
        format: Format,
        path: &str,
        overwrite: bool,
    ) -> Result<Saved, PortError>;

    /// Opens `path` again for a document that lost its session in a crash and goes on from
    /// `saved`, its font when it was last saved there. The IDs in `saved` are the document's;
    /// a load would give new ones. `E_EXTERNAL_CHANGE` when the file holds anything else.
    fn resume(&self, path: &str, saved: &Font) -> Result<SessionId, PortError>;

    /// Forgets `session` and frees what it holds (a package's work folder).
    fn close(&self, session: SessionId);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_port_error_shows_its_code_first() {
        let error = PortError::new("E_TARGET_EXISTS", "a.ufo exists");
        assert_eq!(error.to_string(), "E_TARGET_EXISTS: a.ufo exists");
    }

    #[test]
    fn a_message_without_a_folder_has_relative_paths() {
        let folder = std::env::temp_dir().join("it's private");
        let file = folder.join("a.ufo");
        let message = format!("{} and {file:?} in {folder:?}: no", file.display());
        let error = PortError::new("E_IO", message).without_folder(&folder);
        assert_eq!(error.message, r#"a.ufo and "a.ufo" in ".": no"#);

        let root = folder.ancestors().last().unwrap();
        for kept in [Path::new(""), Path::new("no"), root] {
            assert_eq!(error.clone().without_folder(kept), error);
        }
    }
}
