//! Atomic writes: how every save of `tf-io` replaces a file or a UFO folder (ADR-0005).
//!
//! - **One file.** [`AtomicFile`] creates `<name>.<uuid>.tf-tmp` next to its target (never an
//!   existing file, and never through a link), [`AtomicFile::sync`] gives a [`SyncedFile`],
//!   and only that can be renamed over the target. Dropping either before the rename deletes
//!   the temporary file and nothing else.
//! - **One UFO folder.** [`commit_dir`] syncs every file and folder of the finished
//!   `<name>.<uuid>.tf-tmp`, then swaps: `<target>` becomes `<target>.tf-old`, the new folder
//!   becomes `<target>`, and `<target>.tf-old` becomes `<target>.<uuid>.tf-done`, which is
//!   deleted. Each rename is retried (Windows refuses to rename a folder while another program
//!   has a handle in it); when the second one keeps failing, the first is undone.
//! - **After a crash.** A `.tf-old` is never deleted: it may be the only copy of the original.
//!   [`restore`] puts it back when the target is missing. [`remove_leftovers`] deletes what
//!   else an interrupted save left. Only saves and `restore` change files, never a load, and
//!   both run under the save lock ([`crate::lock`]).

use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::IoError;

const RENAME_ATTEMPTS: u32 = 3;
const RENAME_PAUSE: Duration = Duration::from_millis(100);
/// Threads that sync the files of a new UFO. A sync mostly waits for the disk, and a file
/// system can answer several with one flush.
const SYNC_THREADS: usize = 8;
/// The age from which an unfinished copy counts as left behind. The save lock covers one
/// computer, so a younger one may belong to a save running on another.
const LEFTOVER_AGE: Duration = Duration::from_hours(24);

/// A new file next to its target, not synced yet.
#[derive(Debug)]
pub(crate) struct AtomicFile {
    // Declared first, so it is closed before the temporary file is deleted.
    file: File,
    tmp: TempFile,
    target: PathBuf,
}

/// A complete, synced file, ready to replace its target.
#[derive(Debug)]
pub(crate) struct SyncedFile {
    tmp: TempFile,
    target: PathBuf,
}

/// Deletes its file on drop; after the rename there is none.
#[derive(Debug)]
struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl AtomicFile {
    /// Creates the temporary file for `target`, open for reading and writing.
    pub(crate) fn create(target: &Path) -> Result<Self, String> {
        let tmp = unique_sibling(target, "tf-tmp").map_err(|e| e.to_string())?;
        let file = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
        Ok(Self {
            file,
            tmp: TempFile(tmp),
            target: target.to_path_buf(),
        })
    }

    /// The open file; `&File` reads, writes and seeks.
    pub(crate) fn file(&self) -> &File {
        &self.file
    }

    /// Flushes the file to the disk and closes it.
    pub(crate) fn sync(self) -> Result<SyncedFile, String> {
        self.file
            .sync_all()
            .map_err(|e| format!("{}: {e}", self.tmp.0.display()))?;
        Ok(SyncedFile {
            tmp: self.tmp,
            target: self.target,
        })
    }
}

impl SyncedFile {
    /// Renames the file over its target. A crash may still undo that until the folder is
    /// synced ([`sync_folder`]), once for all files of a folder; it never leaves half a file.
    pub(crate) fn commit(self) -> Result<(), String> {
        retry(&mut |a, b| std::fs::rename(a, b), &self.tmp.0, &self.target)
    }
}

/// A synced temporary file next to `target` that holds `bytes`.
pub(crate) fn stage_file(target: &Path, bytes: &[u8]) -> Result<SyncedFile, String> {
    let new = AtomicFile::create(target)?;
    new.file()
        .write_all(bytes)
        .map_err(|e| format!("{}: {e}", target.display()))?;
    new.sync()
}

