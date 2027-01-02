//! [`FolderSink`]: the files of an export in one folder, each replaced atomically
//! (the `OutputSink` port of `tf-ports`, M2 Step 7.2).

use std::io;
use std::path::PathBuf;

use tf_ports::{OutputSink, PortError};

use crate::{atomic, check_name};

/// Writes into `folder`, which it makes when the first file comes.
#[derive(Clone, Debug)]
pub struct FolderSink {
    folder: PathBuf,
}

impl FolderSink {
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: folder.into(),
        }
    }

    /// The path of `name`, if a file may be written there.
    fn target(&self, name: &str, overwrite: bool) -> Result<PathBuf, PortError> {
        check_name(name)
            .map_err(|why| PortError::new("E_INVALID_FIELD", format!("{name:?}: {why}")))?;
        let target = self.folder.join(name);
        // Does not follow a link, so a link is "not a plain file" wherever it leads.
        let error = match std::fs::symlink_metadata(&target) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(target),
            Err(e) => ("E_IO", e.to_string()),
            Ok(_) if !overwrite => (
                "E_TARGET_EXISTS",
                "exists; set overwrite to replace it".into(),
            ),
            Ok(meta) if !meta.is_file() => ("E_SAVE_FAILED", "is not a plain file".into()),
            Ok(_) => return Ok(target),
        };
        let message = format!("{}: {}", target.display(), error.1);
        Err(PortError::new(error.0, message))
    }
}

impl OutputSink for FolderSink {
    fn check(&self, name: &str, overwrite: bool) -> Result<(), PortError> {
        self.target(name, overwrite).map(|_| ())
    }

    // shortcut: a file that another program makes between the check and the rename is replaced;
    // take the save lock here if exports ever share a folder.
    fn write(&self, name: &str, bytes: &[u8], overwrite: bool) -> Result<(), PortError> {
        let target = self.target(name, overwrite)?;
        let failed = |message| {
            let message = format!("saving {} failed: {message}", target.display());
            PortError::new("E_SAVE_FAILED", message)
        };
        std::fs::create_dir_all(&self.folder).map_err(|e| failed(e.to_string()))?;
        atomic::write_file(&target, bytes).map_err(failed)
    }
}
