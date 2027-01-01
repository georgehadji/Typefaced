//! Loading and saving a designspace project: the `.designspace` file and every UFO it names,
//! as one model [`Font`] (implementation plan §5.17, ADR-0005; M1 Step 10).
//!
//! Load: the file is read (16 MiB and XML nesting limits) and parsed by norad. Every `<source>` `filename`
//! is checked before anything is opened: a plain relative path ([`check_relative_path`]: no
//! root, drive, UNC prefix or `..`) whose folders are not links, so it stays inside the
//! project folder. Each UFO loads once ([`crate::ufo`]'s checks), even when several masters
//! name it (sparse masters with a `layer`), and becomes one model source; its layer IDs follow
//! the previous source's. Glyphs merge by name across sources. The default source is the UFO
//! of the master at the default location (axis defaults mapped to design space; a master
//! without a `layer` first), or the first master's UFO if none is there.
//!
//! Save: each UFO as [`save_ufo`](crate::save_ufo) saves one, with its own session. The
//! designspace file keeps the bytes it was loaded with (M1 deviation 19): norad drops elements
//! the corpus uses (source `info`/`lib`/`groups`/`features` copy flags, glyph and kerning
//! mutes, instance flags, `<variable-fonts>`, comments), and no M1 command edits a
//! designspace. Only a designspace that changed is written by norad. The file goes to a
//! temporary sibling, is synced, then renamed over the target, and is not written at all when
//! the target already holds the same bytes. A changed source set is refused: no M1 command
//! adds or removes a source.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use norad::designspace::DesignSpaceDocument;
use tf_model::{Designspace, Font, Glyph, Master, SourceId};

use crate::IoError;
use crate::atomic;
use crate::error::chain;
use crate::incremental::{self, Stamp};
use crate::limits::{LIMITS, MAX_FILE_BYTES, check_relative_path, check_xml};

/// The most `<source>` elements a designspace may have. Each UFO has its own limits, so this
/// bounds the whole project (well above the 3 to 20 masters of real families).
pub const MAX_SOURCES: u64 = 1_000;
use crate::mapping::{self, MappingError};
use crate::ufo::{self, UfoSession};

/// What a save needs beyond the model: the designspace file's bytes and the designspace they
/// hold, and each source's UFO path (the `filename` of its first master) and session.
#[derive(Clone, Debug)]
pub struct DesignspaceSession {
    bytes: Vec<u8>,
    designspace: Designspace,
    sources: BTreeMap<SourceId, (String, UfoSession)>,
    /// The designspace file last read or written, and its stamp (M1 Step 12).
    stamp: (PathBuf, Stamp),
}

impl DesignspaceSession {
    /// The UFO of a source: its path relative to the designspace folder (`/`-separated, as
    /// the file names it) and its session.
    #[must_use]
    pub fn ufo(&self, source: SourceId) -> Option<(&str, &UfoSession)> {
        self.sources
            .get(&source)
            .map(|(filename, session)| (filename.as_str(), session))
    }

    /// The UFO folders a save to the designspace file `path` writes.
    pub(crate) fn ufo_paths(&self, path: &Path) -> Vec<PathBuf> {
        let root = path.parent().unwrap_or(Path::new(""));
        self.sources
            .values()
            .filter_map(|(filename, _)| Some(root.join(check_relative_path(filename).ok()?)))
            .collect()
    }
}

/// As [`ufo::adopt`], for a designspace and its UFOs. False when any of them holds something
/// else than `font`; the session must then be dropped.
pub(crate) fn adopt(
    session: &mut DesignspaceSession,
    font: &Font,
    path: &Path,
) -> Result<bool, IoError> {
    let loaded = to_norad(&session.designspace, session, path)?;
    if !font
        .sources()
        .map(|(id, _)| id)
        .eq(session.sources.keys().copied())
    {
        return Ok(false);
    }
    for (&source, (_, ufo)) in &mut session.sources {
        if !ufo::adopt(ufo, font, source, path)? {
            return Ok(false);
        }
    }
    let Some(designspace) = font.designspace() else {
        return Ok(false);
    };
    if to_norad(designspace, session, path)? != loaded {
        return Ok(false);
    }
    session.designspace = (**designspace).clone();
    Ok(true)
}