/// Replaces the file at `target` with one that holds `bytes`.
pub(crate) fn write_file(target: &Path, bytes: &[u8]) -> Result<(), String> {
    commit_file(stage_file(target, bytes)?)
}

/// Renames one synced file over its target and syncs the folder.
pub(crate) fn commit_file(file: SyncedFile) -> Result<(), String> {
    let folder = folder_of(&file.target).to_path_buf();
    file.commit()?;
    // The target already holds the new bytes, so this is no reason to report a failed save.
    let _ = sync_folder(&folder);
    Ok(())
}

/// The disk operations of a folder swap, in one place so tests can record or fail them.
#[derive(Debug)]
pub(crate) enum DiskOp<'a> {
    SyncFiles(&'a [PathBuf]),
    SyncFolders(&'a [PathBuf]),
    Rename(&'a Path, &'a Path),
}

pub(crate) type Disk<'a> = dyn FnMut(DiskOp<'_>) -> io::Result<()> + 'a;

/// Runs an operation on the real disk.
pub(crate) fn disk(op: DiskOp<'_>) -> io::Result<()> {
    match op {
        DiskOp::SyncFiles(files) => sync_files(files),
        DiskOp::SyncFolders(folders) => folders.iter().try_for_each(|f| sync_folder(f)),
        DiskOp::Rename(from, to) => std::fs::rename(from, to),
    }
}

/// Syncs the finished folder `tmp`, then moves it to `target`. On error `target` is as it
/// was; `tmp` is deleted, unless the original could not be put back (then both are kept and
/// named).
pub(crate) fn commit_dir(tmp: &Path, target: &Path, disk: &mut Disk<'_>) -> Result<(), String> {
    let t0 = std::time::Instant::now();
    let synced = tree(tmp).and_then(|(files, folders)| {
        disk(DiskOp::SyncFiles(&files))?;
        disk(DiskOp::SyncFolders(&folders))
    });
    if let Err(e) = synced {
        let _ = std::fs::remove_dir_all(tmp);
        return Err(format!("cannot sync the new files: {e}"));
    }
    let t1 = t0.elapsed();
    let r = swap_into_place(tmp, target, &mut |from, to| disk(DiskOp::Rename(from, to)));
    eprintln!("TRACE sync {t1:?} swap {:?}", t0.elapsed() - t1);
    r
}

/// The files and the folders (`root` last) below `root`.
fn tree(root: &Path) -> io::Result<(Vec<PathBuf>, Vec<PathBuf>)> {
    fn walk(dir: &Path, files: &mut Vec<PathBuf>, folders: &mut Vec<PathBuf>) -> io::Result<()> {
        for item in std::fs::read_dir(dir)? {
            let item = item?;
            if item.file_type()?.is_dir() {
                walk(&item.path(), files, folders)?;
            } else {
                files.push(item.path());
            }
        }
        folders.push(dir.to_path_buf());
        Ok(())
    }
    let (mut files, mut folders) = (Vec::new(), Vec::new());
    walk(root, &mut files, &mut folders)?;
    Ok((files, folders))
}

fn sync_files(files: &[PathBuf]) -> io::Result<()> {
    let sync = |file: &PathBuf| {
        // Windows flushes only through a handle that may write; elsewhere reading is enough.
        File::options()
            .read(true)
            .write(cfg!(windows))
            .open(file)
            .and_then(|f| f.sync_all())
            .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", file.display())))
    };
    let share = files.len().div_ceil(SYNC_THREADS).max(1);
    std::thread::scope(|scope| {
        let threads: Vec<_> = files
            .chunks(share)
            .map(|share| scope.spawn(move || share.iter().try_for_each(sync)))
            .collect();
        threads.into_iter().try_for_each(|thread| {
            thread
                .join()
                .unwrap_or_else(|_| Err(io::Error::other("a sync thread panicked")))
        })
    })
}

