//! The `.typefaced` package (implementation plan §9, ADR-0005, gate G5; M1 Step 11): a zip
//! holding `manifest.json`, the project (`font.designspace` + `masters/*.ufo`, or a single
//! `masters/<name>.ufo`), and `assets/` and `ai/` files that M1 keeps as bytes.
//!
//! Load: the archive is untrusted (§5.17, §11.1). Every entry name is checked
//! ([`check_relative_path`]: no root, drive, `..`, backslash, colon, trailing dot or space,
//! device name), names have a maximum length and depth and may not collide ignoring case,
//! symlink entries are refused, and the entry count, the total size and each entry's compression ratio are limited on the bytes
//! actually read, never on the sizes the headers claim. The project entries are extracted
//! one by one by this module into a work folder the caller gives (never
//! `ZipArchive::extract`), then loaded by [`load_ufo`] or [`load_designspace`]; `assets/` and
//! `ai/` go to [`Font::project`] as bytes. A newer `formatVersion` opens read-only.
//!
//! Save: the project is saved into the work folder, then the package is written to a
//! temporary sibling, synced and renamed over the target. The output is deterministic
//! (sorted entries, a fixed 1980-01-01 timestamp and Unix attributes, no extra fields; deflate
//! except already-compressed files, which are stored), so saving an unchanged project gives
//! the same bytes.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use tf_model::{Font, ProjectFiles};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, System, ZipArchive, ZipWriter};

use crate::IoError;
use crate::atomic::{self, AtomicFile};
use crate::designspace::{DesignspaceSession, load_designspace, save_designspace};
use crate::error::chain;
use crate::incremental::{self, Stamp};
use crate::limits::{MAX_DEPTH, check_relative_path};
use crate::ufo::{UfoSession, load_ufo, save_ufo};

/// The `formatVersion` this build writes.
pub const FORMAT_VERSION: u32 = 1;
/// Maximum number of entries in a package.
pub const MAX_PACKAGE_ENTRIES: u64 = 100_000;
/// Maximum length of an entry name in bytes.
pub const MAX_ENTRY_NAME_BYTES: u64 = 1_024;
/// Maximum number of parts of an entry name: a UFO may be [`MAX_DEPTH`] deep, and it lies in
/// `masters/<name>.ufo/`.
pub const MAX_ENTRY_NAME_DEPTH: u64 = MAX_DEPTH + 2;
/// Maximum total uncompressed size of a package's entries.
pub const MAX_PACKAGE_BYTES: u64 = 1 << 30;
/// Maximum ratio of an entry's uncompressed to compressed size.
pub const MAX_COMPRESSION_RATIO: u64 = 100;
/// Entries up to this size skip the ratio check: they cannot be a bomb, and short repetitive
/// files compress beyond 100:1.
pub const RATIO_FREE_BYTES: u64 = 64 << 10;

const MANIFEST: &str = "manifest.json";
const DESIGNSPACE: &str = "font.designspace";
const MASTERS: &str = "masters";
/// Folders whose files the model keeps as bytes (`ProjectFiles`).
const KEPT: [&str; 2] = ["assets", "ai"];
/// Suffixes of the temporary siblings a UFO or designspace save makes in the work folder.
const SAVE_SIBLINGS: [&str; 4] = [".tf-tmp", ".tf-old", ".tf-done", ".tf-render"];
/// Extensions of already-compressed files, stored rather than deflated (G5).
const STORED: [&str; 4] = ["png", "jpg", "jpeg", "zip"];

/// The limits [`load_package`] applies; tests use smaller ones.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PackageLimits {
    pub entries: u64,
    pub bytes: u64,
    pub ratio: u64,
    pub ratio_free: u64,
}

pub(crate) const PACKAGE_LIMITS: PackageLimits = PackageLimits {
    entries: MAX_PACKAGE_ENTRIES,
    bytes: MAX_PACKAGE_BYTES,
    ratio: MAX_COMPRESSION_RATIO,
    ratio_free: RATIO_FREE_BYTES,
};

/// `manifest.json` (G5). Unknown fields are kept, so a save does not drop them.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    format_version: u32,
    app_version: String,
    project_id: String,
    entry: String,
    #[serde(flatten)]
    other: serde_json::Map<String, serde_json::Value>,
}

#[derive(Clone, Debug)]
enum Project {
    Ufo(Box<UfoSession>),
    Designspace(Box<DesignspaceSession>),
}

/// What a save needs beyond the model: the work folder holding the extracted project, the
/// manifest, and the project's own session.
#[derive(Clone, Debug)]
pub struct PackageSession {
    work: PathBuf,
    manifest: Manifest,
    project: Project,
    /// The package file last read or written, and its stamp (M1 Step 12); `None` for a
    /// package not written yet.
    stamp: Option<(PathBuf, Stamp)>,
}

impl PackageSession {
    /// Whether the package has a newer `formatVersion` than this build writes: it opened
    /// read-only, and [`save_package`] refuses it (`E_READ_ONLY`).
    #[must_use]
    pub fn read_only(&self) -> bool {
        self.manifest.format_version > FORMAT_VERSION
    }

    /// The package's `formatVersion`.
    #[must_use]
    pub fn format_version(&self) -> u32 {
        self.manifest.format_version
    }