/// The UFO folders a load of the designspace file `path` reads; none when the file is one
/// [`load_designspace`] refuses (it then says why).
pub(crate) fn ufo_paths(path: &Path) -> Vec<PathBuf> {
    let root = path.parent().unwrap_or(Path::new(""));
    let named = || {
        read_limited(path).ok()?;
        let doc = DesignSpaceDocument::load(path).ok()?;
        if u64::try_from(doc.sources.len()).ok()? > MAX_SOURCES {
            return None;
        }
        doc.sources
            .iter()
            .map(|master| {
                let relative = check_relative_path(&master.filename).ok()?;
                check_no_links(path, root, &relative).ok()?;
                Some(root.join(relative))
            })
            .collect()
    };
    named().unwrap_or_default()
}

/// Loads a designspace and every UFO it names. Like [`load_ufo`](crate::load_ufo), it changes
/// nothing on disk and takes no lock.
pub fn load_designspace(path: &Path) -> Result<(Font, DesignspaceSession), IoError> {
    let bytes = read_limited(path)?;
    let doc = DesignSpaceDocument::load(path).map_err(|e| IoError::Malformed {
        path: path.to_path_buf(),
        message: chain(&e),
    })?;
    if doc.sources.is_empty() {
        return Err(IoError::Malformed {
            path: path.to_path_buf(),
            message: "the designspace has no sources".into(),
        });
    }
    let count = u64::try_from(doc.sources.len()).unwrap_or(u64::MAX);
    if count > MAX_SOURCES {
        return Err(IoError::LimitExceeded {
            path: path.to_path_buf(),
            what: "the number of sources",
            actual: count,
            limit: MAX_SOURCES,
        });
    }
    let root = path.parent().unwrap_or(Path::new(""));

    // One entry per UFO, in the order masters first name them. Windows paths ignore case, so
    // two spellings of one folder are one UFO.
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    let mut file_of_master = Vec::with_capacity(doc.sources.len());
    for master in &doc.sources {
        let relative = check_relative_path(&master.filename).map_err(|reason| {
            IoError::PathOutsideProject {
                path: path.to_path_buf(),
                reason: format!("source filename {:?}: {reason}", master.filename),
            }
        })?;
        check_no_links(path, root, &relative)?;
        let key = master.filename.to_lowercase();
        let index = match files.iter().position(|(f, _)| f.to_lowercase() == key) {
            Some(index) => index,
            None => {
                files.push((master.filename.clone(), relative));
                files.len() - 1
            }
        };
        file_of_master.push(index);
    }
    let default_file = file_of_master
        .get(default_master(&doc))
        .copied()
        .unwrap_or(0);

    let mut sources = BTreeMap::new();
    let mut model_sources = BTreeMap::new();
    let mut glyphs: BTreeMap<String, Glyph> = BTreeMap::new();
    let mut next_layer = 0u32;
    for (index, (filename, relative)) in files.into_iter().enumerate() {
        let id = source_id(path, index)?;
        let ufo_path = root.join(&relative);
        let mut session = ufo::read_ufo(&ufo_path, LIMITS)?;
        let source = ufo::source_of(&ufo_path, &mut session, next_layer)?;
        next_layer = u32::try_from(source.layers.len())
            .ok()
            .and_then(|n| next_layer.checked_add(n))
            .ok_or_else(|| too_many(path))?;
        ufo::glyphs_of(&ufo_path, &session, &mut glyphs)?;
        model_sources.insert(id, source);
        sources.insert(id, (filename, session));
    }

    let invalid = |e: tf_model::ModelError| IoError::InvalidField {
        path: path.to_path_buf(),
        message: e.to_string(),
    };
    let default_id = source_id(path, default_file)?;
    let default_source = model_sources
        .remove(&default_id)
        .ok_or_else(|| inconsistent(path))?;
    let mut font = Font::new(default_id, default_source).map_err(invalid)?;
    for (id, source) in model_sources {
        font.add_source(id, source).map_err(invalid)?;
    }
    mapping::insert_glyphs(&mut font, glyphs).map_err(|e| mapping_error(path, e))?;

    let mut masters = Vec::with_capacity(doc.sources.len());
    for (master, &file) in doc.sources.iter().zip(&file_of_master) {
        let id = source_id(path, file)?;
        let layer = match (&master.layer, sources.get(&id)) {
            (None, _) => None,
            (Some(name), Some((_, session))) => Some(ufo::layer_named(session, name).ok_or_else(
                || IoError::InvalidField {
                    path: path.to_path_buf(),
                    message: format!(
                        "source {:?} names layer {name:?}, which {} does not have",
                        master.name.as_deref().unwrap_or(""),
                        master.filename
                    ),
                },
            )?),
            (Some(_), None) => return Err(inconsistent(path)),
        };
        masters.push(Master {
            name: master.name.clone(),
            familyname: master.familyname.clone(),
            stylename: master.stylename.clone(),
            filename: master.filename.clone(),
            source: id,
            layer,
            location: master
                .location
                .iter()
                .map(mapping::dimension_from)
                .collect(),
        });
    }
    let designspace =
        mapping::designspace_from_norad(&doc, masters).map_err(|e| mapping_error(path, e))?;
    font.set_designspace(Some(designspace.clone()))
        .map_err(invalid)?;
    for (_, session) in sources.values_mut() {
        ufo::set_saved(session, &font);
    }
    let stamp = (path.to_path_buf(), incremental::stamp_file(path)?);
    Ok((
        font,
        DesignspaceSession {
            bytes,
            designspace,
            sources,
            stamp,
        },
    ))
}