/// Syncs a folder's entries (its new, renamed and deleted names). Windows has no such call
/// and some network file systems refuse it: then the file system keeps its own order.
pub(crate) fn sync_folder(folder: &Path) -> io::Result<()> {
    if cfg!(not(unix)) {
        return Ok(());
    }
    match File::open(folder)?.sync_all() {
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::InvalidInput | io::ErrorKind::Unsupported
            ) =>
        {
            Ok(())
        }
        result => result,
    }
}

type Rename<'a> = dyn FnMut(&Path, &Path) -> io::Result<()> + 'a;

/// Moves the finished `tmp` folder to `target`; see [`commit_dir`] for what an error leaves.
fn swap_into_place(tmp: &Path, target: &Path, rename: &mut Rename<'_>) -> Result<(), String> {
    let cleanup = |message: String| {
        let _ = std::fs::remove_dir_all(tmp);
        message
    };
    if !target.exists() {
        retry(rename, tmp, target).map_err(cleanup)?;
        let _ = sync_folder(folder_of(target));
        return Ok(());
    }
    let old = old_copy(target).map_err(|e| cleanup(e.to_string()))?;
    let done = unique_sibling(target, "tf-done").map_err(|e| cleanup(e.to_string()))?;
    retry(rename, target, &old).map_err(cleanup)?;
    if let Err(error) = retry(rename, tmp, target) {
        return match retry(rename, &old, target) {
            Ok(()) => Err(cleanup(error)),
            // Nothing is deleted: the original is in `old`, the new save in `tmp`.
            Err(undo) => Err(format!(
                "{error}; the original is at {} and the new save at {}: {undo}",
                old.display(),
                tmp.display()
            )),
        };
    }
    // The save is complete. `.tf-done` marks the old copy as replaced, so after a crash the
    // next save may delete it. It goes only once the swap itself is on the disk.
    let on_disk = sync_folder(folder_of(target)).is_ok();
    let replaced = match retry(rename, &old, &done) {
        Ok(()) => &done,
        Err(_) => &old,
    };
    if on_disk {
        let _ = std::fs::remove_dir_all(replaced);
    }
    Ok(())
}

fn retry(rename: &mut Rename<'_>, from: &Path, to: &Path) -> Result<(), String> {
    let mut attempt = 1;
    loop {
        match rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if attempt >= RENAME_ATTEMPTS => {
                return Err(format!(
                    "cannot rename {} to {} ({attempt} attempts): {e}",
                    from.display(),
                    to.display()
                ));
            }
            Err(e) => {
                eprintln!("TRACE retry {attempt} {}: {e}", from.display());
                attempt += 1;
                std::thread::sleep(RENAME_PAUSE);
            }
        }
    }
}

/// Where the original waits while a save swaps folders: `<target>.tf-old`.
pub(crate) fn old_copy(target: &Path) -> Result<PathBuf, IoError> {
    sibling(target, "tf-old")
}

/// Whether a save of the UFO `target` stopped between its renames: `target` is missing and
/// its `.tf-old` is a UFO in a real folder (not a link).
pub(crate) fn interrupted(target: &Path) -> bool {
    let missing =
        std::fs::symlink_metadata(target).is_err_and(|e| e.kind() == io::ErrorKind::NotFound);
    missing
        && old_copy(target).is_ok_and(|old| {
            std::fs::symlink_metadata(&old).is_ok_and(|m| m.is_dir())
                && old.join("metainfo.plist").is_file()
        })
}

/// Undoes an interrupted save of the UFO `target`: `.tf-old`, the last complete copy, becomes
/// `target` again. Does nothing when the save was not interrupted. The caller holds the
/// target's exclusive lock, so a running save is never mistaken for an interrupted one.
pub(crate) fn restore(target: &Path) -> Result<(), IoError> {
    if interrupted(target) {
        let old = old_copy(target)?;
        std::fs::rename(&old, target).map_err(|e| IoError::io(&old, &e))?;
        let _ = sync_folder(folder_of(target));
    }
    Ok(())
}

