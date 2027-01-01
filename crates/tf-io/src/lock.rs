//! [`SaveLock`]: keeps programs on one computer from reading a font while another saves it
//! (ADR-0005). Loads share a lock, a save holds it alone. The operating system releases it
//! when the guard is dropped or the process dies, so a lock never goes stale.
//!
//! The lock files are empty and live in one per-user folder, not next to the font: a font
//! folder may be read-only, shared or under version control. They are never deleted, because
//! a program could hold a lock on a file another has just replaced. A target's files are
//! named after a hash of its real path, so two targets with one hash only wait for each other.
//!
//! Each target has two files. `.lock` is the lock itself. `.gate` is held alone by a save
//! from the moment it starts to wait, and passed through by every load: otherwise programs
//! that keep loading could overlap forever and the save would never get its turn.

use std::collections::BTreeSet;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long a load or save waits for the others.
const WAIT: Duration = Duration::from_secs(10);
const PAUSE: Duration = Duration::from_millis(10);

/// Why there is no lock.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LockError {
    /// Another program held it for the whole wait.
    Busy,
    /// The lock folder cannot be used.
    Unavailable(String),
}

impl std::fmt::Display for LockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Busy => write!(
                f,
                "another program is loading or saving it (waited {} s); try again",
                WAIT.as_secs()
            ),
            Self::Unavailable(message) => write!(f, "cannot use the save lock: {message}"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Shared,
    Exclusive,
}

/// The locks of one load or save, released on drop.
// shortcut: one or two open files per target, so a project of hundreds of UFOs would reach
// the 1,024 open files a Linux process gets; real families have 3 to 20.
#[derive(Debug)]
#[must_use = "dropping the guard releases the lock"]
pub(crate) struct SaveLock {
    _held: Vec<Held>,
}

/// An open lock file. Unlocked explicitly: Windows may release a closed file's lock later.
#[derive(Debug)]
struct Held(File);

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

impl SaveLock {
    /// For a load: waits for a running save of any of `targets`.
    pub(crate) fn shared(folder: Option<&Path>, targets: &[PathBuf]) -> Result<Self, LockError> {
        acquire(folder, targets, Mode::Shared, WAIT)
    }

    /// For a save: waits for every running load and save of any of `targets`.
    pub(crate) fn exclusive(folder: Option<&Path>, targets: &[PathBuf]) -> Result<Self, LockError> {
        acquire(folder, targets, Mode::Exclusive, WAIT)
    }
}

/// Locks `targets` in the order of their names, each once, so two saves that share some of
/// them cannot wait for each other.
fn acquire(
    folder: Option<&Path>,
    targets: &[PathBuf],
    mode: Mode,
    wait: Duration,
) -> Result<SaveLock, LockError> {
    let folder = folder.ok_or_else(|| LockError::Unavailable("no folder for it".into()))?;
    let unavailable =
        |e: &std::io::Error| LockError::Unavailable(format!("{}: {e}", folder.display()));
    std::fs::create_dir_all(folder).map_err(|e| unavailable(&e))?;
    let deadline = Instant::now() + wait;
    let hold = |name: String| {
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(folder.join(name))
            .map_err(|e| unavailable(&e))?;
        loop {
            let tried = match mode {
                Mode::Shared => file.try_lock_shared(),
                Mode::Exclusive => file.try_lock(),
            };
            match tried {
                Ok(()) => return Ok(Held(file)),
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(PAUSE);
                }
                Err(TryLockError::WouldBlock) => return Err(LockError::Busy),
                Err(TryLockError::Error(e)) => return Err(unavailable(&e)),
            }
        }
    };
    let names: BTreeSet<String> = targets.iter().map(|t| lock_name(t)).collect();
    let mut held = Vec::new();
    for name in names {
        let gate = hold(format!("{name}.gate"))?;
        held.push(hold(format!("{name}.lock"))?);
        if mode == Mode::Exclusive {
            held.push(gate);
        }
    }
    eprintln!("TRACE lock {} {:?}", if mode == Mode::Shared { "shared" } else { "alone" }, Instant::now() + wait - deadline);
    Ok(SaveLock { _held: held })
}

/// The name of a target's lock files. Lower case, because Windows and macOS ignore case.
fn lock_name(target: &Path) -> String {
    let path = real_path(target).to_string_lossy().to_lowercase();
    format!("{:016x}", fnv1a(path.as_bytes()))
}

