//! [`Repository`]: `tf-io`'s [`FontRepository`] (M1 Step 13). It keeps each open document's
//! session (a UFO, designspace or package session, with its path) behind a [`SessionId`],
//! so the engine never sees `tf-io` types. Packages are extracted into a folder per session
//! under the work root the caller gives; closing a session deletes it.
//!
//! It is also where saves are kept apart from the loads and saves of other programs
//! ([`crate::lock`]): every load shares its target's lock and every save holds it alone, and
//! a load puts back the original that an interrupted save left aside. A designspace is locked
//! before the UFOs it names, in loads and saves alike, so none waits for the other in a
//! circle.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::slice::from_ref;
use std::sync::{Mutex, MutexGuard, PoisonError};

use sha2::{Digest, Sha256};
use tf_model::Font;
use tf_ports::{FontRepository, Format, Loaded, PortError, Saved, SessionId};

use crate::IoError;
use crate::atomic;
use crate::designspace::{self, DesignspaceSession, load_designspace, save_designspace};
use crate::incremental;
use crate::limits::{LIMITS, MAX_FILE_BYTES, check_ufo};
use crate::lock::{LockError, SaveLock};
use crate::losses::{self, Target, losses};
use crate::package::{
    self, MAX_PACKAGE_BYTES, NewProject, PackageSession, load_package, new_package, save_package,
};
use crate::ufo::{self, UfoSession, load_ufo, save_ufo};

/// The name of the UFO in a package made from a document that has none.
const DEFAULT_UFO: &str = "font.ufo";

// Boxed: a `UfoSession` holds a whole norad font.
enum Entry {
    Ufo(PathBuf, Box<UfoSession>),
    Designspace(PathBuf, Box<DesignspaceSession>),
    Package(PathBuf, Box<PackageSession>),
}

impl Entry {
    /// The session of each UFO, with its path in the project (empty for a UFO alone).
    fn ufos(&self) -> Vec<(&str, &UfoSession)> {
        let designspace = match self {
            Self::Ufo(_, session) => return vec![("", session)],
            Self::Designspace(_, session) => &**session,
            Self::Package(_, session) => match (session.ufo(), session.designspace()) {
                (Some((_, ufo)), _) => return vec![("", ufo)],
                (None, Some(designspace)) => designspace,
                (None, None) => return Vec::new(),
            },
        };
        designspace.ufos().collect()
    }

    /// The files in layer folders that no `contents.plist` lists: a full save drops them.
    /// Paths have `/` between their parts on every system, as in the project's own files.
    fn unlisted(&self) -> BTreeSet<String> {
        let files = |(ufo, session): (&str, &UfoSession)| {
            let folder = match ufo.trim_end_matches('/') {
                "" => String::new(),
                ufo => format!("{ufo}/"),
            };
            let files = session.unlisted_files().iter();
            files
                .map(|file| format!("{folder}{file}"))
                .collect::<Vec<_>>()
        };
        self.ufos().into_iter().flat_map(files).collect()
    }
}

#[derive(Default)]
struct State {
    next: u32,
    sessions: BTreeMap<SessionId, Entry>,
}

/// Loads and saves UFO folders, designspace projects and `.typefaced` packages.
pub struct Repository {
    work_root: PathBuf,
    lock_folder: Option<PathBuf>,
    app_version: String,
    state: Mutex<State>,
}

impl Repository {
    /// A repository that extracts packages under `work_root` (created when needed; the caller
    /// deletes it when done) and writes `app_version` into new packages.
    ///
    /// `lock_folder` (created when needed, never deleted) holds the save locks: every program
    /// of a user must give the same one. Without a usable folder a load goes on unprotected
    /// and a save is refused.
    pub fn new(
        work_root: impl Into<PathBuf>,
        lock_folder: Option<PathBuf>,
        app_version: impl Into<String>,
    ) -> Self {
        Self {
            work_root: work_root.into(),
            lock_folder,
            app_version: app_version.into(),
            state: Mutex::new(State::default()),
        }
    }

