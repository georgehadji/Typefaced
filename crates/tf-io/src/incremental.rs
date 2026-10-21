//! Incremental saves and the external-change guard (implementation plan §5.17, §9; M1
//! Step 12).
//!
//! - **Plan.** [`plan`] diffs the last saved model font against the current one
//!   (`tf_model::diff`) for one source: nothing changed → write nothing; only existing glyph
//!   layers changed → rewrite only their `.glif` files; anything else (a glyph created,
//!   deleted or renamed, a glyph gaining or losing a layer, layers, font info, lib, groups,
//!   kerning, features) → a full save of that UFO.
//! - **Stamps.** A [`Stamp`] (length, modified time, `std::hash` of the bytes) is kept for
//!   every file `tf-io` read or wrote, in memory only. Before overwriting, the files on disk
//!   are compared with their stamps; a difference is an external change
//!   (`E_EXTERNAL_CHANGE`) unless the caller forces the save.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::Hasher;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use tf_model::diff::{GlyphChange, diff};
use tf_model::{Font, LayerId, Name, SourceId};

use crate::IoError;

/// What a file looked like when `tf-io` last read or wrote it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
    hash: u64,
}

/// Stamps of the files of a folder, by path relative to it.
pub(crate) type Stamps = BTreeMap<PathBuf, Stamp>;

/// The stamp of the file at `path`, hashing its bytes as a stream.
pub(crate) fn stamp_file(path: &Path) -> Result<Stamp, IoError> {
    let mut file = std::fs::File::open(path).map_err(|e| IoError::io(path, &e))?;
    let meta = file.metadata().map_err(|e| IoError::io(path, &e))?;
    let mut hasher = std::hash::DefaultHasher::new();
    let mut buffer = vec![0_u8; 64 << 10];
    loop {
        let n = file.read(&mut buffer).map_err(|e| IoError::io(path, &e))?;
        if n == 0 {
            break;
        }
        hasher.write(&buffer[..n]);
    }
    Ok(Stamp {
        len: meta.len(),
        modified: meta.modified().ok(),
        hash: hasher.finish(),
    })
}

/// Whether the file at `path` still holds the bytes of `stamp` (always hashed: for the files
/// a save is about to overwrite).
pub(crate) fn same_bytes(path: &Path, stamp: &Stamp) -> Result<bool, IoError> {
    match std::fs::metadata(path) {
        Ok(_) => Ok(stamp_file(path)?.hash == stamp.hash),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(IoError::io(path, &e)),
    }
}

/// Whether the file at `path` still matches `stamp`. Length and modified time decide when
/// they match; otherwise the bytes are hashed, so a file only touched still matches.
// shortcut: used for the whole-folder scan before a full save; an edit that keeps the length
// within one modified-time tick (on Windows up to ~16 ms) goes unnoticed there. The files an
// incremental save overwrites are always hashed (`same_bytes`).
pub(crate) fn matches(path: &Path, stamp: &Stamp) -> Result<bool, IoError> {
    let meta = match std::fs::metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(IoError::io(path, &e)),
    };
    if meta.len() == stamp.len && meta.modified().ok() == stamp.modified {
        return Ok(true);
    }
    Ok(stamp_file(path)?.hash == stamp.hash)
}

/// Stamps every file under `root` (a UFO the load checked: no links inside).
pub(crate) fn stamp_tree(root: &Path) -> Result<Stamps, IoError> {
    let mut stamps = Stamps::new();
    for rel in files_under(root)? {
        let stamp = stamp_file(&root.join(&rel))?;
        stamps.insert(rel, stamp);
    }
    Ok(stamps)
}

/// The files under `root` that differ from `stamps`: changed, added or removed, as
/// `/`-separated relative paths. A `.tf-tmp` left by an interrupted `write_file` is ignored.
pub(crate) fn changed_files(root: &Path, stamps: &Stamps) -> Result<Vec<String>, IoError> {
    if !root.exists() {
        return Ok(stamps.keys().map(|rel| slashed(rel)).collect());
    }
    let present: BTreeSet<PathBuf> = files_under(root)?
        .into_iter()
        .filter(|rel| !rel.to_string_lossy().ends_with(".tf-tmp"))
        .collect();
    let mut changed = BTreeSet::new();
    for rel in &present {
        match stamps.get(rel) {
            Some(stamp) if matches(&root.join(rel), stamp)? => {}
            _ => {
                changed.insert(rel.clone());
            }
        }
    }
    changed.extend(stamps.keys().filter(|rel| !present.contains(*rel)).cloned());
    Ok(changed.iter().map(|rel| slashed(rel)).collect())
}

/// A relative path with `/` separators, for messages.
pub(crate) fn slashed(rel: &Path) -> String {
    let parts: Vec<_> = rel.iter().map(|c| c.to_string_lossy()).collect();
    parts.join("/")
}