    /// The folder the project was extracted to.
    #[must_use]
    pub fn work(&self) -> &Path {
        &self.work
    }

    /// The manifest fields this build does not know, which a save keeps.
    pub(crate) fn unknown_fields(&self) -> &serde_json::Map<String, serde_json::Value> {
        &self.manifest.other
    }

    /// The UFO session of a single-UFO package and the UFO's folder name.
    #[must_use]
    pub(crate) fn ufo(&self) -> Option<(&str, &UfoSession)> {
        let name = self.manifest.entry.strip_prefix("masters/")?;
        match &self.project {
            Project::Ufo(session) => Some((name, session)),
            Project::Designspace(_) => None,
        }
    }

    /// The designspace session of a designspace package.
    #[must_use]
    pub(crate) fn designspace(&self) -> Option<&DesignspaceSession> {
        match &self.project {
            Project::Designspace(session) => Some(session),
            Project::Ufo(_) => None,
        }
    }
}

/// As [`ufo::adopt`](crate::ufo::adopt), for the project in a package. The files outside it
/// (`assets/`, `ai/`) are the caller's to compare.
pub(crate) fn adopt(
    session: &mut PackageSession,
    font: &Font,
    path: &Path,
) -> Result<bool, IoError> {
    match &mut session.project {
        Project::Ufo(ufo) => crate::ufo::adopt(ufo, font, font.default_source(), path),
        Project::Designspace(designspace) => crate::designspace::adopt(designspace, font, path),
    }
}

/// The project of a new package (`doc.saveAs` to `.typefaced`, M1 Step 13).
#[derive(Debug)]
pub(crate) enum NewProject {
    /// One UFO, stored as `masters/<name>`; `name` ends in `.ufo`.
    Ufo {
        name: String,
        session: Box<UfoSession>,
    },
    /// A designspace, stored as `font.designspace`; its sources must name UFOs under
    /// `masters/`, or the save is refused (G5 layout).
    Designspace(Box<DesignspaceSession>),
}

/// A session for a new package of `project`, to be written by [`save_package`]. `work`
/// (an empty folder or none yet; its parent must exist) receives the project; the manifest
/// gets `app_version`, `project_id` or a new UUID, and the fields `other`.
pub(crate) fn new_package(
    project: NewProject,
    work: &Path,
    app_version: &str,
    project_id: Option<&str>,
    other: serde_json::Map<String, serde_json::Value>,
) -> Result<PackageSession, IoError> {
    let (entry, project) = match project {
        NewProject::Ufo { name, session } => {
            if crate::check_name(&name).is_err() || !name.ends_with(".ufo") {
                return Err(IoError::InvalidField {
                    path: work.to_path_buf(),
                    message: format!("{name:?} is not a UFO folder name"),
                });
            }
            (format!("{MASTERS}/{name}"), Project::Ufo(session))
        }
        NewProject::Designspace(session) => (DESIGNSPACE.to_owned(), Project::Designspace(session)),
    };
    prepare_work(work)?;
    let project_id = project_id
        .filter(|id| uuid::Uuid::parse_str(id).is_ok())
        .map_or_else(|| uuid::Uuid::new_v4().to_string(), str::to_owned);
    Ok(PackageSession {
        work: work.to_path_buf(),
        manifest: Manifest {
            format_version: FORMAT_VERSION,
            app_version: app_version.to_owned(),
            project_id,
            entry,
            other,
        },
        project,
        stamp: None,
    })
}

/// Loads a `.typefaced` package, extracting its project into `work`, which must be an empty
/// folder or not exist (its parent must). The caller owns `work` and deletes it when the
/// document closes, and also after an error: a refused package may have left files there.
///
/// It blocks (file I/O): async callers run it on a blocking thread.
pub fn load_package(path: &Path, work: &Path) -> Result<(Font, PackageSession), IoError> {
    load_with(path, work, PACKAGE_LIMITS)
}

pub(crate) fn load_with(
    path: &Path,
    work: &Path,
    limits: PackageLimits,
) -> Result<(Font, PackageSession), IoError> {
    let file = std::fs::File::open(path).map_err(|e| IoError::io(path, &e))?;
    let length = file.metadata().map_err(|e| IoError::io(path, &e))?.len();
    let mut archive = ZipArchive::new(std::io::BufReader::new(file))
        .map_err(|e| invalid(path, format!("not a zip archive: {}", chain(&e))))?;
    prepare_work(work)?;
    let kept = extract(path, &mut archive, length, work, limits)?;
    let manifest = kept
        .manifest
        .ok_or_else(|| invalid(path, format!("{MANIFEST} is missing")))?;
    let manifest = migrate(read_manifest(path, &manifest)?);
    let entry = work.join(
        check_relative_path(&manifest.entry)
            .map_err(|r| invalid(path, format!("the manifest entry: {r}")))?,
    );
    let designspace = manifest.entry == DESIGNSPACE;
    let present = if designspace {
        entry.is_file()
    } else {
        entry.is_dir()
    };
    if !present {
        return Err(invalid(
            path,
            format!(
                "the manifest entry {:?} is not in the package",
                manifest.entry
            ),
        ));
    }
    let (mut font, project) = if designspace {
        let (font, session) = load_designspace(&entry)?;
        (font, Project::Designspace(Box::new(session)))
    } else {
        let (font, session) = load_ufo(&entry)?;
        (font, Project::Ufo(Box::new(session)))
    };
    font.set_project(ProjectFiles {
        id: Some(manifest.project_id.clone()),
        files: kept.files,
    });
    let session = PackageSession {
        work: work.to_path_buf(),
        manifest,
        project,
        stamp: Some((path.to_path_buf(), incremental::stamp_file(path)?)),
    };
    Ok((font, session))
}