/// Saves the font as a designspace at `path` and its UFOs next to it, each at its
/// `filename`. On error the designspace file is unchanged; UFOs saved before the error stay
/// saved (each is replaced as a whole, never half-written).
///
/// It takes no lock (see [`save_ufo`](crate::save_ufo)) and blocks (file I/O): async callers
/// run it on a blocking thread.
pub fn save_designspace(
    font: &Font,
    session: &mut DesignspaceSession,
    path: &Path,
    force: bool,
) -> Result<(), IoError> {
    let failed = |message: String| IoError::SaveFailed {
        path: path.to_path_buf(),
        message,
    };
    let Some(designspace) = font.designspace() else {
        return Err(failed("the font has no designspace".into()));
    };
    let model_ids: Vec<SourceId> = font.sources().map(|(id, _)| id).collect();
    let session_ids: Vec<SourceId> = session.sources.keys().copied().collect();
    if model_ids != session_ids {
        return Err(failed(
            "the sources changed since the designspace was loaded; M1 cannot save new or \
             removed sources"
                .into(),
        ));
    }
    // Each UFO is saved at its loaded `filename`, so a master may not point elsewhere.
    for master in &designspace.masters {
        let loaded = session.sources.get(&master.source).map(|(f, _)| f);
        if loaded.is_none_or(|f| f.to_lowercase() != master.filename.to_lowercase()) {
            return Err(failed(format!(
                "master {:?} names {:?}, but its UFO was loaded from {:?}; M1 cannot move a UFO",
                master.name.as_deref().unwrap_or(""),
                master.filename,
                loaded.map_or("", String::as_str)
            )));
        }
    }
    let bytes = if **designspace == session.designspace {
        session.bytes.clone()
    } else {
        changed_bytes(designspace, session, path)?
    };

    // Checked before any UFO is saved, so an external change refuses the save before it
    // writes anything.
    let write = std::fs::read(path).ok().as_deref() != Some(bytes.as_slice());
    if write
        && !force
        && session.stamp.0 == path
        && !incremental::same_bytes(path, &session.stamp.1)?
    {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        return Err(incremental::external(path, name.into_iter().collect()));
    }
    let root = path.parent().unwrap_or(Path::new(""));
    if !force {
        for (&id, (filename, ufo_session)) in &session.sources {
            let relative = check_relative_path(filename)
                .map_err(|reason| failed(format!("source filename {filename:?}: {reason}")))?;
            ufo::check_source(font, id, ufo_session, &root.join(relative))?;
        }
    }
    for (&id, (filename, ufo_session)) in &mut session.sources {
        let relative = check_relative_path(filename)
            .map_err(|reason| failed(format!("source filename {filename:?}: {reason}")))?;
        // A save-as target may hold a planted link; never write through one.
        check_no_links(path, root, &relative)?;
        let target = root.join(relative);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| failed(chain(&e)))?;
        }
        ufo::save_source(font, id, ufo_session, &target, force)?;
    }
    if write {
        atomic::remove_leftovers(path, SystemTime::now());
        atomic::write_file(path, &bytes).map_err(failed)?;
    }
    session.stamp = (path.to_path_buf(), incremental::stamp_file(path)?);
    session.bytes = bytes;
    session.designspace = (**designspace).clone();
    Ok(())
}

