//! Loading and saving one UFO folder: limits and path checks before norad parses
//! ([`crate::limits`]), the norad ↔ model mapping ([`crate::mapping`]), the session that
//! keeps the shadow `norad::Font` (gate G10), and the folder swap that never lets norad's
//! `save` delete the user's folder.
//!
//! Save: norad writes `<target>.tf-tmp`; then `<target>` is renamed to `<target>.tf-old`,
//! `<target>.tf-tmp` to `<target>`, and `<target>.tf-old` is deleted. Each rename is retried
//! (Windows refuses to rename a folder while another program has a handle in it); when the
//! second rename keeps failing, the first is undone and the original stays in place. A load
//! finishes an interrupted swap first.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tf_model::{Font, LayerId, Name};

use crate::IoError;
use crate::error::chain;
use crate::limits::{self, LIMITS, Limits};
use crate::mapping::{self, MappingError};

const RENAME_ATTEMPTS: u32 = 3;
const RENAME_PAUSE: Duration = Duration::from_millis(100);

/// Top-level entries norad reads and writes itself (layer folders come from
/// `layercontents.plist`); every other top-level file is kept by the session.
const NORAD_ENTRIES: &[&str] = &[
    "metainfo.plist",
    "fontinfo.plist",
    "lib.plist",
    "groups.plist",
    "kerning.plist",
    "features.fea",
    "layercontents.plist",
    "data",
    "images",
];

/// What a save needs beyond the model: the norad font of the last load or save (it holds
/// glyph file names and layer folder names, gate G10), each model layer's name in it, and the
/// unknown top-level files of the folder.
#[derive(Clone, Debug, Default)]
pub struct UfoSession {
    shadow: norad::Font,
    layer_names: BTreeMap<LayerId, Name>,
    /// Relative path → bytes, read at load so a save-as or a changed source folder cannot
    /// lose them.
    extra_files: BTreeMap<PathBuf, Arc<[u8]>>,
}

/// Loads a UFO folder: finishes an interrupted save, checks limits and paths, then lets
/// norad parse it. A UFO 1 or 2 is upgraded in memory (saving writes UFO 3).
pub fn load_ufo(path: &Path) -> Result<(Font, UfoSession), IoError> {
    load_with(path, LIMITS)
}

pub(crate) fn load_with(path: &Path, limits: Limits) -> Result<(Font, UfoSession), IoError> {
    recover(path)?;
    limits::check_ufo(path, limits)?;
    let mut shadow = norad::Font::load(path).map_err(|e| load_error(path, &e))?;
    // norad moves `public.objectLibs` onto font guidelines only while it reads
    // `fontinfo.plist`. Without one (or in a UFO 1/2) the key stays in the lib, owned by no
    // object, and norad cannot save the font. Drop it: G1(d) reports it as a loss.
    shadow.lib.remove(tf_model::OBJECT_LIBS_KEY);
    let (font, layer_names) = mapping::font_from_norad(&shadow).map_err(|e| invalid(path, e))?;
    let extra_files = read_extra_files(path, &shadow)?;
    Ok((
        font,
        UfoSession {
            shadow,
            layer_names,
            extra_files,
        },
    ))
}

/// Saves the font's default source as a UFO 3 folder at `path`, replacing what is there.
/// Starts from the session's shadow font, so existing glyphs keep their `.glif` file names;
/// use `UfoSession::default()` for a font that was not loaded from a UFO. On success the
/// session describes the saved folder; on error the session and the target are unchanged.
pub fn save_ufo(font: &Font, session: &mut UfoSession, path: &Path) -> Result<(), IoError> {
    save_with(font, session, path, &mut |from, to| {
        std::fs::rename(from, to)
    })
}

type Rename<'a> = dyn FnMut(&Path, &Path) -> std::io::Result<()> + 'a;