/// Saves the font as a `.typefaced` package at `path`: its project into the session's work
/// folder first, then the archive. On error the target is unchanged. Saving over the
/// package the session last read or wrote fails with `E_EXTERNAL_CHANGE` when another
/// program changed it since, unless `force` is set.
///
/// It takes no lock (see [`save_ufo`](crate::save_ufo)) and blocks (file I/O): async callers
/// run it on a blocking thread.
pub fn save_package(
    font: &Font,
    session: &mut PackageSession,
    path: &Path,
    force: bool,
) -> Result<(), IoError> {
    if session.read_only() {
        return Err(IoError::ReadOnly {
            path: path.to_path_buf(),
            message: format!(
                "the package has format version {}; this build writes {FORMAT_VERSION}",
                session.manifest.format_version
            ),
        });
    }
    let failed = |message: String| IoError::SaveFailed {
        path: path.to_path_buf(),
        message,
    };
    // Checked before anything is written, so a refused save changes nothing.
    for name in font.project().files.keys() {
        if !is_kept(name) || check_relative_path(name).is_err() {
            return Err(failed(format!(
                "{name:?} is not a plain path under assets/ or ai/"
            )));
        }
    }
    if !force
        && let Some((stamped, stamp)) = &session.stamp
        && stamped == path
        && !incremental::same_bytes(path, stamp)?
    {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        return Err(incremental::external(path, name.into_iter().collect()));
    }
    let entry = session.work.join(&session.manifest.entry);
    // A new package's work folder is empty: `masters/` comes with the first save.
    if let Some(parent) = entry.parent() {
        std::fs::create_dir_all(parent).map_err(|e| IoError::io(parent, &e))?;
    }
    match &mut session.project {
        Project::Ufo(ufo) => save_ufo(font, ufo, &entry, force)?,
        Project::Designspace(designspace) => save_designspace(font, designspace, &entry, force)?,
    }
    let mut entries: BTreeMap<String, Content> = BTreeMap::new();
    walk_work(&session.work, &session.work, &mut entries)?;
    for (name, bytes) in &font.project().files {
        entries.insert(name.clone(), Content::Bytes(Arc::clone(bytes)));
    }
    let mut manifest = serde_json::to_vec_pretty(&session.manifest)
        .map_err(|e| failed(format!("the manifest: {e}")))?;
    manifest.push(b'\n');
    entries.insert(MANIFEST.to_owned(), Content::Bytes(manifest.into()));
    check_entries(&entries).map_err(failed)?;
    write_atomic(path, &entries).map_err(failed)?;
    session.stamp = Some((path.to_path_buf(), incremental::stamp_file(path)?));
    Ok(())
}

/// Applies the load rules to what a save is about to write, so a save never produces a
/// package that `load_package` refuses: the name limits, the layout, case collisions, the
/// count and the total.
/// (The ratio is handled by [`write_atomic`].)
fn check_entries(entries: &BTreeMap<String, Content>) -> Result<(), String> {
    let count = u64::try_from(entries.len()).unwrap_or(u64::MAX);
    if count > MAX_PACKAGE_ENTRIES {
        return Err(format!(
            "{count} entries, over the limit of {MAX_PACKAGE_ENTRIES}"
        ));
    }
    let mut names = Names::default();
    let mut total = 0_u64;
    for (name, content) in entries {
        if let Err((what, actual, limit)) = check_name_size(name) {
            return Err(format!("{what} is {actual}, over the limit of {limit}"));
        }
        check_relative_path(name).map_err(|r| format!("{name:?}: {r}"))?;
        check_layout(name, false).map_err(|m| format!("{name:?}: {m}"))?;
        names
            .add(name, false)
            .map_err(|m| format!("{name:?}: {m}"))?;
        let size = match content {
            Content::File(file) => std::fs::metadata(file)
                .map_err(|e| format!("{}: {e}", file.display()))?
                .len(),
            Content::Bytes(bytes) => u64::try_from(bytes.len()).unwrap_or(u64::MAX),
        };
        total = total.saturating_add(size);
    }
    if total > MAX_PACKAGE_BYTES {
        return Err(format!(
            "{total} bytes in total, over the limit of {MAX_PACKAGE_BYTES}"
        ));
    }
    Ok(())
}

/// One entry's bytes when the package is written.
enum Content {
    File(PathBuf),
    Bytes(Arc<[u8]>),
}

