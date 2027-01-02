//! File locks that give up: a stuck process must not block "AI off" or a tool call for ever.

use std::fs::{File, TryLockError};
use std::io;
use std::time::{Duration, Instant};

/// How long a writer waits. A lock is held for one small write.
pub const WAIT: Duration = Duration::from_secs(5);

/// Locks `file` against other handles, in this process and in others, until it is closed.
pub fn lock(file: &File, wait: Duration) -> io::Result<()> {
    let start = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(()),
            Err(TryLockError::Error(error)) => return Err(error),
            Err(TryLockError::WouldBlock) if start.elapsed() < wait => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(TryLockError::WouldBlock) => {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "another program keeps the file locked",
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_folder::TestFolder;

    #[test]
    fn a_lock_that_is_held_is_an_error_after_the_wait_and_free_once_closed() {
        let folder = TestFolder::new("lock");
        let open = || File::create(folder.join("a.lock")).unwrap();
        let held = open();
        lock(&held, WAIT).unwrap();
        let error = lock(&open(), Duration::from_millis(20)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        drop(held);
        lock(&open(), WAIT).unwrap();
    }
}
