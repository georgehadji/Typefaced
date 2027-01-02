//! A folder in the system temp folder for one test, removed at its end.

use std::ops::Deref;
use std::path::{Path, PathBuf};

pub struct TestFolder(PathBuf);

impl TestFolder {
    /// `name` must be unique in the crate.
    pub fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("tf-platform-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
}

impl Deref for TestFolder {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