/// The bytes norad writes for a designspace that changed (lossy: see the module docs).
fn changed_bytes(
    designspace: &Designspace,
    session: &DesignspaceSession,
    path: &Path,
) -> Result<Vec<u8>, IoError> {
    let doc = to_norad(designspace, session, path)?;
    let tmp = atomic::unique_sibling(path, "tf-render")?;
    let result = doc
        .save(&tmp)
        .map_err(|e| chain(&e))
        .and_then(|()| std::fs::read(&tmp).map_err(|e| chain(&e)));
    let _ = std::fs::remove_file(&tmp);
    result.map_err(|message| IoError::SaveFailed {
        path: path.to_path_buf(),
        message,
    })
}

/// The designspace as norad's document, its layers by the names they have in the session's UFOs.
fn to_norad(
    designspace: &Designspace,
    session: &DesignspaceSession,
    path: &Path,
) -> Result<DesignSpaceDocument, IoError> {
    mapping::designspace_to_norad(designspace, |master| {
        let Some(layer) = master.layer else {
            return Ok(None);
        };
        session
            .sources
            .get(&master.source)
            .and_then(|(_, s)| ufo::layer_name(s, layer))
            .map(|name| Some(name.to_string()))
            .ok_or_else(|| MappingError(format!("master layer {} has no name", layer.0)))
    })
    .map_err(|e| mapping_error(path, e))
}

/// Reads a designspace file of at most [`MAX_FILE_BYTES`] and checks it with [`check_xml`].
fn read_limited(path: &Path) -> Result<Vec<u8>, IoError> {
    let meta = std::fs::metadata(path).map_err(|e| IoError::io(path, &e))?;
    if meta.len() > MAX_FILE_BYTES {
        return Err(IoError::LimitExceeded {
            path: path.to_path_buf(),
            what: "the designspace file",
            actual: meta.len(),
            limit: MAX_FILE_BYTES,
        });
    }
    let bytes = std::fs::read(path).map_err(|e| IoError::io(path, &e))?;
    check_xml(path, &bytes)?;
    Ok(bytes)
}

/// Refuses a source path that passes through a link (a symlink or a junction), which could
/// lead outside the project folder.
fn check_no_links(designspace: &Path, root: &Path, relative: &Path) -> Result<(), IoError> {
    let mut at = root.to_path_buf();
    for part in relative {
        at.push(part);
        if std::fs::symlink_metadata(&at).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(IoError::PathOutsideProject {
                path: designspace.to_path_buf(),
                reason: format!("source path {} goes through a link", at.display()),
            });
        }
    }
    Ok(())
}

/// The index of the master at the default location: every axis at its default, mapped to
/// design space; a master without a `layer` wins over a sparse one. 0 if none is there.
fn default_master(doc: &DesignSpaceDocument) -> usize {
    let at_default = |master: &norad::designspace::Source| {
        doc.axes.iter().all(|axis| {
            let default = to_design(axis, axis.default);
            let value = master
                .location
                .iter()
                .find(|d| d.name == axis.name)
                .and_then(|d| d.xvalue.or(d.uservalue.map(|u| to_design(axis, u))))
                .unwrap_or(default);
            // Written values like `80.0000001` still count as the default.
            (value - default).abs() <= 1e-4 * default.abs().max(1.0)
        })
    };
    doc.sources
        .iter()
        .enumerate()
        .filter(|(_, master)| at_default(master))
        .min_by_key(|(_, master)| master.layer.is_some())
        .map_or(0, |(index, _)| index)
}