/// Adds every file under `dir` (in the work folder `root`) except the temporary siblings a
/// save makes next to the project entry (in `root` and `root/masters`), keyed by its
/// `/`-separated path.
fn walk_work(root: &Path, dir: &Path, out: &mut BTreeMap<String, Content>) -> Result<(), IoError> {
    let sibling_level = dir == root || dir == root.join(MASTERS);
    for item in std::fs::read_dir(dir).map_err(|e| IoError::io(dir, &e))? {
        let item = item.map_err(|e| IoError::io(dir, &e))?;
        let path = item.path();
        let name = item.file_name();
        if sibling_level && is_save_sibling(&name.to_string_lossy()) {
            continue;
        }
        let kind = item.file_type().map_err(|e| IoError::io(&path, &e))?;
        if kind.is_dir() {
            walk_work(root, &path, out)?;
        } else if kind.is_file() {
            let rel = path.strip_prefix(root).unwrap_or(&path);
            let key: Vec<_> = rel.iter().map(|c| c.to_string_lossy()).collect();
            out.insert(key.join("/"), Content::File(path));
        }
    }
    Ok(())
}

/// Writes the archive to a temporary sibling, syncs it and renames it over `path`. An entry
/// that deflates beyond what [`load_package`] accepts (more than 100:1 above 64 KiB) is
/// written again, stored: the output stays a function of the entries.
fn write_atomic(path: &Path, entries: &BTreeMap<String, Content>) -> Result<(), String> {
    atomic::remove_leftovers(path, SystemTime::now());
    let mut archive = write_archive(path, entries, &BTreeSet::new())?;
    let over = over_ratio(archive.file())?;
    if !over.is_empty() {
        archive = write_archive(path, entries, &over)?;
    }
    atomic::commit_file(archive.sync()?)
}

fn write_archive(
    path: &Path,
    entries: &BTreeMap<String, Content>,
    stored: &BTreeSet<String>,
) -> Result<AtomicFile, String> {
    let archive = AtomicFile::create(path)?;
    write_zip(std::io::BufWriter::new(archive.file()), entries, stored)?
        .into_inner()
        .map_err(|e| e.to_string())?;
    Ok(archive)
}

/// The entries of a written archive that [`load_package`] would refuse for their ratio.
fn over_ratio(archive: &std::fs::File) -> Result<BTreeSet<String>, String> {
    let mut archive = ZipArchive::new(std::io::BufReader::new(archive)).map_err(|e| chain(&e))?;
    let mut over = BTreeSet::new();
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index).map_err(|e| chain(&e))?;
        if entry.size() > RATIO_FREE_BYTES
            && entry.size()
                > entry
                    .compressed_size()
                    .saturating_mul(MAX_COMPRESSION_RATIO)
        {
            over.insert(entry.name().map_err(|e| chain(&e))?.into_owned());
        }
    }
    Ok(over)
}

fn write_zip<W: Write + Seek>(
    out: W,
    entries: &BTreeMap<String, Content>,
    stored: &BTreeSet<String>,
) -> Result<W, String> {
    let mut zip = ZipWriter::new(out);
    for (name, content) in entries {
        let extension = name.rsplit_once('.').map_or("", |(_, e)| e);
        let method =
            if stored.contains(name) || STORED.iter().any(|s| s.eq_ignore_ascii_case(extension)) {
                CompressionMethod::Stored
            } else {
                CompressionMethod::Deflated
            };
        let options = SimpleFileOptions::default()
            .compression_method(method)
            .last_modified_time(DateTime::default())
            .system(System::Unix)
            .unix_permissions(0o644);
        zip.start_file(name.as_str(), options)
            .map_err(|e| format!("{name}: {}", chain(&e)))?;
        let bytes = match content {
            Content::File(file) => {
                std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?
            }
            Content::Bytes(bytes) => bytes.to_vec(),
        };
        zip.write_all(&bytes).map_err(|e| format!("{name}: {e}"))?;
    }
    zip.finish().map_err(|e| chain(&e))
}

/// `work` must be an empty folder or not exist (then it is created, without its parents);
/// never a link.
fn prepare_work(work: &Path) -> Result<(), IoError> {
    let refuse = |message: &str| IoError::Io {
        path: work.to_path_buf(),
        message: message.to_owned(),
    };
    match std::fs::symlink_metadata(work) {
        Err(_) => std::fs::create_dir(work).map_err(|e| IoError::io(work, &e)),
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => {
            let mut items = std::fs::read_dir(work).map_err(|e| IoError::io(work, &e))?;
            if items.next().is_some() {
                return Err(refuse("the work folder for the package is not empty"));
            }
            Ok(())
        }
        Ok(_) => Err(refuse("the work folder for the package is not a folder")),
    }
}

/// What extraction keeps in memory: the manifest bytes and the `assets/` and `ai/` files.
struct Kept {
    manifest: Option<Vec<u8>>,
    files: BTreeMap<String, Arc<[u8]>>,
}

