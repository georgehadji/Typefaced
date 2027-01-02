//! [`ProposalStore`]: where changes wait that an agent made without the app (M3 gate G1).

use std::io;

/// Keeps proposals, one file each. The engine writes and checks what is in them; the store never
/// looks inside.
pub trait ProposalStore: Send + Sync {
    /// Keeps a new proposal and returns its ID.
    fn add(&self, bytes: &[u8]) -> io::Result<String>;

    /// The ID of every proposal.
    fn list(&self) -> io::Result<Vec<String>>;

    /// The bytes [`add`](Self::add) was given. `NotFound` for an ID it did not return.
    fn read(&self, id: &str) -> io::Result<Vec<u8>>;

    /// Deletes a proposal, also one that cannot be read.
    fn remove(&self, id: &str) -> io::Result<()>;
}
