//! Writes a font as the files a compiler reads, into a folder that is thrown away afterwards:
//! no kept bytes or file names, no sync to disk and no safe replacement. Each UFO is one zip
//! file, because writing and removing a file per glyph takes longer than the compile.

use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use tf_model::{Designspace, Font, LayerId, Name, SourceId};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::IoError;
use crate::error::chain;
use crate::{mapping, names};

/// Writes `font` into the empty folder `folder` and returns the file to compile:
/// `font.ufoz`, or for a font with a designspace `font.designspace` with the UFO of each
/// source, named by its ID, next to it.
///
/// The designspace is written from the model, so it holds what the model holds and not what
/// other programs keep in the file. A glyph whose name cannot be a file is an error.
pub fn write_scratch(font: &Font, folder: &Path) -> Result<PathBuf, IoError> {
    let Some(designspace) = font.designspace() else {
        let path = folder.join("font.ufoz");
        write_ufo(font, font.default_source(), &path)?;
        return Ok(path);
    };
    let path = folder.join("font.designspace");
    let file = |source: SourceId| format!("{}.ufoz", source.0);
    let mut layer_names = BTreeMap::new();
    for (id, _) in font.sources() {
        layer_names.extend(write_ufo(font, id, &folder.join(file(id)))?);
    }
    let mut designspace = Designspace::clone(designspace);
    for master in &mut designspace.masters {
        master.filename = file(master.source);
    }
    let document = mapping::designspace_to_norad(&designspace, |master| {
        let name = master.layer.and_then(|layer| layer_names.get(&layer));
        Ok(name.map(ToString::to_string))
    })
    .map_err(|e| invalid(&path, e))?;
    document.save(&path).map_err(|e| failed(&path, chain(&e)))?;
    Ok(path)
}

/// Writes one source and returns the names of its layers.
fn write_ufo(
    font: &Font,
    source: SourceId,
    path: &Path,
) -> Result<BTreeMap<LayerId, Name>, IoError> {
    let mut ufo = norad::Font::new();
    let none = BTreeMap::new();
    if let Some(source) = font.source(source) {
        names::check_new_files(font, source, &none, &ufo).map_err(|e| failed(path, e))?;
    }
    let layers =
        mapping::apply_to_norad(font, source, &none, &mut ufo).map_err(|e| invalid(path, e))?;
    let zip = Mutex::new(ZipWriter::new(Cursor::new(Vec::new())));
    let add = |file: &Path, data: &[u8]| -> std::io::Result<()> {
        // Zip names have forward slashes.
        let name = file.to_string_lossy().replace('\\', "/");
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let mut zip = zip.lock().unwrap_or_else(PoisonError::into_inner);
        zip.start_file(format!("font.ufo/{name}"), options)?;
        zip.write_all(data)
    };
    ufo.save_to_sink(&add, &norad::WriteOptions::default())
        .map_err(|e| failed(path, chain(&e)))?;
    let zip = zip.into_inner().unwrap_or_else(PoisonError::into_inner);
    let bytes = zip.finish().map_err(|e| failed(path, chain(&e)))?;
    std::fs::write(path, bytes.into_inner()).map_err(|e| failed(path, chain(&e)))?;
    Ok(layers)
}

fn invalid(path: &Path, error: mapping::MappingError) -> IoError {
    IoError::InvalidField {
        path: path.to_path_buf(),
        message: error.0,
    }
}

fn failed(path: &Path, message: String) -> IoError {
    IoError::SaveFailed {
        path: path.to_path_buf(),
        message,
    }
}