/// Extracts the project entries into `work` (streamed, never all in memory) and returns the
/// manifest and the kept files. `length` is the archive's size on disk: no entry can hold
/// more compressed bytes than that, whatever its header says.
fn extract<R: Read + Seek>(
    path: &Path,
    archive: &mut ZipArchive<R>,
    length: u64,
    work: &Path,
    limits: PackageLimits,
) -> Result<Kept, IoError> {
    let count = u64::try_from(archive.len()).unwrap_or(u64::MAX);
    if count > limits.entries {
        return Err(IoError::LimitExceeded {
            path: path.to_path_buf(),
            what: "the number of entries",
            actual: count,
            limit: limits.entries,
        });
    }
    let mut names = Names::default();
    let mut kept = Kept {
        manifest: None,
        files: BTreeMap::new(),
    };
    let mut total = 0_u64;
    for index in 0..archive.len() {
        let mut file = archive
            .by_index(index)
            .map_err(|e| invalid(path, format!("entry {index}: {}", chain(&e))))?;
        let raw = file
            .name()
            .map_err(|e| invalid(path, format!("entry {index}: {}", chain(&e))))?
            .into_owned();
        // Before any message that quotes the name.
        check_name_size(&raw).map_err(|(what, actual, limit)| IoError::LimitExceeded {
            path: path.to_path_buf(),
            what,
            actual,
            limit,
        })?;
        let bad = |message: String| invalid(path, format!("entry {raw:?}: {message}"));
        let outside = |reason: &str| IoError::PathOutsideProject {
            path: path.to_path_buf(),
            reason: format!("entry {raw:?}: {reason}"),
        };
        if file.is_symlink() {
            return Err(outside("symbolic links are not supported"));
        }
        let is_dir = file.is_dir();
        let name = if is_dir {
            raw.strip_suffix('/').unwrap_or(&raw)
        } else {
            raw.as_str()
        };
        let rel = check_relative_path(name).map_err(outside)?;
        check_layout(name, is_dir).map_err(bad)?;
        names.add(name, is_dir).map_err(bad)?;
        if is_dir {
            if !is_kept(name) {
                let dir = work.join(&rel);
                std::fs::create_dir_all(&dir).map_err(|e| IoError::io(&dir, &e))?;
            }
            continue;
        }
        // The caps apply to the bytes the decompressor yields; the deflate stream itself is
        // bounded by the compressed size, so a header that understates a size cannot help,
        // and one that overstates the compressed size is cut to the archive's length.
        let compressed = file.compressed_size().min(length);
        let ratio_cap = compressed
            .saturating_mul(limits.ratio)
            .max(limits.ratio_free);
        let cap = ratio_cap.min(limits.bytes - total);
        let mut bytes = Vec::new();
        let target = work.join(&rel);
        let read = if name == MANIFEST || is_kept(name) {
            (&mut file)
                .take(cap + 1)
                .read_to_end(&mut bytes)
                .map_err(|e| bad(e.to_string()))
                .map(|n| u64::try_from(n).unwrap_or(u64::MAX))?
        } else {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| IoError::io(parent, &e))?;
            }
            let out = std::fs::File::create_new(&target).map_err(|e| IoError::io(&target, &e))?;
            let mut out = std::io::BufWriter::new(out);
            let n = std::io::copy(&mut (&mut file).take(cap + 1), &mut out)
                .map_err(|e| bad(e.to_string()))?;
            out.flush().map_err(|e| IoError::io(&target, &e))?;
            n
        };
        if read > ratio_cap {
            return Err(IoError::LimitExceeded {
                path: path.to_path_buf(),
                what: "the compression ratio of an entry",
                actual: read / compressed.max(1),
                limit: limits.ratio,
            });
        }
        if read > cap {
            return Err(IoError::LimitExceeded {
                path: path.to_path_buf(),
                what: "the total uncompressed size in bytes",
                actual: total.saturating_add(read),
                limit: limits.bytes,
            });
        }
        total += read;
        if name == MANIFEST {
            kept.manifest = Some(bytes);
        } else if is_kept(name) {
            kept.files.insert(name.to_owned(), bytes.into());
        }
    }
    Ok(kept)
}

fn is_save_sibling(name: &str) -> bool {
    SAVE_SIBLINGS.iter().any(|s| name.ends_with(s))
}

fn is_kept(name: &str) -> bool {
    name.split('/')
        .next()
        .is_some_and(|top| KEPT.contains(&top))
}

/// Checks the length and depth of an entry name; the error is what is over its limit, the
/// value and the limit.
fn check_name_size(name: &str) -> Result<(), (&'static str, u64, u64)> {
    let size = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
    let bytes = size(name.len());
    if bytes > MAX_ENTRY_NAME_BYTES {
        return Err((
            "the length of an entry name in bytes",
            bytes,
            MAX_ENTRY_NAME_BYTES,
        ));
    }
    // A folder entry ends in `/`.
    let depth = size(name.trim_end_matches('/').split('/').count());
    if depth > MAX_ENTRY_NAME_DEPTH {
        return Err((
            "the folder depth of an entry name",
            depth,
            MAX_ENTRY_NAME_DEPTH,
        ));
    }
    Ok(())
}

/// The G5 layout: `manifest.json` and `font.designspace` files, and everything else under
/// `masters/`, `assets/` or `ai/`. A save sibling name where a save makes them (the top level
/// and directly under `masters/`) is refused: the UFO load would treat it as an interrupted
/// save, and the package save skips it.
fn check_layout(name: &str, is_dir: bool) -> Result<(), String> {
    let (top, rest) = name.split_once('/').unwrap_or((name, ""));
    let master = if top == MASTERS {
        rest.split('/').next().unwrap_or("")
    } else {
        ""
    };
    if is_save_sibling(top) || is_save_sibling(master) {
        return Err("names ending in a save suffix (.tf-tmp, .tf-old, …) are reserved".into());
    }
    let ok = match top {
        MANIFEST | DESIGNSPACE => !is_dir && rest.is_empty(),
        MASTERS => true,
        _ => KEPT.contains(&top),
    };
    if ok {
        Ok(())
    } else {
        Err(format!(
            "not part of a package ({MANIFEST}, {DESIGNSPACE}, {MASTERS}/, assets/, ai/)"
        ))
    }
}

