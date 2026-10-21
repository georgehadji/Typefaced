//! Loading and saving one UFO folder: limits and path checks before norad parses
//! ([`crate::limits`]), the norad ↔ model mapping ([`crate::mapping`]), the session that
//! keeps the shadow `norad::Font` (gate G10), and the folder swap that never lets norad's
//! `save` delete the user's folder.
//!
//! Save: norad writes `<target>.tf-tmp`; then `<target>` is renamed to `<target>.tf-old`,
//! `<target>.tf-tmp` to `<target>`, and `<target>.tf-old` to `<target>.tf-done`, which is
//! deleted. Each rename is retried (Windows refuses to rename a folder while another program
//! has a handle in it); when the second rename keeps failing, the first is undone and the
//! original stays in place. A `.tf-old` is never deleted: it may be the only copy of the
//! original. A load restores it when the target is missing, and deletes leftover `.tf-tmp`
//! and `.tf-done` folders. None of these siblings, nor the target, is followed through a link.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use norad::error::FontLoadError;
use tf_model::{Font, LayerId, Name};

use crate::IoError;
use crate::error::chain;
use crate::incremental::{self, Plan, Stamps};
use crate::limits::{self, LIMITS, Limits, NORAD_ENTRIES};
use crate::mapping::{self, MappingError};

const RENAME_ATTEMPTS: u32 = 3;
const RENAME_PAUSE: Duration = Duration::from_millis(100);

/// What a save needs beyond the model: the norad font of the last load or save (it holds
/// glyph file names and layer folder names, gate G10), each model layer's name in it, and the
/// unknown top-level files of the folder.
#[derive(Clone, Default)]
pub struct UfoSession {
    shadow: norad::Font,
    layer_names: BTreeMap<LayerId, Name>,
    /// Relative path → bytes, read at load so a save-as or a changed source folder cannot
    /// lose them.
    extra_files: BTreeMap<PathBuf, Arc<[u8]>>,
    unlisted_files: Vec<String>,
    /// The model font the folder was last loaded or saved from (the whole font, for a
    /// designspace master): an incremental save diffs against it (M1 Step 12).
    saved: Option<Font>,
    /// The folder the stamps describe, and the stamp of each of its files.
    root: Option<PathBuf>,
    stamps: Stamps,
}

impl UfoSession {
    /// Entries of layer folders that `contents.plist` does not list, as `/`-separated paths
    /// relative to the UFO (`glyphs/stray.glif`). norad ignores them, so the next save drops
    /// them; the caller reports them as losses (G1(d)). Empty after a save.
    #[must_use]
    pub fn unlisted_files(&self) -> &[String] {
        &self.unlisted_files
    }
}

impl std::fmt::Debug for UfoSession {
    /// A summary: the shadow font and the kept bytes are large.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UfoSession")
            .field("layers", &self.layer_names)
            .field("glyphs", &self.shadow.glyph_count())
            .field("extra_files", &self.extra_files.keys().collect::<Vec<_>>())
            .field("unlisted_files", &self.unlisted_files.len())
            .field("root", &self.root)
            .field("stamps", &self.stamps.len())
            .finish()
    }
}

/// Loads a UFO folder: finishes an interrupted save, checks limits and paths, then lets
/// norad parse it. A UFO 1 or 2 is upgraded in memory (saving writes UFO 3).
pub fn load_ufo(path: &Path) -> Result<(Font, UfoSession), IoError> {
    load_with(path, LIMITS)
}

pub(crate) fn load_with(path: &Path, limits: Limits) -> Result<(Font, UfoSession), IoError> {
    let mut session = read_ufo(path, limits)?;
    let (font, layer_names) =
        mapping::font_from_norad(&session.shadow).map_err(|e| invalid(path, e))?;
    session.layer_names = layer_names;
    session.saved = Some(font.clone());
    Ok((font, session))
}

