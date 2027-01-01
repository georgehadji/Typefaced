//! Loading and saving one UFO folder: limits and path checks before norad parses
//! ([`crate::limits`]), the norad ↔ model mapping ([`crate::mapping`]) and the session that
//! keeps the shadow `norad::Font` (gate G10).
//!
//! A load only reads. A save writes through [`crate::atomic`]: norad's `save` never gets the
//! user's folder (it would delete it first), but a new folder next to it that then takes its
//! place. It writes nothing that a load refuses: the new folder passes the load's own checks
//! first. Neither the target nor a `.tf-old` copy next to it is followed through a link, and
//! a `.tf-old` next to a target blocks the save: it may be the only copy of the original.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use norad::error::FontLoadError;
use tf_model::{Font, LayerId, Name};

use crate::IoError;
use crate::atomic::{self, Disk};
use crate::error::chain;
use crate::incremental::{self, Plan, Stamps};
use crate::limits::{self, LIMITS, Limits, NORAD_ENTRIES};
use crate::mapping::{self, MappingError};
use crate::names;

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
    /// What the load changed because no save can write it.
    changed_numbers: Vec<String>,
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

    /// The numbers the load read as another one, because norad cannot write them: one line
    /// each. Empty after a save.
    pub(crate) fn changed_numbers(&self) -> &[String] {
        &self.changed_numbers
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

/// Loads a UFO folder: checks limits and paths, then lets norad parse it. A UFO 1 or 2 is
/// upgraded in memory (saving writes UFO 3).
///
/// It changes nothing on disk and takes no lock: programs load through
/// [`Repository`](crate::Repository), which waits for a running save and puts back the
/// original an interrupted one left aside.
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
/// checks limits and paths, lets norad parse it.
pub(crate) fn read_ufo(path: &Path, limits: Limits) -> Result<UfoSession, IoError> {
    if atomic::interrupted(path) {
        return Err(IoError::Io {
            path: path.to_path_buf(),
            message: format!(
                "missing after an interrupted save; the original is at {}",
                atomic::old_copy(path)?.display()
            ),
        });
    }
    let unlisted_files = limits::check_ufo(path, limits)?;
    let mut shadow = norad::Font::load(path).map_err(|e| load_error(path, &e))?;
    // norad moves `public.objectLibs` onto font guidelines only while it reads
    // `fontinfo.plist`. Without one (or in a UFO 1/2) the key stays in the lib, owned by no
    // object, and norad cannot save the font. Drop it: G1(d) reports it as a loss.
    shadow.lib.remove(tf_model::OBJECT_LIBS_KEY);
    // norad writes line feeds: the document has them from the start, so that it is the same
    // before and after a save.
    if let Cow::Owned(features) = tf_model::line_feeds(&shadow.features) {
        shadow.features = features;
    }
    let info = path.join("fontinfo.plist");
    let info = plist::Value::from_file(info).ok();
    let info = info.as_ref().and_then(plist::Value::as_dictionary);
    let changed_numbers = mapping::fit_numbers(&mut shadow, info).map_err(|e| invalid(path, e))?;
    let extra_files = read_extra_files(path, &shadow)?;
    let stamps = incremental::stamp_tree(path)?;
    Ok(UfoSession {
        shadow,
        layer_names: BTreeMap::new(),
        extra_files,
        unlisted_files,
        changed_numbers,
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

/// Makes a session that was just loaded the session of `font`, whose IDs may differ from the
/// load's. False, and the session is unchanged, when source `source` of the font is not what
/// the folder holds.
pub(crate) fn adopt(
    session: &mut UfoSession,
    font: &Font,
    source: tf_model::SourceId,
    path: &Path,
) -> Result<bool, IoError> {
    let layers = font.source(source).map_or(&[][..], |s| &s.layers);
    let names = layers
        .iter()
        .filter(|layer| session.shadow.layers.get(&layer.name).is_some())
        .map(|layer| (layer.id, layer.name.clone()))
        .collect();
    let mut shadow = session.shadow.clone();
    let names =
        mapping::apply_to_norad(font, source, &names, &mut shadow).map_err(|e| invalid(path, e))?;
    if shadow != session.shadow {
        return Ok(false);
    }
    session.layer_names = names;
    session.saved = Some(font.clone());
    Ok(true)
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
/// It takes no lock: programs save through [`Repository`](crate::Repository), which keeps
/// other programs on this computer out meanwhile. It blocks (file I/O, and up to 100 ms
/// pauses between rename attempts): async callers run it on a blocking thread.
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
            return save_with(font, source, session, path, &mut atomic::disk);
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
        // shortcut: the size of the whole UFO is checked by full saves only.
        limits::check_glif(&path.join(&rel), &bytes, LIMITS).map_err(|e| IoError::SaveFailed {
            path: path.to_path_buf(),
            message: cannot_reopen(&e, path, path),
        })?;
        writes.push(GlyphWrite(layer_name.clone(), rel, bytes, glyph));
    }
    Ok(Some(writes))
}

/// Writes every new `.glif` next to its target and syncs it, then renames them all into
/// place. An error before the first rename changes nothing. After one in between, part of
/// them is replaced, so the session forgets its saved font: the next save is a full one.
fn write_glyphs(
    session: &mut UfoSession,
    path: &Path,
    writes: Vec<GlyphWrite>,
) -> Result<(), IoError> {
    let failed = |message: String| IoError::SaveFailed {
        path: path.to_path_buf(),
        message,
    };
    let folders: BTreeSet<PathBuf> = writes
        .iter()
        .filter_map(|GlyphWrite(_, rel, ..)| Some(path.join(rel.parent()?)))
        .collect();
    for folder in &folders {
        atomic::remove_leftovers_in(folder, None, SystemTime::now());
    }
    let mut ready = Vec::with_capacity(writes.len());
    for write in writes {
        let GlyphWrite(_, rel, bytes, _) = &write;
        let file = atomic::stage_file(&path.join(rel), bytes).map_err(failed)?;
        ready.push((file, write));
    }
    for (file, GlyphWrite(layer_name, rel, _, glyph)) in ready {
        let written = file
            .commit()
            .map_err(failed)
            .and_then(|()| incremental::stamp_file(&path.join(&rel)));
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
    for folder in &folders {
        // The files already hold the new bytes, so this is no reason to report a failed save.
        let _ = atomic::sync_folder(folder);
    }
    Ok(())
}

pub(crate) fn save_with(
    font: &Font,
    source: tf_model::SourceId,
    session: &mut UfoSession,
    path: &Path,
    disk: &mut Disk<'_>,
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
    let old = atomic::old_copy(path)?;
    if std::fs::symlink_metadata(&old).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(failed(format!("{} is a link; remove it", old.display())));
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
    if let Some(source) = font.source(source) {
        names::check_new_files(font, source, &session.layer_names, &shadow).map_err(failed)?;
    }
    let layer_names = mapping::apply_to_norad(font, source, &session.layer_names, &mut shadow)
        .map_err(|e| invalid(path, e))?;
    atomic::remove_leftovers(path, SystemTime::now());
    let tmp = atomic::unique_sibling(path, "tf-tmp")?;
    // Norad's own default options, so G1(a) can compare with a plain `norad::Font::save`.
    shadow
        .save_with_options(&tmp, &norad::WriteOptions::default())
        .map_err(|e| {
            let _ = std::fs::remove_dir_all(&tmp);
            failed(chain(&e))
        })?;
    let complete = write_extra_files(&tmp, &session.extra_files).and_then(|()| {
        let checked = limits::check_ufo(&tmp, LIMITS);
        checked
            .map(|_| ())
            .map_err(|e| cannot_reopen(&e, &tmp, path))
    });
    if let Err(e) = complete {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(failed(e));
    }
    atomic::commit_dir(&tmp, path, disk).map_err(failed)?;
    session.shadow = shadow;
    session.layer_names = layer_names;
    session.unlisted_files.clear();
    session.changed_numbers.clear();
    session.stamps = incremental::stamp_tree(path)?;
    session.root = Some(path.to_path_buf());
    session.saved = Some(font.clone());
    Ok(())
}

/// Why a load would refuse `tmp`, a finished file or folder, in terms of the `path` it was written for.
pub(crate) fn cannot_reopen(error: &IoError, tmp: &Path, path: &Path) -> String {
    let reason = error.to_string();
    let reason = reason.replace(&*tmp.to_string_lossy(), &path.to_string_lossy());
    format!("the saved font could not be opened again: {reason}")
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
        // norad names the file relative to the UFO.
        && let glif = path.join(glif)
        && std::fs::read(&glif).is_ok_and(|bytes| comment_inside_glyph(&bytes))
    {
        return IoError::UnsupportedXml { path: glif };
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
    use crate::atomic::DiskOp;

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
        let error = save_with(
            &font,
            font.default_source(),
            &mut session,
            &target,
            &mut |op| match op {
                DiskOp::Rename(..) => Err(std::io::Error::other("locked")),
                other => atomic::disk(other),
            },
        )
        .unwrap_err();
        assert_eq!(error.code(), "E_SAVE_FAILED");
        assert!(session.shadow == before_shadow);
        assert_eq!(snapshot(&target), before_files);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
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
}
