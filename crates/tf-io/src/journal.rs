//! [`FileJournal`]: a document's command journal in one file, behind the
//! [`JournalStore`] port (M1 Step 8, ADR-0003). Each line is one entry followed by `\n`;
//! the engine writes and parses the entries. Every flush is a `File::sync_data`. A crash
//! during an append leaves a torn last line: reading drops it, and opening cuts it off so
//! the next append starts a line of its own. The caller gives the path (the recovery folder
//! under `%LOCALAPPDATA%` is `tf-platform`'s job, M4). The copy of the document as it was first
//! opened lies next to the file, in `<file>.base/`.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use tf_ports::JournalStore;

use crate::atomic::{folder_of, sync_folder};

/// A journal file.
#[derive(Debug)]
pub struct FileJournal {
    path: PathBuf,
    file: File,
}

impl FileJournal {
    /// Opens the journal at `path` to go on with it, or creates an empty one. A torn last
    /// line is cut off first.
    pub fn open(path: &Path) -> io::Result<Self> {
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        let complete = bytes.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        if complete < bytes.len() {
            file.set_len(u64::try_from(complete).map_err(io::Error::other)?)?;
            file.sync_data()?;
        }
        file.seek(SeekFrom::End(0))?;
        Ok(Self {
            path: path.to_owned(),
            file,
        })
    }

    /// Starts a new, empty journal at `path`, replacing the one there and its base.
    pub fn create(path: &Path) -> io::Result<Self> {
        let file = File::create(path)?;
        file.sync_data()?;
        remove_folder(&base_of(path))?;
        Ok(Self {
            path: path.to_owned(),
            file,
        })
    }

    /// The journal's path.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn base_of(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".base");
    name.into()
}

fn remove_folder(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

impl JournalStore for FileJournal {
    fn new_base_folder(&mut self) -> io::Result<PathBuf> {
        let folder = base_of(&self.path);
        remove_folder(&folder)?;
        fs::create_dir(&folder)?;
        sync_folder(folder_of(&folder))?;
        Ok(folder)
    }

    fn clear(&mut self) -> io::Result<()> {
        // The lines first: without their base they could be replayed on the wrong font.
        self.file.set_len(0)?;
        self.file.seek(SeekFrom::Start(0))?;
        self.file.sync_data()?;
        remove_folder(&base_of(&self.path))
    }

    fn append(&mut self, line: &[u8]) -> io::Result<()> {
        // One write per line, so a crash tears at most the last one.
        let mut record = Vec::with_capacity(line.len() + 1);
        record.extend_from_slice(line);
        record.push(b'\n');
        self.file.write_all(&record)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.sync_data()
    }

    fn read_all(&self) -> io::Result<Vec<Vec<u8>>> {
        let bytes = fs::read(&self.path)?;
        Ok(tf_ports::complete_lines(&bytes)
            .into_iter()
            .map(<[u8]>::to_vec)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    /// A fresh path in the system temp dir; the guard deletes the file.
    struct TempFile(PathBuf);

    impl TempFile {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let name = format!(
                "tf-io-journal-{}-{}.jsonl",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            );
            Self(std::env::temp_dir().join(name))
        }
    }

    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    fn lines(journal: &FileJournal) -> Vec<Vec<u8>> {
        journal.read_all().unwrap()
    }

    #[test]
    fn appended_lines_read_back_and_survive_a_reopen() {
        let temp = TempFile::new();
        let mut journal = FileJournal::open(&temp.0).unwrap();
        assert_eq!(journal.path(), temp.0);
        assert!(lines(&journal).is_empty());
        journal.append(b"{\"a\":1}").unwrap();
        journal.append(b"{\"b\":2}").unwrap();
        journal.flush().unwrap();
        assert_eq!(
            lines(&journal),
            [b"{\"a\":1}".to_vec(), b"{\"b\":2}".to_vec()]
        );
        assert_eq!(fs::read(&temp.0).unwrap(), b"{\"a\":1}\n{\"b\":2}\n");
        drop(journal);

        let mut journal = FileJournal::open(&temp.0).unwrap();
        journal.append(b"c").unwrap();
        journal.flush().unwrap();
        assert_eq!(lines(&journal).len(), 3);
    }

    #[test]
    fn a_torn_last_line_is_dropped_on_read_and_cut_off_on_open() {
        let temp = TempFile::new();
        fs::write(&temp.0, b"one\ntwo\nthr").unwrap();
        let mut journal = FileJournal::open(&temp.0).unwrap();
        assert_eq!(lines(&journal), [b"one".to_vec(), b"two".to_vec()]);
        assert_eq!(fs::read(&temp.0).unwrap(), b"one\ntwo\n");
        journal.append(b"three").unwrap();
        journal.flush().unwrap();
        assert_eq!(fs::read(&temp.0).unwrap(), b"one\ntwo\nthree\n");

        // Only a torn line: nothing is left.
        drop(journal);
        fs::write(&temp.0, b"torn").unwrap();
        let journal = FileJournal::open(&temp.0).unwrap();
        assert!(lines(&journal).is_empty());
        assert!(fs::read(&temp.0).unwrap().is_empty());
    }

    #[test]
    fn create_replaces_an_old_journal() {
        let temp = TempFile::new();
        fs::write(&temp.0, b"old\n").unwrap();
        let mut journal = FileJournal::create(&temp.0).unwrap();
        assert!(lines(&journal).is_empty());
        journal.append(b"new").unwrap();
        journal.flush().unwrap();
        assert_eq!(lines(&journal), [b"new".to_vec()]);
    }

    #[test]
    fn the_base_folder_goes_with_the_lines() {
        let temp = TempFile::new();
        let mut journal = FileJournal::create(&temp.0).unwrap();
        let base = journal.new_base_folder().unwrap();
        fs::write(base.join("old"), "x").unwrap();
        // A second call empties it.
        assert_eq!(journal.new_base_folder().unwrap(), base);
        assert_eq!(fs::read_dir(&base).unwrap().count(), 0);
        journal.append(b"a").unwrap();
        journal.clear().unwrap();
        assert!(lines(&journal).is_empty());
        assert!(!base.exists());
        // No base: nothing to delete.
        journal.clear().unwrap();
        journal.new_base_folder().unwrap();
        FileJournal::create(&temp.0).unwrap();
        assert!(!base.exists());
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        let temp = TempFile::new();
        let path = temp.0.join("missing").join("journal.jsonl");
        assert!(FileJournal::open(&path).is_err());
        assert!(FileJournal::create(&path).is_err());
    }
}