/// Reads a UFO folder into a session whose `layer_names` the caller fills from the mapping:
/// finishes an interrupted save, checks limits and paths, lets norad parse it.
pub(crate) fn read_ufo(path: &Path, limits: Limits) -> Result<UfoSession, IoError> {
    recover(path)?;
    let unlisted_files = limits::check_ufo(path, limits)?;
    let mut shadow = norad::Font::load(path).map_err(|e| load_error(path, &e))?;
    // norad moves `public.objectLibs` onto font guidelines only while it reads
    // `fontinfo.plist`. Without one (or in a UFO 1/2) the key stays in the lib, owned by no
    // object, and norad cannot save the font. Drop it: G1(d) reports it as a loss.
    shadow.lib.remove(tf_model::OBJECT_LIBS_KEY);
    let extra_files = read_extra_files(path, &shadow)?;
    let stamps = incremental::stamp_tree(path)?;
    Ok(UfoSession {
        shadow,
        layer_names: BTreeMap::new(),
        extra_files,
        unlisted_files,
        saved: None,
        root: Some(path.to_path_buf()),
        stamps,
    })
}

/// Records the model font a session's folder holds (a designspace load builds the font
/// after reading every UFO).
pub(crate) fn set_saved(session: &mut UfoSession, font: &Font) {
    session.saved = Some(font.clone());
}

/// The model of the norad font a session holds, as a source whose layers start at
/// `first_layer`; the session learns each layer's norad name.
pub(crate) fn source_of(
    path: &Path,
    session: &mut UfoSession,
    first_layer: u32,
) -> Result<tf_model::Source, IoError> {
    let (source, names) =
        mapping::source_from_norad(&session.shadow, first_layer).map_err(|e| invalid(path, e))?;
    session.layer_names = names;
    Ok(source)
}

/// Adds the session's glyphs to `glyphs` (one model glyph per name across sources).
pub(crate) fn glyphs_of(
    path: &Path,
    session: &UfoSession,
    glyphs: &mut BTreeMap<String, tf_model::Glyph>,
) -> Result<(), IoError> {
    mapping::glyphs_from_norad(&session.shadow, &session.layer_names, glyphs)
        .map_err(|e| invalid(path, e))
}

/// The layer of the session's UFO named `name`.
pub(crate) fn layer_named(session: &UfoSession, name: &str) -> Option<LayerId> {
    session
        .layer_names
        .iter()
        .find(|(_, n)| n.as_str() == name)
        .map(|(&id, _)| id)
}

/// The norad name of a layer of the session's UFO.
pub(crate) fn layer_name(session: &UfoSession, id: LayerId) -> Option<&Name> {
    session.layer_names.get(&id)
}

/// Saves the font's default source as a UFO 3 folder at `path`, replacing what is there.
/// Starts from the session's shadow font, so existing glyphs keep their `.glif` file names;
/// use `UfoSession::default()` for a font that was not loaded from a UFO. On success the
/// session describes the saved folder; on error the session and the target are unchanged.
///
/// Saving back to the folder the session was loaded from or last saved to is incremental
/// (M1 Step 12): nothing is written when the source did not change, only the `.glif` files
/// of changed glyph layers when nothing else changed, the whole folder otherwise. Before it
/// overwrites a file, it checks that the file is as the session last read or wrote it; a
/// file changed, added or removed by another program fails with `E_EXTERNAL_CHANGE`, unless
/// `force` is set.
///
/// It blocks (file I/O, and up to 100 ms pauses between rename attempts): async callers run it
/// on a blocking thread.
pub fn save_ufo(
    font: &Font,
    session: &mut UfoSession,
    path: &Path,
    force: bool,
) -> Result<(), IoError> {
    save_source(font, font.default_source(), session, path, force)
}

/// Saves source `source` of the font as a UFO folder at `path` (a designspace master), as
/// [`save_ufo`] does.
pub(crate) fn save_source(
    font: &Font,
    source: tf_model::SourceId,
    session: &mut UfoSession,
    path: &Path,
    force: bool,
) -> Result<(), IoError> {
    let step = prepare(font, source, session, path)?;
    if !force {
        guard(&step, session, path)?;
    }
    match step {
        Step::Nothing => {}
        Step::Glyphs(writes) => write_glyphs(session, path, writes)?,
        Step::Full { .. } => {
            return save_with(font, source, session, path, &mut |from, to| {
                std::fs::rename(from, to)
            });
        }
    }
    // A forced save takes the folder as it now is, external changes included.
    if force {
        session.stamps = incremental::stamp_tree(path)?;
    }
    session.saved = Some(font.clone());
    Ok(())
}