pub(crate) fn save_with(
    font: &Font,
    session: &mut UfoSession,
    path: &Path,
    rename: &mut Rename<'_>,
) -> Result<(), IoError> {
    let failed = |message: String| IoError::SaveFailed {
        path: path.to_path_buf(),
        message,
    };
    // The swap deletes what it replaces, so it replaces only a UFO, never another folder or
    // a file the caller pointed at by mistake.
    if path.exists() && !path.join("metainfo.plist").is_file() {
        return Err(failed("the target exists and is not a UFO folder".into()));
    }
    let mut shadow = session.shadow.clone();
    let layer_names = mapping::apply_to_norad(font, &session.layer_names, &mut shadow)
        .map_err(|e| invalid(path, e))?;
    let tmp = sibling(path, "tf-tmp")?;
    // Norad's own default options, so G1(a) can compare with a plain `norad::Font::save`.
    shadow
        .save_with_options(&tmp, &norad::WriteOptions::default())
        .map_err(|e| {
            let _ = std::fs::remove_dir_all(&tmp);
            failed(chain(&e))
        })?;
    if let Err(e) = write_extra_files(&tmp, &session.extra_files) {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(failed(e));
    }
    swap_into_place(&tmp, path, rename).map_err(failed)?;
    session.shadow = shadow;
    session.layer_names = layer_names;
    Ok(())
}

/// Moves the finished `tmp` folder to `target`. On error `target` is as it was and `tmp` is
/// gone.
fn swap_into_place(tmp: &Path, target: &Path, rename: &mut Rename<'_>) -> Result<(), String> {
    let cleanup = |message: String| {
        let _ = std::fs::remove_dir_all(tmp);
        message
    };
    if !target.exists() {
        return retry(rename, tmp, target).map_err(cleanup);
    }
    let old = sibling(target, "tf-old").map_err(|e| cleanup(e.to_string()))?;
    if old.exists() {
        // Left by an earlier save that finished its swap: `target` is the complete copy.
        std::fs::remove_dir_all(&old)
            .map_err(|e| cleanup(format!("cannot remove {}: {e}", old.display())))?;
    }
    retry(rename, target, &old).map_err(cleanup)?;
    if let Err(error) = retry(rename, tmp, target) {
        let restored = retry(rename, &old, target);
        let message = match restored {
            Ok(()) => error,
            Err(undo) => format!("{error}; the original is at {}: {undo}", old.display()),
        };
        return Err(cleanup(message));
    }
    // The save is complete. A failed delete leaves `<target>.tf-old`, which the next load or
    // save removes, so it is not an error.
    let _ = std::fs::remove_dir_all(&old);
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
            Err(_) => {
                attempt += 1;
                std::thread::sleep(RENAME_PAUSE);
            }
        }
    }
}

/// Finishes or undoes an interrupted save of `target`: with no target, `<target>.tf-old`
/// is the last complete copy and is restored; with a target, a leftover `.tf-old` is
/// deleted. A leftover `<target>.tf-tmp` (an unfinished write) is deleted.
fn recover(target: &Path) -> Result<(), IoError> {
    let old = sibling(target, "tf-old")?;
    let tmp = sibling(target, "tf-tmp")?;
    if old.is_dir() {
        if target.exists() {
            std::fs::remove_dir_all(&old).map_err(|e| IoError::io(&old, &e))?;
        } else {
            std::fs::rename(&old, target).map_err(|e| IoError::io(&old, &e))?;
        }
    }
    if tmp.is_dir() {
        std::fs::remove_dir_all(&tmp).map_err(|e| IoError::io(&tmp, &e))?;
    }
    Ok(())
}

/// `<path>.<suffix>`, next to `path`.
fn sibling(path: &Path, suffix: &str) -> Result<PathBuf, IoError> {
    let name = path.file_name().ok_or_else(|| IoError::Io {
        path: path.to_path_buf(),
        message: "the path has no folder name".into(),
    })?;
    let mut name = name.to_os_string();
    name.push(".");
    name.push(suffix);
    Ok(path.with_file_name(name))
}

/// Top-level files and folders norad does not know (not its own files, not a layer folder),
/// read into memory. The walk in `limits` has already bounded their size and refused links.
fn read_extra_files(
    root: &Path,
    shadow: &norad::Font,
) -> Result<BTreeMap<PathBuf, Arc<[u8]>>, IoError> {
    let mut out = BTreeMap::new();
    let entries = std::fs::read_dir(root).map_err(|e| IoError::io(root, &e))?;
    for entry in entries {
        let entry = entry.map_err(|e| IoError::io(root, &e))?;
        let name = entry.file_name();
        let known = name.to_str().is_some_and(|n| {
            NORAD_ENTRIES.contains(&n) || shadow.iter_layers().any(|l| l.path() == Path::new(n))
        });
        if !known {
            collect(root, &entry.path(), &mut out)?;
        }
    }
    Ok(out)
}