/// A user-space value in design space, through the axis `<map>` (piecewise linear, clamped).
fn to_design(axis: &norad::designspace::Axis, user: f32) -> f32 {
    let Some(map) = axis.map.as_ref().filter(|m| !m.is_empty()) else {
        return user;
    };
    let mut points: Vec<(f32, f32)> = map.iter().map(|m| (m.input, m.output)).collect();
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (first, last) = (points[0], points[points.len() - 1]);
    if user <= first.0 {
        return first.1;
    }
    for pair in points.windows(2) {
        let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
        if user <= x1 {
            return if x1 > x0 {
                y0 + (user - x0) / (x1 - x0) * (y1 - y0)
            } else {
                y1
            };
        }
    }
    last.1
}

fn source_id(path: &Path, index: usize) -> Result<SourceId, IoError> {
    u32::try_from(index)
        .map(SourceId)
        .map_err(|_| too_many(path))
}

fn too_many(path: &Path) -> IoError {
    IoError::LimitExceeded {
        path: path.to_path_buf(),
        what: "the number of sources or layers",
        actual: u64::from(u32::MAX),
        limit: u64::from(u32::MAX),
    }
}

/// A source the load itself registered is missing: a bug, not bad input.
fn inconsistent(path: &Path) -> IoError {
    IoError::InvalidField {
        path: path.to_path_buf(),
        message: "internal error: a loaded source is missing".into(),
    }
}

fn mapping_error(path: &Path, MappingError(message): MappingError) -> IoError {
    IoError::InvalidField {
        path: path.to_path_buf(),
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis(default: f32, map: &[(f32, f32)]) -> norad::designspace::Axis {
        norad::designspace::Axis {
            name: "Weight".into(),
            tag: "wght".into(),
            default,
            minimum: Some(100.0),
            maximum: Some(900.0),
            map: (!map.is_empty()).then(|| {
                map.iter()
                    .map(|&(input, output)| norad::designspace::AxisMapping { input, output })
                    .collect()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn user_values_map_to_design_space_piecewise() {
        let a = axis(400.0, &[(900.0, 200.0), (100.0, 10.0), (400.0, 80.0)]);
        assert_eq!(to_design(&a, 400.0), 80.0);
        assert_eq!(to_design(&a, 250.0), 45.0);
        assert_eq!(to_design(&a, 50.0), 10.0);
        assert_eq!(to_design(&a, 1000.0), 200.0);
        assert_eq!(to_design(&axis(400.0, &[]), 123.0), 123.0);
        // A vertical step: the first output at the step.
        let step = axis(0.0, &[(0.0, 0.0), (5.0, 1.0), (5.0, 2.0), (10.0, 3.0)]);
        assert_eq!(to_design(&step, 5.0), 1.0);
    }

    fn master(
        x: Option<f32>,
        user: Option<f32>,
        layer: Option<&str>,
    ) -> norad::designspace::Source {
        norad::designspace::Source {
            filename: "a.ufo".into(),
            layer: layer.map(str::to_owned),
            location: vec![norad::designspace::Dimension {
                name: "Weight".into(),
                xvalue: x,
                uservalue: user,
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn the_default_master_is_at_the_mapped_default_and_prefers_a_full_master() {
        let doc = DesignSpaceDocument {
            axes: vec![axis(400.0, &[(100.0, 10.0), (400.0, 80.0), (900.0, 200.0)])],
            sources: vec![
                master(Some(10.0), None, None),
                master(Some(80.0), None, Some("sparse")),
                master(None, Some(400.0), None),
            ],
            ..Default::default()
        };
        assert_eq!(default_master(&doc), 2);
        // No master at the default location: the first.
        let doc = DesignSpaceDocument {
            sources: vec![master(Some(1.0), None, None)],
            axes: vec![axis(400.0, &[])],
            ..Default::default()
        };
        assert_eq!(default_master(&doc), 0);
    }
}