/// Fails with `E_EXTERNAL_CHANGE` when a file the save of `source` would overwrite changed
/// on disk; writes nothing. A designspace save runs it for every UFO before saving any.
pub(crate) fn check_source(
    font: &Font,
    source: tf_model::SourceId,
    session: &UfoSession,
    path: &Path,
) -> Result<(), IoError> {
    guard(&prepare(font, source, session, path)?, session, path)
}

/// One `.glif` an incremental save rewrites: layer name, path in the UFO, bytes, glyph.
struct GlyphWrite(Name, PathBuf, Vec<u8>, norad::Glyph);

/// What a save of one source will do.
enum Step {
    Nothing,
    Glyphs(Vec<GlyphWrite>),
    /// `in_place`: the folder is the session's own, so its stamps apply.
    Full {
        in_place: bool,
    },
}

fn prepare(
    font: &Font,
    source: tf_model::SourceId,
    session: &UfoSession,
    path: &Path,
) -> Result<Step, IoError> {
    if !same_folder(session.root.as_deref(), path) {
        return Ok(Step::Full { in_place: false });
    }
    let full = Step::Full { in_place: true };
    // A folder removed or replaced since needs a full save (and the guard reports it).
    let Some(saved) = session.saved.as_ref() else {
        return Ok(full);
    };
    if !path.join("metainfo.plist").is_file() {
        return Ok(full);
    }
    Ok(match incremental::plan(saved, font, source) {
        Plan::Nothing => Step::Nothing,
        Plan::Glyphs(glyphs) => {
            glyph_writes(font, session, path, &glyphs)?.map_or(full, Step::Glyphs)
        }
        Plan::Full => full,
    })
}