/// Entry names and the folders they imply, compared ignoring case: two spellings of one path
/// would be one file on Windows and macOS.
///
/// A tree with one node per part of a path, so its size follows the length of the names. The
/// key is the parent's id and the part in lower case.
#[derive(Default)]
struct Names(BTreeMap<(usize, String), NameNode>);

struct NameNode {
    /// The top level is 0.
    id: usize,
    /// The part as it was first spelled, when that is not its lower case.
    spelled: Option<Box<str>>,
    is_dir: bool,
}

impl Names {
    fn add(&mut self, name: &str, is_dir: bool) -> Result<(), String> {
        let mut parent = 0;
        let mut rest = Some(name);
        while let Some(path) = rest {
            let (part, after) = match path.split_once('/') {
                Some((part, after)) => (part, Some(after)),
                None => (path, None),
            };
            let dir = after.is_some() || is_dir;
            let next = self.0.len() + 1;
            let lower = part.to_lowercase();
            match self.0.entry((parent, lower)) {
                Entry::Vacant(slot) => {
                    let spelled = (*slot.key().1 != *part).then(|| part.into());
                    slot.insert(NameNode {
                        id: next,
                        spelled,
                        is_dir: dir,
                    });
                    parent = next;
                }
                Entry::Occupied(slot) => {
                    let node = slot.get();
                    let seen = node.spelled.as_deref().unwrap_or(&slot.key().1);
                    if seen != part || node.is_dir != dir {
                        // Every part before this one is spelled as it was first.
                        let folder = &name[..name.len() - path.len()];
                        return Err(format!("collides with {:?}", format!("{folder}{seen}")));
                    }
                    if after.is_none() && !dir {
                        return Err("appears twice".into());
                    }
                    parent = node.id;
                }
            }
            rest = after;
        }
        Ok(())
    }
}

fn read_manifest(path: &Path, bytes: &[u8]) -> Result<Manifest, IoError> {
    let manifest: Manifest =
        serde_json::from_slice(bytes).map_err(|e| invalid(path, format!("{MANIFEST}: {e}")))?;
    let bad = |message: &str| invalid(path, format!("{MANIFEST}: {message}"));
    if manifest.format_version == 0 {
        return Err(bad("formatVersion must be 1 or more"));
    }
    if uuid::Uuid::parse_str(&manifest.project_id).is_err() {
        return Err(bad("projectId is not a UUID"));
    }
    let entry = manifest.entry.as_str();
    let single_ufo = entry
        .strip_prefix("masters/")
        .is_some_and(|ufo| !ufo.contains('/') && ufo.ends_with(".ufo"));
    if entry != DESIGNSPACE && !single_ufo {
        return Err(bad("entry must be font.designspace or masters/<name>.ufo"));
    }
    Ok(manifest)
}

/// Brings a manifest to [`FORMAT_VERSION`]: one step per version. Version 1 is the first, so
/// there is nothing to migrate yet; a newer version stays as it is and opens read-only.
fn migrate(manifest: Manifest) -> Manifest {
    manifest
}

