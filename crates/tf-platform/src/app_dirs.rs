//! Where the user's Typefaced programs keep their data.

use std::path::{Path, PathBuf};

/// The `identifier` in `tauri.conf.json`: Tauri names the app's data folder after it.
const APP_ID: &str = "com.typefaced.desktop";

/// The per-user data folder, shared by the app and the command line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppDirs {
    data: PathBuf,
}

impl AppDirs {
    /// The folder Tauri gives the app: `%APPDATA%\com.typefaced.desktop` on Windows. `None` if
    /// the system names no folder for the user's data.
    pub fn for_user() -> Option<Self> {
        Some(Self::at(dirs::data_dir()?.join(APP_ID)))
    }

    /// Another folder, for tests and evals.
    pub fn at(data: impl Into<PathBuf>) -> Self {
        Self { data: data.into() }
    }

    /// The folder itself. It may not exist yet.
    pub fn data(&self) -> &Path {
        &self.data
    }

    pub fn ai_settings(&self) -> PathBuf {
        self.data.join("ai-settings.json")
    }

    pub fn ai_audit(&self) -> PathBuf {
        self.data.join("ai-audit.jsonl")
    }

    /// The folder of the proposals that wait for a review.
    pub fn proposals(&self) -> PathBuf {
        self.data.join("proposals")
    }

    pub fn ai_usage(&self) -> PathBuf {
        self.data.join("ai-usage.jsonl")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_files_are_in_the_given_folder() {
        let dirs = AppDirs::at("data");
        for file in [
            dirs.ai_settings(),
            dirs.ai_audit(),
            dirs.ai_usage(),
            dirs.proposals(),
        ] {
            assert_eq!(file.parent(), Some(dirs.data()));
        }
    }
}