    // shortcut: one lock across every load and save, so documents save one at a time; give
    // each session its own lock if parallel saves matter (desktop, M4).
    fn lock(&self) -> Result<MutexGuard<'_, State>, PortError> {
        // A panic inside a save leaves the map itself consistent: go on with it.
        Ok(self.state.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The lock for loading `targets`, or none when the lock folder cannot be used.
    fn reading(&self, path: &Path, targets: &[PathBuf]) -> Result<Option<SaveLock>, PortError> {
        match SaveLock::shared(self.lock_folder.as_deref(), targets) {
            Ok(lock) => Ok(Some(lock)),
            Err(LockError::Unavailable(_)) => Ok(None),
            Err(busy) => Err(load_failed(path, &busy)),
        }
    }

    /// The lock for loading the UFOs `ufos` of `path`, after undoing interrupted saves of them.
    fn reading_ufos(&self, path: &Path, ufos: &[PathBuf]) -> Result<Option<SaveLock>, PortError> {
        for ufo in ufos.iter().filter(|ufo| atomic::interrupted(ufo)) {
            // A running save looks the same for a moment; `restore` checks again when it is over.
            let _alone = SaveLock::exclusive(self.lock_folder.as_deref(), from_ref(ufo))
                .map_err(|e| load_failed(ufo, &e))?;
            atomic::restore(ufo).map_err(|e| port(&e))?;
        }
        self.reading(path, ufos)
    }

    /// The lock for saving `targets` as part of saving `path`.
    fn writing(&self, path: &Path, targets: &[PathBuf]) -> Result<SaveLock, PortError> {
        SaveLock::exclusive(self.lock_folder.as_deref(), targets).map_err(|e| {
            port(&IoError::SaveFailed {
                path: path.to_path_buf(),
                message: e.to_string(),
            })
        })
    }

    /// A fresh session id and its package work folder (not created yet).
    fn allocate(&self, state: &mut State) -> Result<(SessionId, PathBuf), PortError> {
        std::fs::create_dir_all(&self.work_root)
            .map_err(|e| port(&IoError::io(&self.work_root, &e)))?;
        state.next = state.next.wrapping_add(1);
        let id = SessionId(state.next);
        Ok((id, self.work_root.join(format!("package-{}", id.0))))
    }
}

fn port(error: &IoError) -> PortError {
    PortError::new(error.code(), error.to_string())
}

fn load_failed(path: &Path, error: &LockError) -> PortError {
    port(&IoError::Io {
        path: path.to_path_buf(),
        message: error.to_string(),
    })
}

fn not_open(session: SessionId) -> PortError {
    PortError::new("E_IO", format!("no open session {}", session.0))
}

/// The UFO's name inside a package: its stem with a lower-case `.ufo`, or [`DEFAULT_UFO`]
/// when that is not a plain name.
fn package_name(source: &Path) -> String {
    let name = source
        .file_stem()
        .map(|stem| format!("{}.ufo", stem.to_string_lossy()));
    name.filter(|n| crate::check_name(n).is_ok())
        .unwrap_or_else(|| DEFAULT_UFO.to_owned())
}

/// The lower-case extension of `path`.
fn extension(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// One line per model warning.
fn warnings(font: &Font) -> Vec<String> {
    font.warnings()
        .into_iter()
        .map(|warning| match warning {
            tf_model::Warning::DanglingComponent { glyph, base, .. } => {
                let name = font.glyph(glyph).map_or("?", |g| g.name.as_str());
                format!("glyph {name}: component base {base} is not in the font")
            }
            tf_model::Warning::ForbiddenCharacter { place, character } => {
                let reason = tf_model::ValueError::ForbiddenCharacter(character);
                format!("{place} {reason}; other programs may not open the file")
            }
            tf_model::Warning::UnitsPerEm { place, value } => {
                let reason = tf_model::ValueError::NotPositive;
                format!("{place} is {value} and {reason}; set it before exporting")
            }
        })
        .collect()
}

/// What the user should know about the files of a document that was just loaded from `path`.
fn load_notes(path: &Path, entry: &Entry) -> Vec<String> {
    let path = path.display();
    let mut notes: Vec<String> = entry
        .unlisted()
        .iter()
        .map(|file| {
            format!("{path}: {file} is not in its layer's contents.plist; a full save drops it")
        })
        .collect();
    for (ufo, session) in entry.ufos() {
        let ufo = if ufo.is_empty() {
            String::new()
        } else {
            format!("{ufo}, ")
        };
        let changed = session.changed_numbers().iter();
        notes.extend(changed.map(|change| format!("{path}: {ufo}{change}")));
    }
    if let Entry::Designspace(_, session) = entry {
        let pairs = session.differ_in_case().into_iter();
        notes.extend(pairs.map(|(a, b)| {
            format!(
                "{path}: {a} and {b} differ only in case; on Windows and macOS they are one \
                 folder, so the project cannot be used there; rename one of them"
            )
        }));
    }
    notes
}

/// The files that `before` lists and `after` does not, because the save in between left them
/// out.
fn dropped(before: &BTreeSet<String>, after: &BTreeSet<String>) -> Option<String> {
    let files: Vec<&String> = before.difference(after).collect();
    let count = match files.len() {
        0 => return None,
        1 => "1 file is".to_owned(),
        n => format!("{n} files are"),
    };
    Some(format!(
        "{count} not saved, because no contents.plist lists them: {}",
        losses::listed(&files)
    ))
}

fn unknown_format(path: &str) -> PortError {
    PortError::new(
        "E_IO",
        format!("{path}: unknown format; expected .ufo, .designspace or .typefaced"),
    )
}

/// Refuses what is not a file, or has more than `max` bytes, before anything reads it.
fn check_file(path: &Path, max: u64) -> Result<(), PortError> {
    let found = std::fs::metadata(path).map_err(|e| port(&IoError::io(path, &e)))?;
    if found.is_file() && found.len() <= max {
        return Ok(());
    }
    let megabytes = max >> 20;
    Err(PortError::new(
        "E_IO",
        format!(
            "{}: not a file, or larger than {megabytes} MB",
            path.display()
        ),
    ))
}

/// Adds the file or the UFO folder at `path` to `hash`, as `name`.
fn hash_all(path: &Path, name: &str, hash: &mut Sha256) -> std::io::Result<()> {
    if path.is_dir() {
        let mut names = Vec::new();
        for entry in std::fs::read_dir(path)? {
            names.push(entry?.file_name());
        }
        names.sort();
        return names.iter().try_for_each(|file| {
            let name = format!("{name}/{}", file.to_string_lossy());
            hash_all(&path.join(file), &name, hash)
        });
    }
    let mut content = Sha256::new();
    std::io::copy(&mut std::fs::File::open(path)?, &mut content)?;
    // With its length, so that no name runs into what follows it.
    hash.update((name.len() as u64).to_le_bytes());
    hash.update(name);
    hash.update(content.finalize());
    Ok(())
}

impl FontRepository for Repository {
    fn load(&self, path: &str) -> Result<Loaded, PortError> {
        let target = Path::new(path);
        let mut state = self.lock()?;
        let (id, work) = self.allocate(&mut state)?;
        let (font, entry, read_only) = match extension(target).as_str() {
            "typefaced" => {
                let _lock = self.reading(target, &[target.into()])?;
                let (font, session) = load_package(target, &work).map_err(|e| {
                    let _ = std::fs::remove_dir_all(&work);
                    port(&e)
                })?;
                let read_only = session.read_only();
                let entry = Entry::Package(target.into(), Box::new(session));
                (font, entry, read_only)
            }
            "designspace" => {
                let _lock = self.reading(target, &[target.into()])?;
                let _ufos = self.reading_ufos(target, &designspace::ufo_paths(target))?;
                let (font, session) = load_designspace(target).map_err(|e| port(&e))?;
                let entry = Entry::Designspace(target.into(), Box::new(session));
                (font, entry, false)
            }
            "ufo" => {
                let _lock = self.reading_ufos(target, &[target.into()])?;
                let (font, session) = load_ufo(target).map_err(|e| port(&e))?;
                (font, Entry::Ufo(target.into(), Box::new(session)), false)
            }
            _ => return Err(unknown_format(path)),
        };
        let mut notes = load_notes(target, &entry);
        notes.extend(warnings(&font));
        state.sessions.insert(id, entry);
        Ok(Loaded {
            font,
            warnings: notes,
            read_only,
            session: id,
        })
    }

    fn fingerprint(&self, path: &str) -> Result<String, PortError> {
        let target = Path::new(path);
        let _state = self.lock()?;
        let format = extension(target);
        let is_ufo = format == "ufo";
        // A forged proposal can name any path: nothing else on the disk is read.
        match format.as_str() {
            "ufo" => {}
            "designspace" => check_file(target, MAX_FILE_BYTES)?,
            "typefaced" => check_file(target, MAX_PACKAGE_BYTES)?,
            _ => return Err(unknown_format(path)),
        }
        let _lock = if is_ufo {
            None
        } else {
            self.reading(target, &[target.into()])?
        };
        let mut ufos = match format.as_str() {
            "ufo" => vec![target.to_path_buf()],
            "designspace" => designspace::ufo_paths(target),
            _ => Vec::new(),
        };
        // Sources can share a UFO.
        let mut seen = BTreeSet::new();
        ufos.retain(|ufo| seen.insert(ufo.clone()));
        let _ufos = self.reading_ufos(target, &ufos)?;
        let mut hash = Sha256::new();
        let mut add = |file: &Path, name: &str| {
            hash_all(file, name, &mut hash).map_err(|e| port(&IoError::io(file, &e)))
        };
        if !is_ufo {
            add(target, "")?;
        }
        for (n, ufo) in ufos.iter().enumerate() {
            // No links and no endless files.
            check_ufo(ufo, LIMITS).map_err(|e| port(&e))?;
            add(ufo, &n.to_string())?;
        }
        Ok(format!("{:x}", hash.finalize()))
    }

    fn save(&self, session: SessionId, font: &Font, force: bool) -> Result<Vec<String>, PortError> {
        let mut state = self.lock()?;
        let entry = state
            .sessions
            .get_mut(&session)
            .ok_or_else(|| not_open(session))?;
        let (Entry::Ufo(path, _) | Entry::Designspace(path, _) | Entry::Package(path, _)) = &*entry;
        let _lock = self.writing(path, from_ref(path))?;
        let before = entry.unlisted();
        let saved = match entry {
            Entry::Ufo(path, s) => save_ufo(font, s, path, force),
            Entry::Designspace(path, s) => {
                let _ufos = self.writing(path, &s.ufo_paths(path))?;
                save_designspace(font, s, path, force)
            }
            Entry::Package(path, s) => save_package(font, s, path, force),
        };
        saved.map_err(|e| port(&e))?;
        Ok(dropped(&before, &entry.unlisted()).into_iter().collect())
    }

    fn save_as(
        &self,
        session: Option<SessionId>,
        font: &Font,
        format: Format,
        path: &str,
        overwrite: bool,
    ) -> Result<Saved, PortError> {
        let target = Path::new(path);
        let expected = match format {
            Format::Ufo => "ufo",
            Format::Designspace => "designspace",
            Format::Typefaced => "typefaced",
        };
        if extension(target) != expected {
            return Err(PortError::new(
                "E_INVALID_FIELD",
                format!("{path}: a {expected} file must end in .{expected}"),
            ));
        }
        let mut state = self.lock()?;
        // Before the check below: another program may be saving there right now.
        let _lock = self.writing(target, &[target.into()])?;
        if !overwrite && std::fs::symlink_metadata(target).is_ok() {
            return Err(PortError::new(
                "E_TARGET_EXISTS",
                format!("{path} exists; set overwrite to replace it"),
            ));
        }
        let (id, work) = self.allocate(&mut state)?;
        let current = match session {
            Some(id) => Some(state.sessions.get(&id).ok_or_else(|| not_open(id))?),
            None => None,
        };
        let failed = |message: &str| PortError::new("E_SAVE_FAILED", format!("{path}: {message}"));
        let only_designspace = "only a document opened from a designspace can be saved as one";
        let before = current.map(Entry::unlisted).unwrap_or_default();
        let keeps = |designspace| Target {
            format,
            designspace,
        };
        let unknown_fields = match current {
            Some(Entry::Package(_, s)) => s.unknown_fields().clone(),
            _ => serde_json::Map::new(),
        };
        let (entry, mut warnings) = match format {
            Format::Ufo => {
                if font.sources().count() != 1 {
                    return Err(failed(
                        "a UFO holds one source; save a multi-source document as a designspace \
                         or a .typefaced package",
                    ));
                }
                // The document's only UFO, also when a designspace names it.
                let ufos = current.map(Entry::ufos).unwrap_or_default();
                let mut ufo = match ufos[..] {
                    [(_, session)] => session.clone(),
                    _ => UfoSession::default(),
                };
                save_ufo(font, &mut ufo, target, overwrite).map_err(|e| port(&e))?;
                let entry = Entry::Ufo(target.into(), Box::new(ufo));
                (entry, losses(font, keeps(false)))
            }
            Format::Designspace => {
                let mut designspace = match current {
                    Some(Entry::Designspace(_, s)) => (**s).clone(),
                    Some(Entry::Package(_, s)) => s
                        .designspace()
                        .cloned()
                        .ok_or_else(|| failed(only_designspace))?,
                    _ => return Err(failed(only_designspace)),
                };
                let _ufos = self.writing(target, &designspace.ufo_paths(target))?;
                // The masters are written next to the designspace: none may be replaced
                // without `overwrite`.
                let root = target.parent().unwrap_or(Path::new(""));
                let taken = font.designspace().and_then(|d| {
                    d.masters
                        .iter()
                        .map(|m| root.join(&m.filename))
                        .find(|ufo| std::fs::symlink_metadata(ufo).is_ok())
                });
                if let (false, Some(ufo)) = (overwrite, taken) {
                    return Err(PortError::new(
                        "E_TARGET_EXISTS",
                        format!("{} exists; set overwrite to replace it", ufo.display()),
                    ));
                }
                save_designspace(font, &mut designspace, target, overwrite)
                    .map_err(|e| port(&e))?;
                let entry = Entry::Designspace(target.into(), Box::new(designspace));
                (entry, losses(font, keeps(true)))
            }
            Format::Typefaced => {
                let project = match current {
                    Some(Entry::Ufo(source, s)) => NewProject::Ufo {
                        name: package_name(source),
                        session: Box::new((**s).clone()),
                    },
                    Some(Entry::Designspace(_, s)) => {
                        // G5: a package holds `font.designspace` and `masters/*.ufo` only.
                        let outside = font.designspace().is_some_and(|d| {
                            d.masters
                                .iter()
                                .any(|m| !m.filename.starts_with("masters/"))
                        });
                        if outside {
                            return Err(failed(
                                "a package keeps a designspace's UFOs under masters/; this                                  designspace names UFOs elsewhere",
                            ));
                        }
                        NewProject::Designspace(s.clone())
                    }
                    Some(Entry::Package(_, s)) => match (s.ufo(), s.designspace()) {
                        (Some((name, ufo)), _) => NewProject::Ufo {
                            name: name.to_owned(),
                            session: Box::new(ufo.clone()),
                        },
                        (None, Some(designspace)) => {
                            NewProject::Designspace(Box::new(designspace.clone()))
                        }
                        (None, None) => return Err(failed("the package has no project")),
                    },
                    None if font.designspace().is_some() => {
                        return Err(failed("a new designspace document cannot be packaged yet"));
                    }
                    None => NewProject::Ufo {
                        name: DEFAULT_UFO.to_owned(),
                        session: Box::default(),
                    },
                };
                let lost = losses(font, keeps(matches!(project, NewProject::Designspace(_))));
                let id_hint = font.project().id.as_deref();
                let saved = new_package(
                    project,
                    &work,
                    &self.app_version,
                    id_hint,
                    unknown_fields.clone(),
                )
                .and_then(|mut package| {
                    save_package(font, &mut package, target, overwrite).map(|()| package)
                });
                let package = saved.map_err(|e| {
                    let _ = std::fs::remove_dir_all(&work);
                    port(&e)
                })?;
                (Entry::Package(target.into(), Box::new(package)), lost)
            }
        };
        if format != Format::Typefaced {
            let kinds = ["package manifest field", "package manifest fields"];
            let fields = unknown_fields.keys().map(String::as_str);
            warnings.extend(losses::line(fields, kinds, format));
        }
        warnings.extend(dropped(&before, &entry.unlisted()));
        state.sessions.insert(id, entry);
        Ok(Saved {
            session: id,
            warnings,
        })
    }

    fn resume(&self, path: &str, saved: &Font) -> Result<SessionId, PortError> {
        let loaded = self.load(path)?;
        let target = Path::new(path);
        let same = {
            let mut state = self.lock()?;
            match state.sessions.get_mut(&loaded.session) {
                // A UFO holds one source; the document must have no other.
                Some(Entry::Ufo(_, s)) if saved.sources().count() == 1 => {
                    ufo::adopt(s, saved, saved.default_source(), target)
                }
                Some(Entry::Designspace(_, s)) => designspace::adopt(s, saved, target),
                Some(Entry::Package(_, s))
                    if loaded.font.project().files == saved.project().files =>
                {
                    package::adopt(s, saved, target)
                }
                _ => Ok(false),
            }
        };
        let error = match same {
            Ok(true) => return Ok(loaded.session),
            Ok(false) => {
                let name = target.file_name().unwrap_or_default();
                incremental::external(target, vec![name.to_string_lossy().into_owned()])
            }
            Err(error) => error,
        };
        self.close(loaded.session);
        Err(port(&error))
    }

    fn close(&self, session: SessionId) {
        let Ok(mut state) = self.lock() else {
            return;
        };
        if let Some(Entry::Package(_, package)) = state.sessions.remove(&session) {
            let _ = std::fs::remove_dir_all(package.work());
        }
    }
}
