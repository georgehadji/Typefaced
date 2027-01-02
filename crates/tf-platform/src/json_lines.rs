//! An append-only file with one JSON value per line, which several processes may write.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;

use serde::Serialize;

use crate::lock::{WAIT, lock};

/// The file. It is opened for each line, so it can be moved or deleted between two.
#[derive(Debug)]
pub struct JsonLines {
    path: PathBuf,
}

impl JsonLines {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Appends `record` as one line, creating the file and its folder if needed. It is not
    /// synced to the disk: a power failure can lose the last lines.
    pub fn append(&self, record: &impl Serialize) -> io::Result<()> {
        let mut line = serde_json::to_string(record)?;
        line.push('\n');
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .open(&self.path)?;
        // One writer at a time, in this process and in others. Closing the file unlocks it.
        lock(&file, WAIT)?;
        if ends_inside_a_line(&mut file)? {
            line.insert(0, '\n');
        }
        file.write_all(line.as_bytes())
    }
}

/// Whether a writer died in the middle of the last line.
fn ends_inside_a_line(file: &mut File) -> io::Result<bool> {
    if file.seek(SeekFrom::End(0))? == 0 {
        return Ok(false);
    }
    file.seek(SeekFrom::End(-1))?;
    let mut last = [0];
    file.read_exact(&mut last)?;
    Ok(last != *b"\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_folder::TestFolder;

    #[test]
    fn writers_with_their_own_handles_never_mix_their_lines() {
        let folder = TestFolder::new("lines-threads");
        let path = folder.join("nested").join("log.jsonl");
        let text = "x".repeat(20_000);
        std::thread::scope(|scope| {
            for writer in 0..8 {
                let (path, text) = (&path, &text);
                scope.spawn(move || {
                    for _ in 0..20 {
                        JsonLines::new(path).append(&(writer, text)).unwrap();
                    }
                });
            }
        });

        let written = std::fs::read_to_string(&path).unwrap();
        assert_eq!(written.lines().count(), 160);
        for line in written.lines() {
            let (_, body): (u8, String) = serde_json::from_str(line).unwrap();
            assert_eq!(body, text);
        }
    }

    #[test]
    fn a_torn_line_does_not_spoil_the_next_one() {
        let folder = TestFolder::new("lines-torn");
        let path = folder.join("log.jsonl");
        std::fs::write(&path, "1\n{\"torn").unwrap();
        let lines = JsonLines::new(&path);
        lines.append(&2).unwrap();
        lines.append(&3).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "1\n{\"torn\n2\n3\n"
        );
    }

    #[test]
    fn a_path_that_cannot_be_written_is_an_error() {
        let folder = TestFolder::new("lines-blocked");
        std::fs::write(folder.join("file"), b"").unwrap();
        assert!(
            JsonLines::new(folder.join("file/log.jsonl"))
                .append(&1)
                .is_err()
        );
    }
}