fn collect(
    root: &Path,
    path: &Path,
    out: &mut BTreeMap<PathBuf, Arc<[u8]>>,
) -> Result<(), IoError> {
    if path.is_dir() {
        for entry in std::fs::read_dir(path).map_err(|e| IoError::io(path, &e))? {
            let entry = entry.map_err(|e| IoError::io(path, &e))?;
            collect(root, &entry.path(), out)?;
        }
        return Ok(());
    }
    let bytes = std::fs::read(path).map_err(|e| IoError::io(path, &e))?;
    let relative = path.strip_prefix(root).unwrap_or(path).to_path_buf();
    out.insert(relative, Arc::from(bytes));
    Ok(())
}

fn write_extra_files(root: &Path, files: &BTreeMap<PathBuf, Arc<[u8]>>) -> Result<(), String> {
    for (relative, bytes) in files {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

fn invalid(path: &Path, MappingError(message): MappingError) -> IoError {
    IoError::InvalidField {
        path: path.to_path_buf(),
        message,
    }
}

/// Maps a norad load error. A `.glif` that fails to parse and holds `<!--` is the G3 case.
fn load_error(path: &Path, error: &norad::error::FontLoadError) -> IoError {
    if let norad::error::FontLoadError::Layer { source, .. } = error
        && let norad::error::LayerLoadError::Glyph { path: glif, .. } = source.as_ref()
        && std::fs::read(glif).is_ok_and(|bytes| bytes.windows(4).any(|w| w == b"<!--"))
    {
        return IoError::UnsupportedXml { path: glif.clone() };
    }
    IoError::io(path, error)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tf-io-ufo-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn folder(path: &Path, marker: &str) {
        std::fs::create_dir_all(path).unwrap();
        std::fs::write(path.join("marker"), marker).unwrap();
    }

    fn marker(path: &Path) -> String {
        std::fs::read_to_string(path.join("marker")).unwrap()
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
                Err(std::io::Error::other("held open"))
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
        let mut rename = |_: &Path, _: &Path| Err(std::io::Error::other("locked"));
        swap_into_place(&tmp, &target, &mut rename).unwrap_err();
        assert_eq!(marker(&target), "original");
        assert!(!tmp.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failed_undo_names_where_the_original_is() {
        let dir = scratch("swap-lost");
        let (tmp, target) = (dir.join("f.ufo.tf-tmp"), dir.join("f.ufo"));
        folder(&tmp, "new");
        folder(&target, "original");
        let mut first = true;
        let mut rename = |from: &Path, to: &Path| {
            if std::mem::take(&mut first) {
                std::fs::rename(from, to)
            } else {
                Err(std::io::Error::other("locked"))
            }
        };
        let error = swap_into_place(&tmp, &target, &mut rename).unwrap_err();
        assert!(error.contains("the original is at"), "{error}");
        assert_eq!(marker(&dir.join("f.ufo.tf-old")), "original");
        // The next load restores it.
        recover(&target).unwrap();
        assert_eq!(marker(&target), "original");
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
                Err(std::io::Error::other("busy"))
            } else {
                std::fs::rename(from, to)
            }
        };
        swap_into_place(&tmp, &target, &mut rename).unwrap();
        assert_eq!(marker(&target), "new");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failed_save_leaves_the_session_and_target_unchanged() {
        let dir = scratch("save-fails");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/min.ufo");
        let (font, mut session) = load_ufo(&fixture).unwrap();
        let target = dir.join("out.ufo");
        save_ufo(&font, &mut session, &target).unwrap();
        let before = session.layer_names.clone();
        let mut rename = |_: &Path, _: &Path| Err(std::io::Error::other("locked"));
        let error = save_with(&font, &mut session, &target, &mut rename).unwrap_err();
        assert_eq!(error.code(), "E_SAVE_FAILED");
        assert_eq!(session.layer_names, before);
        assert!(target.join("metainfo.plist").exists());
        assert!(!dir.join("out.ufo.tf-tmp").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn small_limits_are_applied_on_load() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/min.ufo");
        let limits = Limits {
            glyphs_per_layer: 2,
            ..LIMITS
        };
        let error = load_with(&fixture, limits).unwrap_err();
        assert_eq!(error.code(), "E_LIMIT_EXCEEDED");
    }

    #[test]
    fn a_path_without_a_folder_name_is_refused() {
        assert_eq!(sibling(Path::new("/"), "x").unwrap_err().code(), "E_IO");
    }
}
