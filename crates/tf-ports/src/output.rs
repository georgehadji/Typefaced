//! Where finished files go (M2 Step 7.2): [`OutputSink`].

use crate::PortError;

/// A folder for the files of an export. Names are plain file names, without folders.
pub trait OutputSink: Send + Sync {
    /// Whether [`write`](Self::write) would accept `name` now: refuses a name that is not a
    /// plain file name, one that is not a plain file on the disk, and, without `overwrite`, one
    /// that exists (`E_TARGET_EXISTS`).
    fn check(&self, name: &str, overwrite: bool) -> Result<(), PortError>;

    /// Writes the whole file or leaves what was there.
    fn write(&self, name: &str, bytes: &[u8], overwrite: bool) -> Result<(), PortError>;
}