fn files_under(root: &Path) -> Result<Vec<PathBuf>, IoError> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), IoError> {
        for item in std::fs::read_dir(dir).map_err(|e| IoError::io(dir, &e))? {
            let item = item.map_err(|e| IoError::io(dir, &e))?;
            let path = item.path();
            let kind = item.file_type().map_err(|e| IoError::io(&path, &e))?;
            if kind.is_dir() {
                walk(root, &path, out)?;
            } else {
                out.push(path.strip_prefix(root).unwrap_or(&path).to_path_buf());
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(root, root, &mut out)?;
    Ok(out)
}

/// The external-change error for `files` of `path`.
pub(crate) fn external(path: &Path, files: Vec<String>) -> IoError {
    IoError::ExternalChange {
        path: path.to_path_buf(),
        files,
    }
}

/// How to save one source.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Plan {
    /// Nothing in the source changed.
    Nothing,
    /// Only these glyph layers changed; each exists in both fonts.
    Glyphs(Vec<(LayerId, Name)>),
    /// Anything else: save the whole UFO.
    Full,
}

/// The save plan for source `source` from `saved` (the font last loaded or saved) to `font`.
pub(crate) fn plan(saved: &Font, font: &Font, source: SourceId) -> Plan {
    let (Some(old), Some(new)) = (saved.source(source), font.source(source)) else {
        return Plan::Full;
    };
    let layers: BTreeSet<LayerId> = old.layers.iter().chain(&new.layers).map(|l| l.id).collect();
    // `diff` leaves out the `data/` and `images/` stores; a save must not.
    if old.data != new.data || old.images != new.images {
        return Plan::Full;
    }
    let changes = diff(saved, font);
    if changes.data.keys().any(|e| e.source() == Some(source)) {
        return Plan::Full;
    }
    let in_source = |font: &Font, id| {
        font.glyph(id)
            .is_some_and(|g| g.layers.keys().any(|l| layers.contains(l)))
    };
    if changes.created.iter().any(|(id, _)| in_source(font, *id)) {
        return Plan::Full;
    }
    let mut glyphs = Vec::new();
    for (&id, change) in &changes.glyphs {
        let touched = in_source(saved, id) || in_source(font, id);
        match change {
            GlyphChange::Removed if touched => return Plan::Full,
            GlyphChange::Removed => {}
            GlyphChange::Modified { renamed: true, .. } if touched => return Plan::Full,
            GlyphChange::Modified {
                layers: changed, ..
            } => {
                let (Some(a), Some(b)) = (saved.glyph(id), font.glyph(id)) else {
                    return Plan::Full;
                };
                for layer in changed.iter().filter(|l| layers.contains(l)) {
                    if !(a.layers.contains_key(layer) && b.layers.contains_key(layer)) {
                        return Plan::Full;
                    }
                    glyphs.push((*layer, b.name.clone()));
                }
            }
        }
    }
    if glyphs.is_empty() {
        Plan::Nothing
    } else {
        Plan::Glyphs(glyphs)
    }
}

/// Writes `bytes` to a temporary sibling of `path`, syncs it and renames it over `path`.
pub(crate) fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut name = path
        .file_name()
        .ok_or("the path has no file name")?
        .to_os_string();
    name.push(".tf-tmp");
    let tmp = path.with_file_name(name);
    let written = std::fs::File::create(&tmp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&tmp, path));
    written.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{}: {e}", path.display())
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn a_touched_file_still_matches_and_an_edited_one_does_not() {
        let dir = std::env::temp_dir().join(format!("tf-io-stamp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("a")).unwrap();
        std::fs::write(dir.join("a/x"), "one").unwrap();
        std::fs::write(dir.join("y"), "two").unwrap();
        let stamps = stamp_tree(&dir).unwrap();
        assert!(changed_files(&dir, &stamps).unwrap().is_empty());
        // Same bytes, another modified time.
        let mut touched = stamps.clone();
        for stamp in touched.values_mut() {
            stamp.modified = None;
        }
        assert!(changed_files(&dir, &touched).unwrap().is_empty());
        std::fs::write(dir.join("a/x"), "uno").unwrap();
        std::fs::remove_file(dir.join("y")).unwrap();
        std::fs::write(dir.join("z"), "new").unwrap();
        assert_eq!(changed_files(&dir, &touched).unwrap(), ["a/x", "y", "z"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_plan_follows_what_changed_in_the_source() {
        let min = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/min.ufo");
        let (font, _) = crate::load_ufo(&min).unwrap();
        let source = font.default_source();
        assert_eq!(plan(&font, &font, source), Plan::Nothing);
        assert_eq!(plan(&font, &font, SourceId(99)), Plan::Full);

        let id = font.glyphs().id_of("A").unwrap();
        let layer = font.default_layer();
        let mut edited = font.clone();
        let mut glyph = (**edited.glyph(id).unwrap()).clone();
        Arc::make_mut(glyph.layers.get_mut(&layer).unwrap()).width += 10.0;
        edited.replace_glyph(id, Arc::new(glyph)).unwrap();
        assert_eq!(
            plan(&font, &edited, source),
            Plan::Glyphs(vec![(layer, Name::new("A").unwrap())])
        );

        let mut renamed = font.clone();
        let mut glyph = (**renamed.glyph(id).unwrap()).clone();
        glyph.name = Name::new("Renamed").unwrap();
        renamed.replace_glyph(id, Arc::new(glyph.clone())).unwrap();
        assert_eq!(plan(&font, &renamed, source), Plan::Full);

        let mut created = font.clone();
        created.insert_glyph(Arc::new(glyph)).unwrap();
        assert_eq!(plan(&font, &created, source), Plan::Full);

        let mut removed = font.clone();
        removed.remove_glyph(id).unwrap();
        assert_eq!(plan(&font, &removed, source), Plan::Full);
    }
}