/// Deletes what interrupted saves of `target` left next to it: replaced copies (`.tf-done`),
/// and unfinished ones (`.tf-tmp`, `.tf-render`) once they are a day old at `now`. Only names
/// with a UUID, as `tf-io` makes them, and never through a link. Housekeeping: a file that
/// cannot be deleted stays.
pub(crate) fn remove_leftovers(target: &Path, now: SystemTime) {
    remove_leftovers_in(folder_of(target), target.file_name(), now);
}

/// As [`remove_leftovers`], in `folder` and for every target when `owner` is `None`.
pub(crate) fn remove_leftovers_in(folder: &Path, owner: Option<&OsStr>, now: SystemTime) {
    let Ok(items) = std::fs::read_dir(folder) else {
        return;
    };
    for item in items.flatten() {
        let name = item.file_name();
        let Some((stem, suffix)) = name.to_str().and_then(|n| n.rsplit_once('.')) else {
            continue;
        };
        let Some((of, id)) = stem.rsplit_once('.') else {
            continue;
        };
        if uuid::Uuid::parse_str(id).is_err() || owner.is_some_and(|owner| owner != of) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(item.path()) else {
            continue;
        };
        let old = meta
            .modified()
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age >= LEFTOVER_AGE);
        let unfinished = matches!(suffix, "tf-tmp" | "tf-render");
        if suffix != "tf-done" && !(unfinished && old) {
            continue;
        }
        let _ = if meta.is_dir() {
            std::fs::remove_dir_all(item.path())
        } else if meta.is_file() {
            std::fs::remove_file(item.path())
        } else {
            Ok(())
        };
    }
}

/// The folder `path` is in; `.` for a bare name.
fn folder_of(path: &Path) -> &Path {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}

/// `<path>.<uuid>.<suffix>`, next to `path`: a name nobody can have prepared.
pub(crate) fn unique_sibling(path: &Path, suffix: &str) -> Result<PathBuf, IoError> {
    sibling(path, &format!("{}.{suffix}", uuid::Uuid::new_v4()))
}