/// Whether `a` and `b` name the same folder (resolved, so `./x` and `x` match). A `b` that is
/// itself a link never matches: the full save then refuses it.
fn same_folder(a: Option<&Path>, b: &Path) -> bool {
    let Some(a) = a else {
        return false;
    };
    if std::fs::symlink_metadata(b).is_ok_and(|m| m.file_type().is_symlink()) {
        return false;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

fn guard(step: &Step, session: &UfoSession, path: &Path) -> Result<(), IoError> {
    let changed = match step {
        Step::Nothing | Step::Full { in_place: false } => return Ok(()),
        Step::Full { in_place: true } => incremental::changed_files(path, &session.stamps)?,
        Step::Glyphs(writes) => {
            let mut changed = Vec::new();
            for GlyphWrite(_, rel, ..) in writes {
                // Always hashed: these are the files about to be overwritten.
                let same = match session.stamps.get(rel) {
                    Some(stamp) => incremental::same_bytes(&path.join(rel), stamp)?,
                    None => false,
                };
                if !same {
                    changed.push(incremental::slashed(rel));
                }
            }
            changed
        }
    };
    if changed.is_empty() {
        Ok(())
    } else {
        Err(incremental::external(path, changed))
    }
}

/// The `.glif` writes for `glyphs` (existing glyph layers), with the bytes a full save
/// writes for them; `None` when a glyph has no file in the shadow font (save in full).
fn glyph_writes(
    font: &Font,
    session: &UfoSession,
    path: &Path,
    glyphs: &[(LayerId, Name)],
) -> Result<Option<Vec<GlyphWrite>>, IoError> {
    let mut writes = Vec::with_capacity(glyphs.len());
    for (layer, name) in glyphs {
        let Some(layer_name) = session.layer_names.get(layer) else {
            return Ok(None);
        };
        let Some(shadow_layer) = session.shadow.layers.get(layer_name.as_str()) else {
            return Ok(None);
        };
        let Some(file) = shadow_layer.get_path(name.as_str()) else {
            return Ok(None);
        };
        let rel = shadow_layer.path().join(file);
        let data = font
            .glyphs()
            .id_of(name.as_str())
            .and_then(|id| font.glyph(id))
            .and_then(|glyph| glyph.layers.get(layer).cloned());
        let Some(data) = data else {
            return Ok(None);
        };
        let glyph = mapping::glyph_layer_to(name, &data).map_err(|e| invalid(path, e))?;
        // The options of `save_with`, so the bytes equal a full save's.
        let bytes = glyph
            .encode_xml_with_options(&norad::WriteOptions::default())
            .map_err(|e| IoError::SaveFailed {
                path: path.to_path_buf(),
                message: format!("{}: {}", incremental::slashed(&rel), chain(&e)),
            })?;
        writes.push(GlyphWrite(layer_name.clone(), rel, bytes, glyph));
    }
    Ok(Some(writes))
}

/// Writes each `.glif` through a temporary file. After a failure part of them may be on
/// disk, so the session forgets its saved font: the next save is a full one.
fn write_glyphs(
    session: &mut UfoSession,
    path: &Path,
    writes: Vec<GlyphWrite>,
) -> Result<(), IoError> {
    for GlyphWrite(layer_name, rel, bytes, glyph) in writes {
        let file = path.join(&rel);
        let written = incremental::write_file(&file, &bytes)
            .map_err(|message| IoError::SaveFailed {
                path: path.to_path_buf(),
                message,
            })
            .and_then(|()| incremental::stamp_file(&file));
        match written {
            Ok(stamp) => {
                session.stamps.insert(rel, stamp);
            }
            Err(error) => {
                session.saved = None;
                return Err(error);
            }
        }
        if let Some(layer) = session.shadow.layers.get_mut(layer_name.as_str()) {
            layer.insert_glyph(glyph);
        }
    }
    Ok(())
}

type Rename<'a> = dyn FnMut(&Path, &Path) -> std::io::Result<()> + 'a;

pub(crate) fn save_with(
    font: &Font,
    source: tf_model::SourceId,
    session: &mut UfoSession,
    path: &Path,
    rename: &mut Rename<'_>,
) -> Result<(), IoError> {
    let failed = |message: String| IoError::SaveFailed {
        path: path.to_path_buf(),
        message,
    };
    // The swap moves away what it replaces, so it replaces only a real UFO folder, never a
    // link, another folder or a file the caller pointed at by mistake.
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(failed(
                "the target is a link; save to its target instead".into(),
            ));
        }
        Ok(meta) if !meta.is_dir() || !path.join("metainfo.plist").is_file() => {
            return Err(failed("the target exists and is not a UFO folder".into()));
        }
        _ => {}
    }
    let tmp = sibling(path, "tf-tmp")?;
    let old = sibling(path, "tf-old")?;
    for side in [&tmp, &old] {
        if std::fs::symlink_metadata(side).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(failed(format!("{} is a link; remove it", side.display())));
        }
    }
    if old.exists() {
        return Err(failed(format!(
            "{} is left from an interrupted save and may hold the only copy of the original; \
             move it away first",
            old.display()
        )));
    }
    // ponytail: a save deep-copies the shadow font (norad glyphs are not shared) and rebuilds
    // every glyph; Step 12's incremental save writes only what changed.
    let mut shadow = session.shadow.clone();
    let layer_names = mapping::apply_to_norad(font, source, &session.layer_names, &mut shadow)
        .map_err(|e| invalid(path, e))?;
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
    session.unlisted_files.clear();
    session.stamps = incremental::stamp_tree(path)?;
    session.root = Some(path.to_path_buf());
    session.saved = Some(font.clone());
    Ok(())
}

/// Moves the finished `tmp` folder to `target`. On error `target` is as it was; `tmp` is
/// deleted, unless the original could not be put back (then both are kept and named).
fn swap_into_place(tmp: &Path, target: &Path, rename: &mut Rename<'_>) -> Result<(), String> {
    let cleanup = |message: String| {
        let _ = std::fs::remove_dir_all(tmp);
        message
    };
    if !target.exists() {
        return retry(rename, tmp, target).map_err(cleanup);
    }
    let old = sibling(target, "tf-old").map_err(|e| cleanup(e.to_string()))?;
    let done = sibling(target, "tf-done").map_err(|e| cleanup(e.to_string()))?;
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
    // The save is complete; `.tf-done` marks the old copy as replaced, so a crash before the
    // delete leaves a folder the next load may remove.
    if retry(rename, &old, &done).is_ok() {
        let _ = std::fs::remove_dir_all(&done);
    } else {
        let _ = std::fs::remove_dir_all(&old);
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
            Err(_) => {
                attempt += 1;
                std::thread::sleep(RENAME_PAUSE);
            }
        }
    }
}

/// A real folder (not a link) at `path`.
fn real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
}

