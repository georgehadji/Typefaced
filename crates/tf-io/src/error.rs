//! `IoError`: why a load or save failed, with the stable error code of each case.
//!
//! `tf-io` cannot depend on `tf-commands` (adapter → application is not an allowed edge), so
//! [`IoError::code`] returns the code as text; the strings match `tf_commands::ErrorCode`.

use std::path::PathBuf;

/// A failed load or save. Every message names the file or folder involved.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum IoError {
    /// A file or folder could not be read or written.
    #[error("{}: {message}", path.display())]
    Io { path: PathBuf, message: String },
    /// A file, the whole UFO or a layer is over a limit (checked before parsing).
    #[error("{}: {what} is {actual}, over the limit of {limit}", path.display())]
    LimitExceeded {
        path: PathBuf,
        what: &'static str,
        actual: u64,
        limit: u64,
    },
    /// A path in the UFO points outside it, or could reach the network or a device.
    #[error("{}: {reason}", path.display())]
    PathOutsideProject { path: PathBuf, reason: String },
    /// A `.glif` file holds XML comments inside `<glyph>` (gate G3).
    #[error("{}: XML comments inside a glyph are not supported", path.display())]
    UnsupportedXml { path: PathBuf },
    /// The UFO does not parse: a broken plist or `.glif`, a missing required file, an
    /// unsupported format version.
    #[error("{}: {message}", path.display())]
    Malformed { path: PathBuf, message: String },
    /// A value the model or norad does not accept.
    #[error("{}: {message}", path.display())]
    InvalidField { path: PathBuf, message: String },
    /// Saving failed; the target on disk is unchanged.
    #[error("saving {} failed: {message}", path.display())]
    SaveFailed { path: PathBuf, message: String },
    /// A `.typefaced` package is not a zip, has no valid manifest, or holds entries the
    /// format does not allow (outside its layout, colliding names).
    #[error("{}: {message}", path.display())]
    PackageInvalid { path: PathBuf, message: String },
    /// Files the save would overwrite changed on disk since they were last read or saved
    /// (another program edited them); the save wrote nothing over them.
    #[error("{}: changed on disk since it was last read or saved: {}", path.display(), files.join(", "))]
    ExternalChange { path: PathBuf, files: Vec<String> },
    /// The document opened read-only (a newer package format) and cannot be saved.
    #[error("{}: {message}", path.display())]
    ReadOnly { path: PathBuf, message: String },
}

impl IoError {
    /// The stable error code (implementation plan §10.1).
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Io { .. } => "E_IO",
            Self::LimitExceeded { .. } => "E_LIMIT_EXCEEDED",
            Self::PathOutsideProject { .. } => "E_PATH_OUTSIDE_PROJECT",
            Self::UnsupportedXml { .. } => "E_UFO_UNSUPPORTED_XML",
            Self::Malformed { .. } => "E_UFO_MALFORMED",
            Self::InvalidField { .. } => "E_INVALID_FIELD",
            Self::SaveFailed { .. } => "E_SAVE_FAILED",
            Self::PackageInvalid { .. } => "E_PACKAGE_INVALID",
            Self::ExternalChange { .. } => "E_EXTERNAL_CHANGE",
            Self::ReadOnly { .. } => "E_READ_ONLY",
        }
    }

    pub(crate) fn io(path: impl Into<PathBuf>, error: &dyn std::error::Error) -> Self {
        Self::Io {
            path: path.into(),
            message: chain(error),
        }
    }
}

/// An error and its sources, joined with `: ` (norad's top-level messages are short).
pub(crate) fn chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_variant_has_its_code_and_names_the_path() {
        let path = || PathBuf::from("x.ufo");
        let cases = [
            (
                IoError::Io {
                    path: path(),
                    message: "m".into(),
                },
                "E_IO",
            ),
            (
                IoError::LimitExceeded {
                    path: path(),
                    what: "the file size",
                    actual: 2,
                    limit: 1,
                },
                "E_LIMIT_EXCEEDED",
            ),
            (
                IoError::PathOutsideProject {
                    path: path(),
                    reason: "r".into(),
                },
                "E_PATH_OUTSIDE_PROJECT",
            ),
            (
                IoError::UnsupportedXml { path: path() },
                "E_UFO_UNSUPPORTED_XML",
            ),
            (
                IoError::Malformed {
                    path: path(),
                    message: "m".into(),
                },
                "E_UFO_MALFORMED",
            ),
            (
                IoError::InvalidField {
                    path: path(),
                    message: "m".into(),
                },
                "E_INVALID_FIELD",
            ),
            (
                IoError::SaveFailed {
                    path: path(),
                    message: "m".into(),
                },
                "E_SAVE_FAILED",
            ),
            (
                IoError::PackageInvalid {
                    path: path(),
                    message: "m".into(),
                },
                "E_PACKAGE_INVALID",
            ),
            (
                IoError::ExternalChange {
                    path: path(),
                    files: vec!["glyphs/A_.glif".into()],
                },
                "E_EXTERNAL_CHANGE",
            ),
            (
                IoError::ReadOnly {
                    path: path(),
                    message: "m".into(),
                },
                "E_READ_ONLY",
            ),
        ];
        for (error, code) in cases {
            assert_eq!(error.code(), code);
            assert!(error.to_string().contains("x.ufo"), "{error}");
            assert!(
                tf_commands::ErrorCode::ALL
                    .iter()
                    .any(|c| c.as_str() == code),
                "{code} is not a tf_commands::ErrorCode"
            );
        }
    }

    #[test]
    fn the_chain_joins_every_source() {
        let inner = std::io::Error::other("inner");
        let outer = IoError::io("a", &inner);
        assert_eq!(outer.to_string(), "a: inner");
    }
}