fn invalid(path: &Path, message: String) -> IoError {
    IoError::PackageInvalid {
        path: path.to_path_buf(),
        message,
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const ID: &str = "0b6f2c4e-7d2a-4b8e-9f3c-1a2b3c4d5e6f";

    fn manifest(version: u32, id: &str, entry: &str) -> Vec<u8> {
        format!(
            r#"{{"formatVersion":{version},"appVersion":"0.1.0","projectId":"{id}","entry":"{entry}"}}"#
        )
        .into_bytes()
    }

    fn good_manifest() -> Vec<u8> {
        manifest(1, ID, "masters/a.ufo")
    }

    /// A zip of `entries`, deflated, written by the zip crate as a third-party tool would.
    fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, bytes) in entries {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(label: &str) -> Scratch {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("tf-io-package-{label}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    /// Loads `bytes` as a package into a fresh work folder.
    fn load(bytes: &[u8], limits: PackageLimits) -> Result<(), IoError> {
        let dir = scratch("load");
        let file = dir.0.join("p.typefaced");
        std::fs::write(&file, bytes).unwrap();
        load_with(&file, &dir.0.join("work"), limits).map(|_| ())
    }

    fn assert_refused(result: Result<(), IoError>, code: &str, needle: &str) {
        let error = result.unwrap_err();
        assert_eq!(error.code(), code, "{error}");
        assert!(
            error.to_string().contains(needle),
            "{error} lacks {needle:?}"
        );
    }

    #[test]
    fn every_forbidden_name_form_is_refused() {
        for name in [
            "/masters/a",
            "../a",
            "masters/../../a",
            "C:/a",
            "C:a",
            "masters\\a.ufo",
            "masters/a.ufo:stream",
            "masters/a.",
            "masters/a ",
            "masters/CON",
            "masters/nul.txt",
            "masters/COM1.ufo",
            "masters/lpt9",
            "masters//a",
            "//host/share/a",
        ] {
            let bytes = archive(&[(MANIFEST, &good_manifest()), (name, b"x")]);
            let error = load(&bytes, PACKAGE_LIMITS).unwrap_err();
            assert_eq!(error.code(), "E_PATH_OUTSIDE_PROJECT", "{name}: {error}");
        }
    }

    #[test]
    fn names_colliding_ignoring_case_are_refused() {
        for (a, b) in [
            ("masters/a.ufo/x", "masters/A.ufo/y"),
            ("assets/scan.png", "assets/Scan.png"),
            ("masters/a", "masters/a/b"),
            ("Masters/a", "masters/b"),
        ] {
            let bytes = archive(&[(MANIFEST, &good_manifest()), (a, b"1"), (b, b"2")]);
            let result = load(&bytes, PACKAGE_LIMITS);
            assert!(
                matches!(&result, Err(e) if e.code() == "E_PACKAGE_INVALID"),
                "{a} {b}: {result:?}"
            );
        }
    }

    /// The rule [`Names`] must follow, written plainly: a map from the lower case of every
    /// leading part of every name to its spelling. Its size grows with the square of a name's
    /// length.
    #[derive(Default)]
    struct Prefixes(BTreeMap<String, (String, bool)>);

    impl Prefixes {
        fn add(&mut self, name: &str, is_dir: bool) -> Result<(), String> {
            let parts: Vec<&str> = name.split('/').collect();
            let mut prefix = String::new();
            for (i, part) in parts.iter().enumerate() {
                if i > 0 {
                    prefix.push('/');
                }
                prefix.push_str(part);
                let last = i + 1 == parts.len();
                let dir = !last || is_dir;
                match self.0.get(&prefix.to_lowercase()) {
                    Some((seen, seen_dir)) if *seen != prefix || *seen_dir != dir => {
                        return Err(format!("collides with {seen:?}"));
                    }
                    Some(_) if last && !dir => return Err("appears twice".into()),
                    Some(_) => {}
                    None => {
                        self.0.insert(prefix.to_lowercase(), (prefix.clone(), dir));
                    }
                }
            }
            Ok(())
        }
    }

    proptest! {
        // Few letters, so that names often meet. `Σ` has two lower-case forms: `ς` ends a word.
        #[test]
        fn the_tree_of_names_answers_as_the_map_of_prefixes_does(
            names in proptest::collection::vec(("[aAbΣσ]{1,2}(/[aAbΣσ]{1,2}){0,3}", any::<bool>()), 1..12)
        ) {
            let (mut tree, mut map) = (Names::default(), Prefixes::default());
            for (name, is_dir) in &names {
                let expected = map.add(name, *is_dir);
                prop_assert_eq!(tree.add(name, *is_dir), expected.clone(), "{} in {:?}", name, names);
                // A load or save stops at the first error.
                if expected.is_err() {
                    break;
                }
            }
        }
    }

    #[test]
    fn long_and_deep_names_are_refused() {
        let package = |name: &str| archive(&[(MANIFEST, &good_manifest()), (name, b"x")]);
        let parts = |n: u64| vec!["a"; usize::try_from(n).unwrap()].join("/");
        let longest = usize::try_from(MAX_ENTRY_NAME_BYTES).unwrap() - "assets/".len();
        for fits in [
            format!("assets/{}", "x".repeat(longest)),
            format!("assets/{}", parts(MAX_ENTRY_NAME_DEPTH - 1)),
        ] {
            // The load then fails later, on the missing UFO.
            let result = load(&package(&fits), PACKAGE_LIMITS);
            assert_refused(result, "E_PACKAGE_INVALID", "not in the package");
            assert_eq!(check_name_size(&fits), Ok(()));
        }
        for (name, needle) in [
            (format!("assets/{}", "x".repeat(longest + 1)), "length"),
            (format!("assets/{}", "a/".repeat(longest)), "length"),
            (
                format!("assets/{}", parts(MAX_ENTRY_NAME_DEPTH)),
                "folder depth",
            ),
        ] {
            let error = load(&package(&name), PACKAGE_LIMITS).unwrap_err();
            assert_eq!(error.code(), "E_LIMIT_EXCEEDED", "{needle}");
            // The message does not repeat the name.
            assert!(error.to_string().len() < 300, "{needle}");
            assert!(error.to_string().contains(needle), "{error}");
            // A save applies the same rule.
            let content = Content::Bytes(Arc::from(&b"x"[..]));
            let message = check_entries(&BTreeMap::from([(name, content)])).unwrap_err();
            assert!(message.contains(needle), "{message}");
        }
    }

    #[test]
    fn a_symlink_entry_is_refused() {
        let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file(MANIFEST, SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&good_manifest()).unwrap();
        zip.add_symlink("masters/a.ufo", "/etc", SimpleFileOptions::default())
            .unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        assert_refused(
            load(&bytes, PACKAGE_LIMITS),
            "E_PATH_OUTSIDE_PROJECT",
            "symbolic links",
        );
    }

    /// Bytes that deflate barely compresses (a linear congruential sequence).
    fn noise(len: usize) -> Vec<u8> {
        let mut state = 12_345_u32;
        (0..len)
            .map(|_| {
                state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (state >> 16) as u8
            })
            .collect()
    }

    /// Overwrites the uncompressed size of the second entry in its local header and its
    /// central directory record.
    fn understate(bytes: &mut [u8], size: u32) {
        let find = |bytes: &[u8], sig: &[u8], from: usize| {
            bytes[from..]
                .windows(4)
                .position(|w| w == sig)
                .map(|p| p + from)
                .unwrap()
        };
        let first = find(bytes, b"PK\x03\x04", 0);
        let local = find(bytes, b"PK\x03\x04", first + 4);
        let central = find(bytes, b"PK\x01\x02", 0);
        let central = find(bytes, b"PK\x01\x02", central + 4);
        bytes[local + 22..local + 26].copy_from_slice(&size.to_le_bytes());
        bytes[central + 24..central + 28].copy_from_slice(&size.to_le_bytes());
    }

    #[test]
    fn a_header_that_understates_the_size_does_not_raise_the_limit() {
        let limits = PackageLimits {
            bytes: 64 << 10,
            ..PACKAGE_LIMITS
        };
        let data = noise(100 << 10);
        let honest = archive(&[(MANIFEST, &good_manifest()), ("assets/big.bin", &data)]);
        assert_refused(load(&honest, limits), "E_LIMIT_EXCEEDED", "total");
        let mut lying = honest.clone();
        understate(&mut lying, 10);
        // The zip crate stops at the declared size and reports the rest.
        assert_refused(
            load(&lying, limits),
            "E_PACKAGE_INVALID",
            "larger than its declared",
        );
    }

    #[test]
    fn a_ratio_bomb_is_refused_on_the_bytes_read() {
        let zeros = vec![0_u8; 4 << 20];
        let bytes = archive(&[(MANIFEST, &good_manifest()), ("assets/bomb.bin", &zeros)]);
        assert_refused(
            load(&bytes, PACKAGE_LIMITS),
            "E_LIMIT_EXCEEDED",
            "compression ratio",
        );
        // A short repetitive file is below `RATIO_FREE_BYTES` and passes the ratio check
        // (the load then fails later, on the missing UFO).
        let small = archive(&[(MANIFEST, &good_manifest()), ("assets/a.bin", &[0; 4096])]);
        assert_refused(
            load(&small, PACKAGE_LIMITS),
            "E_PACKAGE_INVALID",
            "not in the package",
        );
    }

    #[test]
    fn too_many_entries_are_refused_before_any_is_read() {
        let limits = PackageLimits {
            entries: 2,
            ..PACKAGE_LIMITS
        };
        let bytes = archive(&[
            (MANIFEST, &good_manifest()),
            ("assets/a", b"1"),
            ("assets/b", b"2"),
        ]);
        assert_refused(
            load(&bytes, limits),
            "E_LIMIT_EXCEEDED",
            "number of entries",
        );
    }

    #[test]
    fn entries_outside_the_layout_and_bad_manifests_are_refused() {
        let invalid = |entries: &[(&str, &[u8])], needle: &str| {
            assert_refused(
                load(&archive(entries), PACKAGE_LIMITS),
                "E_PACKAGE_INVALID",
                needle,
            );
        };
        let good = good_manifest();
        invalid(
            &[(MANIFEST, &good), ("notes.txt", b"x")],
            "not part of a package",
        );
        invalid(&[(MANIFEST, &good), ("manifest.json/x", b"x")], "not part");
        invalid(
            &[(MANIFEST, &good), ("masters/a.ufo.tf-old/x", b"x")],
            "reserved",
        );
        invalid(
            &[(MANIFEST, &good), ("font.designspace.tf-tmp", b"x")],
            "reserved",
        );
        // Deeper down a save makes no siblings, so the name is an ordinary one.
        invalid(
            &[(MANIFEST, &good), ("masters/b.ufo/data/x.tf-tmp", b"x")],
            "not in the package",
        );
        invalid(&[("assets/a", b"x")], "manifest.json is missing");
        invalid(&[(MANIFEST, b"{")], "manifest.json");
        invalid(
            &[(MANIFEST, &manifest(0, ID, "masters/a.ufo"))],
            "formatVersion",
        );
        invalid(
            &[(MANIFEST, &manifest(1, "x", "masters/a.ufo"))],
            "projectId",
        );
        for entry in [
            "a.ufo",
            "masters/a/b.ufo",
            "masters/a.designspace",
            "../a.ufo",
        ] {
            invalid(&[(MANIFEST, &manifest(1, ID, entry))], "entry");
        }
        assert_refused(
            load(b"not a zip", PACKAGE_LIMITS),
            "E_PACKAGE_INVALID",
            "zip",
        );
    }

    #[test]
    fn the_work_folder_must_be_an_empty_folder() {
        let dir = scratch("work");
        let file = dir.0.join("p.typefaced");
        std::fs::write(&file, archive(&[(MANIFEST, &good_manifest())])).unwrap();
        let work = dir.0.join("work");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(work.join("x"), "x").unwrap();
        let error = load_package(&file, &work).unwrap_err();
        assert_eq!(error.code(), "E_IO", "{error}");
        assert!(error.to_string().contains("not empty"), "{error}");
        let error = load_package(&file, &work.join("x")).unwrap_err();
        assert!(error.to_string().contains("not a folder"), "{error}");
    }
}