/// The target's path with its links resolved. The target itself is resolved only when it is a
/// link: a save renames it away for a moment, and the name must not change then.
fn real_path(target: &Path) -> PathBuf {
    if std::fs::symlink_metadata(target).is_ok_and(|m| m.file_type().is_symlink())
        && let Ok(real) = std::fs::canonicalize(target)
    {
        return real;
    }
    let path = std::path::absolute(target).unwrap_or_else(|_| target.to_path_buf());
    let Some((folder, name)) = path.parent().zip(path.file_name()) else {
        return path;
    };
    // A save-as may name folders that do not exist yet.
    folder
        .ancestors()
        .find_map(|known| {
            let real = std::fs::canonicalize(known).ok()?;
            Some(real.join(folder.strip_prefix(known).ok()?))
        })
        .unwrap_or_else(|| folder.to_path_buf())
        .join(name)
}

/// FNV-1a, 64 bits. Not `DefaultHasher`: two builds must agree on the names.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    const SHORT: Duration = Duration::from_millis(50);

    fn scratch(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tf-io-lock-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn loads_share_and_a_save_is_alone() {
        let dir = scratch("modes");
        let target = [dir.join("f.ufo")];
        let take = |mode| acquire(Some(&dir), &target, mode, SHORT);
        let (a, b) = (take(Mode::Shared).unwrap(), take(Mode::Shared).unwrap());
        assert_eq!(take(Mode::Exclusive).unwrap_err(), LockError::Busy);
        drop((a, b));
        let save = take(Mode::Exclusive).unwrap();
        assert_eq!(take(Mode::Shared).unwrap_err(), LockError::Busy);
        assert_eq!(take(Mode::Exclusive).unwrap_err(), LockError::Busy);
        // Another target is free.
        let other = [dir.join("g.ufo")];
        let _ = acquire(Some(&dir), &other, Mode::Exclusive, SHORT).unwrap();
        drop(save);
        let _ = take(Mode::Shared).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn one_target_named_twice_does_not_block_itself() {
        let dir = scratch("twice");
        let targets = [dir.join("f.ufo"), dir.join("F.ufo"), dir.join("./f.ufo")];
        let _ = acquire(Some(&dir), &targets, Mode::Exclusive, SHORT).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_save_gets_its_turn_between_overlapping_loads() {
        let dir = scratch("turns");
        let target = [dir.join("f.ufo")];
        let stop = AtomicBool::new(false);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    while !stop.load(Ordering::Relaxed) {
                        let _load = acquire(Some(&dir), &target, Mode::Shared, WAIT).unwrap();
                        std::thread::sleep(Duration::from_millis(5));
                    }
                });
            }
            for _ in 0..5 {
                let save = acquire(Some(&dir), &target, Mode::Exclusive, WAIT);
                if save.is_err() {
                    stop.store(true, Ordering::Relaxed);
                }
                let _ = save.unwrap();
            }
            stop.store(true, Ordering::Relaxed);
        });
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_name_stays_while_the_target_is_away() {
        let dir = scratch("names");
        let target = dir.join("f.ufo");
        let missing = lock_name(&target);
        std::fs::create_dir(&target).unwrap();
        assert_eq!(lock_name(&target), missing);
        std::fs::create_dir(dir.join("sub")).unwrap();
        assert_eq!(lock_name(&dir.join("sub/../f.ufo")), missing);
        // A folder that does not exist yet, then does.
        let nested = dir.join("masters/Light.ufo");
        let before = lock_name(&nested);
        std::fs::create_dir(dir.join("masters")).unwrap();
        assert_eq!(lock_name(&nested), before);
        assert_ne!(before, missing);
        #[cfg(unix)]
        {
            let link = dir.join("link.ufo");
            std::os::unix::fs::symlink(&target, &link).unwrap();
            assert_eq!(lock_name(&link), missing);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_hash_is_fnv_1a() {
        // Published test vectors of the 64-bit hash.
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn a_folder_that_cannot_be_made_is_unavailable() {
        let dir = scratch("unavailable");
        std::fs::write(dir.join("file"), b"").unwrap();
        let target = [dir.join("f.ufo")];
        for folder in [None, Some(dir.join("file/locks"))] {
            let error = SaveLock::shared(folder.as_deref(), &target).unwrap_err();
            assert!(matches!(error, LockError::Unavailable(_)), "{error}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