/// `<path>.<suffix>`, next to `path`.
fn sibling(path: &Path, suffix: &str) -> Result<PathBuf, IoError> {
    let name = path.file_name().ok_or_else(|| IoError::Io {
        path: path.to_path_buf(),
        message: "the path has no file name".into(),
    })?;
    let mut name = name.to_os_string();
    name.push(".");
    name.push(suffix);
    Ok(path.with_file_name(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tf-io-atomic-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A folder with a `marker` file (and a `metainfo.plist`, so `restore` treats it as a UFO).
    fn folder(path: &Path, marker: &str) {
        std::fs::create_dir_all(path).unwrap();
        std::fs::write(path.join("marker"), marker).unwrap();
        std::fs::write(path.join("metainfo.plist"), "").unwrap();
    }

    fn marker(path: &Path) -> String {
        std::fs::read_to_string(path.join("marker")).unwrap()
    }

    /// The names in `dir`, sorted.
    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_file_replaces_its_target_only_on_commit() {
        let dir = scratch("file");
        let target = dir.join("a.glif");
        std::fs::write(&target, "old").unwrap();
        let synced = stage_file(&target, b"new").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"old");
        assert_eq!(names(&dir).len(), 2);
        commit_file(synced).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        assert_eq!(names(&dir), ["a.glif"]);

        // Dropped before the rename: the temporary file goes, the target stays.
        drop(AtomicFile::create(&target).unwrap());
        drop(stage_file(&target, b"newer").unwrap());
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        assert_eq!(names(&dir), ["a.glif"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn every_file_and_folder_is_synced_before_the_first_rename() {
        let dir = scratch("order");
        let (tmp, target) = (dir.join("new"), dir.join("f.ufo"));
        folder(&tmp, "new");
        for n in 0..20 {
            std::fs::create_dir_all(tmp.join("glyphs/deep")).unwrap();
            std::fs::write(tmp.join(format!("glyphs/{n}.glif")), "x").unwrap();
        }
        folder(&target, "original");
        let mut log = Vec::new();
        commit_dir(&tmp, &target, &mut |op| {
            log.push(match &op {
                DiskOp::SyncFiles(files) => format!("files {}", files.len()),
                DiskOp::SyncFolders(folders) => {
                    assert_eq!(folders.last(), Some(&tmp));
                    format!("folders {}", folders.len())
                }
                DiskOp::Rename(from, _) => {
                    let name = from.file_name().unwrap().to_str().unwrap();
                    // The old copy is still there when the new one goes in.
                    assert!(name != "new" || dir.join("f.ufo.tf-old").exists());
                    format!("rename {name}")
                }
            });
            disk(op)
        })
        .unwrap();
        assert_eq!(
            log,
            [
                "files 22",
                "folders 3",
                "rename f.ufo",
                "rename new",
                "rename f.ufo.tf-old"
            ]
        );
        assert_eq!(marker(&target), "new");
        assert_eq!(names(&dir), ["f.ufo"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failed_sync_leaves_the_original() {
        let dir = scratch("sync-fails");
        let (tmp, target) = (dir.join("new"), dir.join("f.ufo"));
        folder(&target, "original");
        for fail_folders in [false, true] {
            folder(&tmp, "new");
            let error = commit_dir(&tmp, &target, &mut |op| match op {
                DiskOp::SyncFiles(_) if fail_folders => Ok(()),
                DiskOp::Rename(..) => panic!("renamed after a failed sync"),
                _ => Err(io::Error::other("disk full")),
            })
            .unwrap_err();
            assert!(error.contains("disk full"), "{error}");
            assert_eq!(marker(&target), "original");
            assert_eq!(names(&dir), ["f.ufo"]);
        }
        assert!(sync_files(&[dir.join("nothing")]).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failed_second_rename_puts_the_original_back() {
        let dir = scratch("swap-undo");
        let (tmp, target) = (dir.join("f.ufo.tf-tmp"), dir.join("f.ufo"));
        folder(&tmp, "new");
        folder(&target, "original");
        let mut calls = 0;
        let mut rename = |from: &Path, to: &Path| {
            calls += 1;
            if from == tmp {
                Err(io::Error::other("held open"))
            } else {
                std::fs::rename(from, to)
            }
        };
        let error = swap_into_place(&tmp, &target, &mut rename).unwrap_err();
        assert!(error.contains("3 attempts"), "{error}");
        assert_eq!(calls, 1 + RENAME_ATTEMPTS + 1);
        assert_eq!(marker(&target), "original");
        assert!(!tmp.exists());
        assert!(!dir.join("f.ufo.tf-old").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failed_first_rename_leaves_the_original() {
        let dir = scratch("swap-first");
        let (tmp, target) = (dir.join("f.ufo.tf-tmp"), dir.join("f.ufo"));
        folder(&tmp, "new");
        folder(&target, "original");
        let mut rename = |_: &Path, _: &Path| Err(io::Error::other("locked"));
        swap_into_place(&tmp, &target, &mut rename).unwrap_err();
        assert_eq!(marker(&target), "original");
        assert!(!tmp.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failed_undo_keeps_both_copies_and_restore_brings_the_original_back() {
        let dir = scratch("swap-lost");
        let (tmp, target) = (dir.join("f.ufo.tf-tmp"), dir.join("f.ufo"));
        folder(&tmp, "new");
        folder(&target, "original");
        let mut first = true;
        let mut rename = |from: &Path, to: &Path| {
            if std::mem::take(&mut first) {
                std::fs::rename(from, to)
            } else {
                Err(io::Error::other("locked"))
            }
        };
        let error = swap_into_place(&tmp, &target, &mut rename).unwrap_err();
        assert!(error.contains("the original is at"), "{error}");
        assert_eq!(marker(&dir.join("f.ufo.tf-old")), "original");
        assert_eq!(marker(&tmp), "new");
        assert!(interrupted(&target));
        restore(&target).unwrap();
        assert_eq!(marker(&target), "original");
        assert!(!interrupted(&target));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_completed_swap_leaves_no_sibling_folders() {
        let dir = scratch("swap-done");
        let (tmp, target) = (dir.join("f.ufo.tf-tmp"), dir.join("f.ufo"));
        folder(&tmp, "new");
        folder(&target, "original");
        swap_into_place(&tmp, &target, &mut |a, b| std::fs::rename(a, b)).unwrap();
        assert_eq!(marker(&target), "new");
        assert_eq!(names(&dir), ["f.ufo"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_rename_that_succeeds_on_retry_completes_the_swap() {
        let dir = scratch("swap-retry");
        let (tmp, target) = (dir.join("f.ufo.tf-tmp"), dir.join("f.ufo"));
        folder(&tmp, "new");
        let mut failures = 2;
        let mut rename = |from: &Path, to: &Path| {
            if failures > 0 {
                failures -= 1;
                Err(io::Error::other("busy"))
            } else {
                std::fs::rename(from, to)
            }
        };
        swap_into_place(&tmp, &target, &mut rename).unwrap();
        assert_eq!(marker(&target), "new");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn restore_needs_a_missing_target_and_a_ufo() {
        let dir = scratch("restore");
        let target = dir.join("f.ufo");
        folder(&target, "current");
        folder(&dir.join("f.ufo.tf-old"), "maybe the only original");
        restore(&target).unwrap();
        assert_eq!(marker(&target), "current");
        assert_eq!(marker(&dir.join("f.ufo.tf-old")), "maybe the only original");
        // A `.tf-old` that is not a UFO is not restored.
        std::fs::remove_dir_all(&target).unwrap();
        std::fs::remove_file(dir.join("f.ufo.tf-old/metainfo.plist")).unwrap();
        restore(&target).unwrap();
        assert!(!target.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_old_leftovers_of_the_target_are_removed() {
        let dir = scratch("leftovers");
        let target = dir.join("f.ufo");
        let id = uuid::Uuid::new_v4();
        let ours = |suffix: &str| format!("f.ufo.{id}.{suffix}");
        let kept = [
            "f.ufo".to_owned(),
            "f.ufo.tf-old".to_owned(),
            "f.ufo.tf-tmp".to_owned(),
            format!("g.ufo.{id}.tf-tmp"),
            format!("f.ufo.{id}.txt"),
        ];
        for name in &kept {
            folder(&dir.join(name), "keep");
        }
        folder(&dir.join(ours("tf-tmp")), "unfinished");
        folder(&dir.join(ours("tf-done")), "replaced");
        std::fs::write(dir.join(ours("tf-render")), "unfinished").unwrap();
        let sorted = |more: &[String]| {
            let mut all: Vec<String> = kept.iter().chain(more).cloned().collect();
            all.sort();
            all
        };

        // A young unfinished copy may belong to a save on another computer.
        let now = SystemTime::now();
        remove_leftovers(&target, now);
        assert_eq!(names(&dir), sorted(&[ours("tf-tmp"), ours("tf-render")]));
        remove_leftovers(&target, now + LEFTOVER_AGE + Duration::from_secs(60));
        assert_eq!(names(&dir), sorted(&[]));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_path_without_a_file_name_is_refused() {
        assert_eq!(sibling(Path::new("/"), "x").unwrap_err().code(), "E_IO");
        assert!(AtomicFile::create(Path::new("/")).is_err());
    }

    #[test]
    fn a_bare_name_is_in_the_current_folder() {
        assert_eq!(folder_of(Path::new("f.ufo")), Path::new("."));
        assert_eq!(folder_of(Path::new("a/f.ufo")), Path::new("a"));
    }
}