/// Finishes or undoes an interrupted save of `target`, never through a link: with no target,
/// a `<target>.tf-old` UFO is the last complete copy and is restored. Leftover `.tf-tmp`
/// (an unfinished write) and `.tf-done` (a replaced copy) folders are deleted. A `.tf-old`
/// next to an existing target is left alone; the next save refuses until it is moved away.
fn recover(target: &Path) -> Result<(), IoError> {
    let old = sibling(target, "tf-old")?;
    if real_dir(&old)
        && std::fs::symlink_metadata(target).is_err()
        && old.join("metainfo.plist").is_file()
    {
        std::fs::rename(&old, target).map_err(|e| IoError::io(&old, &e))?;
    }
    for leftover in [sibling(target, "tf-tmp")?, sibling(target, "tf-done")?] {
        if real_dir(&leftover) {
            std::fs::remove_dir_all(&leftover).map_err(|e| IoError::io(&leftover, &e))?;
        }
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
/// read into memory. `limits` has already bounded their size, count and depth, refused links
/// and refused names that differ from norad's only in case.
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
            NORAD_ENTRIES.iter().any(|k| k.eq_ignore_ascii_case(n))
                || shadow
                    .iter_layers()
                    .any(|l| l.path().to_str().is_some_and(|p| p.eq_ignore_ascii_case(n)))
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
    let relative = path.strip_prefix(root).map_err(|_| IoError::Io {
        path: path.to_path_buf(),
        message: "not inside the UFO folder".into(),
    })?;
    out.insert(relative.to_path_buf(), Arc::from(bytes));
    Ok(())
}

/// Writes the kept files into the new folder. A path norad already wrote (a kept folder
/// named like a layer folder the model added) fails the save rather than overwrite it.
fn write_extra_files(root: &Path, files: &BTreeMap<PathBuf, Arc<[u8]>>) -> Result<(), String> {
    for (relative, bytes) in files {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| format!("cannot keep the unknown file {}: {e}", relative.display()))?;
        file.write_all(bytes)
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

fn invalid(path: &Path, MappingError(message): MappingError) -> IoError {
    IoError::InvalidField {
        path: path.to_path_buf(),
        message,
    }
}

/// Maps a norad load error. A `.glif` that fails to parse and holds `<!--` after the start of
/// `<glyph` is the G3 case (norad accepts comments before `<glyph>`); a folder or
/// `features.fea` norad cannot read is `E_IO`; anything else is `E_UFO_MALFORMED`.
fn load_error(path: &Path, error: &FontLoadError) -> IoError {
    if let FontLoadError::Layer { source, .. } = error
        && let norad::error::LayerLoadError::Glyph { path: glif, .. } = source.as_ref()
        && std::fs::read(glif).is_ok_and(|bytes| comment_inside_glyph(&bytes))
    {
        return IoError::UnsupportedXml { path: glif.clone() };
    }
    match error {
        FontLoadError::AccessUfoDir(_) | FontLoadError::FeatureFile(_) => IoError::io(path, error),
        _ => IoError::Malformed {
            path: path.to_path_buf(),
            message: chain(error),
        },
    }
}

fn comment_inside_glyph(bytes: &[u8]) -> bool {
    let find = |needle: &[u8], from: usize| {
        bytes
            .get(from..)
            .and_then(|rest| rest.windows(needle.len()).position(|w| w == needle))
            .map(|i| i + from)
    };
    find(b"<glyph", 0).is_some_and(|start| find(b"<!--", start).is_some())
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

    /// A folder with a `marker` file (and a `metainfo.plist`, so recovery treats it as a UFO).
    fn folder(path: &Path, marker: &str) {
        std::fs::create_dir_all(path).unwrap();
        std::fs::write(path.join("marker"), marker).unwrap();
        std::fs::write(path.join("metainfo.plist"), "").unwrap();
    }

    fn marker(path: &Path) -> String {
        std::fs::read_to_string(path.join("marker")).unwrap()
    }

    fn fixture() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/min.ufo")
    }

    /// Every file under `root`: relative path → bytes.
    fn snapshot(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut out = BTreeMap::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    let bytes = std::fs::read(&path).unwrap();
                    out.insert(path.strip_prefix(root).unwrap().to_path_buf(), bytes);
                }
            }
        }
        out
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
    fn a_failed_undo_keeps_both_copies_and_the_next_load_restores_the_original() {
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
        assert_eq!(marker(&tmp), "new");
        recover(&target).unwrap();
        assert_eq!(marker(&target), "original");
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
        for suffix in ["tf-tmp", "tf-old", "tf-done"] {
            assert!(!dir.join(format!("f.ufo.{suffix}")).exists(), "{suffix}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn recovery_removes_tmp_and_done_but_never_an_old_copy_next_to_a_target() {
        let dir = scratch("recover");
        let target = dir.join("f.ufo");
        folder(&target, "current");
        folder(&dir.join("f.ufo.tf-old"), "maybe the only original");
        folder(&dir.join("f.ufo.tf-tmp"), "partial");
        folder(&dir.join("f.ufo.tf-done"), "replaced");
        recover(&target).unwrap();
        assert_eq!(marker(&target), "current");
        assert_eq!(marker(&dir.join("f.ufo.tf-old")), "maybe the only original");
        assert!(!dir.join("f.ufo.tf-tmp").exists());
        assert!(!dir.join("f.ufo.tf-done").exists());
        // A `.tf-old` that is not a UFO is not restored.
        std::fs::remove_dir_all(&target).unwrap();
        std::fs::remove_file(dir.join("f.ufo.tf-old/metainfo.plist")).unwrap();
        recover(&target).unwrap();
        assert!(!target.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_save_refuses_while_an_old_copy_exists() {
        let dir = scratch("save-old");
        let (font, mut session) = load_ufo(&fixture()).unwrap();
        let target = dir.join("out.ufo");
        save_ufo(&font, &mut session, &target, false).unwrap();
        folder(&dir.join("out.ufo.tf-old"), "original");
        // Without a root the save is a full one (an unchanged in-place save writes nothing).
        session.root = None;
        let error = save_ufo(&font, &mut session, &target, false).unwrap_err();
        assert_eq!(error.code(), "E_SAVE_FAILED");
        assert!(error.to_string().contains("move it away"), "{error}");
        assert_eq!(marker(&dir.join("out.ufo.tf-old")), "original");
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
        let (mut font, mut session) = load_ufo(&fixture()).unwrap();
        let target = dir.join("out.ufo");
        save_ufo(&font, &mut session, &target, false).unwrap();
        let (before_files, before_shadow) = (snapshot(&target), session.shadow.clone());
        // An edit that the failed save must not leave anywhere.
        let id = font.glyphs().id_of("A").unwrap();
        let mut glyph = (**font.glyph(id).unwrap()).clone();
        Arc::make_mut(glyph.layers.get_mut(&font.default_layer()).unwrap()).width = 1.0;
        font.replace_glyph(id, Arc::new(glyph)).unwrap();
        let mut rename = |_: &Path, _: &Path| Err(std::io::Error::other("locked"));
        let error = save_with(
            &font,
            font.default_source(),
            &mut session,
            &target,
            &mut rename,
        )
        .unwrap_err();
        assert_eq!(error.code(), "E_SAVE_FAILED");
        assert!(session.shadow == before_shadow);
        assert_eq!(snapshot(&target), before_files);
        assert!(!dir.join("out.ufo.tf-tmp").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn small_limits_are_applied_on_load() {
        let limits = Limits {
            glyphs_per_layer: 2,
            ..LIMITS
        };
        let error = load_with(&fixture(), limits).unwrap_err();
        assert_eq!(error.code(), "E_LIMIT_EXCEEDED");
    }

    #[test]
    fn only_a_comment_inside_glyph_is_the_g3_case() {
        assert!(comment_inside_glyph(
            b"<glyph name=\"a\"><!-- x --></glyph>"
        ));
        assert!(!comment_inside_glyph(b"<!-- before --><glyph name=\"a\">"));
        assert!(!comment_inside_glyph(b"no glyph here <!--"));
    }

    #[test]
    fn the_session_debug_is_a_summary() {
        let (_, session) = load_ufo(&fixture()).unwrap();
        let text = format!("{session:?}");
        assert!(text.contains("glyphs: 6"), "{text}");
        assert!(text.len() < 300, "{text}");
    }

    #[test]
    fn a_path_without_a_folder_name_is_refused() {
        assert_eq!(sibling(Path::new("/"), "x").unwrap_err().code(), "E_IO");
    }
}
