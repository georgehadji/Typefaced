//! [`ProposalFolder`]: `tf-io`'s [`ProposalStore`], one `<id>.json` per proposal in a folder of
//! the user. A file is written beside its place and renamed, so none is ever half there.

use std::fs::File;
use std::io::{self, Read as _};
use std::path::PathBuf;
use std::time::SystemTime;

use tf_ports::ProposalStore;

use crate::atomic;

/// The most bytes of one proposal. An agent's session takes 8 MB of arguments.
const MAX_BYTES: u64 = 32 << 20;
/// The most proposals that wait at once: a client that goes wrong must not fill the disk.
const MAX_WAITING: usize = 100;
/// The hex digits of an ID.
const ID_DIGITS: usize = 12;

/// A folder of proposals, created when the first one comes.
#[derive(Clone, Debug)]
pub struct ProposalFolder(PathBuf);

impl ProposalFolder {
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self(folder.into())
    }

    /// The file of `id`. Nothing but an ID gets in, so no text leads out of the folder.
    fn file(&self, id: &str) -> io::Result<PathBuf> {
        if !is_id(id) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("an ID has {ID_DIGITS} digits from 0 to 9 and a to f"),
            ));
        }
        Ok(self.0.join(format!("{id}.json")))
    }
}

fn is_id(text: &str) -> bool {
    text.len() == ID_DIGITS
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn too_long() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("a proposal has at most {} MB", MAX_BYTES >> 20),
    )
}

impl ProposalStore for ProposalFolder {
    fn add(&self, bytes: &[u8]) -> io::Result<String> {
        if bytes.len() as u64 > MAX_BYTES {
            return Err(too_long());
        }
        if self.list()?.len() >= MAX_WAITING {
            return Err(io::Error::other(format!(
                "{MAX_WAITING} proposals wait already: accept or discard some first"
            )));
        }
        std::fs::create_dir_all(&self.0)?;
        // What a program that was killed here left behind.
        atomic::remove_leftovers_in(&self.0, None, SystemTime::now());
        // 48 random bits.
        let mut id = uuid::Uuid::new_v4().simple().to_string();
        id.truncate(ID_DIGITS);
        atomic::write_file(&self.file(&id)?, bytes).map_err(io::Error::other)?;
        Ok(id)
    }

    fn list(&self) -> io::Result<Vec<String>> {
        let entries = match std::fs::read_dir(&self.0) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut ids = Vec::new();
        for entry in entries {
            let name = entry?.file_name();
            let id = name.to_str().and_then(|name| name.strip_suffix(".json"));
            ids.extend(id.filter(|id| is_id(id)).map(str::to_owned));
        }
        ids.sort();
        Ok(ids)
    }

    fn read(&self, id: &str) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        File::open(self.file(id)?)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(too_long());
        }
        Ok(bytes)
    }

    fn remove(&self, id: &str) -> io::Result<()> {
        std::fs::remove_file(self.file(id)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("tf-proposals-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            Self(folder)
        }

        fn store(&self) -> ProposalFolder {
            ProposalFolder::new(self.0.join("proposals"))
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_proposal_is_kept_until_it_is_removed() {
        let temp = Temp::new("kept");
        let store = temp.store();
        assert!(store.list().unwrap().is_empty());
        let (a, b) = (store.add(b"one").unwrap(), store.add(b"two").unwrap());
        assert_eq!(store.list().unwrap().len(), 2);
        assert_eq!(store.read(&a).unwrap(), b"one");
        store.remove(&a).unwrap();
        assert_eq!(store.list().unwrap(), [b]);
        assert_eq!(store.read(&a).unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn only_an_id_names_a_file() {
        let temp = Temp::new("ids");
        let store = temp.store();
        store.add(b"one").unwrap();
        let outside = temp.0.join("abcdefabcdef.json");
        std::fs::write(&outside, "mine").unwrap();
        for id in [
            "",
            "../abcdefabcdef",
            "ABCDEFABCDEF",
            "abcdefabcde",
            "é23456789ab",
        ] {
            assert_eq!(store.read(id).unwrap_err().kind(), io::ErrorKind::NotFound);
            assert_eq!(
                store.remove(id).unwrap_err().kind(),
                io::ErrorKind::NotFound
            );
        }
        assert!(outside.exists());
        std::fs::write(store.0.join("notes.json"), "no proposal").unwrap();
        assert_eq!(store.list().unwrap().len(), 1);
    }

    #[test]
    fn size_and_number_have_limits() {
        let temp = Temp::new("limits");
        let store = temp.store();
        let long = vec![b' '; usize::try_from(MAX_BYTES).unwrap() + 1];
        assert!(store.add(&long).is_err());
        let id = store.add(b"one").unwrap();
        std::fs::write(store.file(&id).unwrap(), &long).unwrap();
        assert_eq!(
            store.read(&id).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        for n in 1..MAX_WAITING {
            std::fs::write(store.file(&format!("{n:012x}")).unwrap(), "").unwrap();
        }
        assert!(store.add(b"two").unwrap_err().to_string().contains("100"));
    }
}
