//! Checks on an untrusted UFO folder **before** norad parses it (R16, §11.1, M1 deviation 8):
//! size and count limits, and paths that could leave the folder.
//!
//! norad joins the names in `layercontents.plist` and `contents.plist` to the UFO folder and
//! reads them without checks; on Windows an absolute or UNC name opens an SMB connection. So
//! this module walks the folder without following links, then parses both plists itself and
//! accepts only plain single-component names (the UFO spec allows nothing else).
//!
//! Links (symlinks, junctions) anywhere inside the UFO are refused rather than resolved:
//! resolving one could itself reach the network (a link to a link to a UNC share), and the
//! UFO spec forbids them in `data/` and `images/` anyway.

use std::path::{Path, PathBuf};

use crate::IoError;

/// Maximum size of one file in a UFO.
pub const MAX_FILE_BYTES: u64 = 16 << 20;
/// Maximum total size of the files in a UFO.
pub const MAX_UFO_BYTES: u64 = 512 << 20;
/// Maximum number of glyphs (`contents.plist` entries) in one layer.
pub const MAX_GLYPHS_PER_LAYER: u64 = 100_000;

/// The limits [`check_ufo`] applies; tests use smaller ones.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    pub file_bytes: u64,
    pub ufo_bytes: u64,
    pub glyphs_per_layer: u64,
}

pub(crate) const LIMITS: Limits = Limits {
    file_bytes: MAX_FILE_BYTES,
    ufo_bytes: MAX_UFO_BYTES,
    glyphs_per_layer: MAX_GLYPHS_PER_LAYER,
};

const LAYER_CONTENTS: &str = "layercontents.plist";
const CONTENTS: &str = "contents.plist";

/// Checks a UFO folder: no links inside, every file and the total within the size limits,
/// and every layer folder and `.glif` name a plain name inside the folder.
pub(crate) fn check_ufo(root: &Path, limits: Limits) -> Result<(), IoError> {
    let mut total = 0;
    walk(root, limits, &mut total)?;
    let layers_file = root.join(LAYER_CONTENTS);
    // UFO 1 and 2 have no `layercontents.plist`: norad reads `glyphs/` only.
    let layer_dirs = if layers_file.exists() {
        string_pairs(&layers_file)?
            .into_iter()
            .map(|(_, dir)| checked_name(&layers_file, &dir))
            .collect::<Result<Vec<_>, _>>()?
    } else {
        vec!["glyphs".to_owned()]
    };
    for dir in layer_dirs {
        let contents = root.join(&dir).join(CONTENTS);
        if !contents.exists() {
            continue; // norad reports the missing file.
        }
        let glyphs = string_pairs(&contents)?;
        let count = glyphs.len() as u64;
        if count > limits.glyphs_per_layer {
            return Err(IoError::LimitExceeded {
                path: contents,
                what: "the number of glyphs in the layer",
                actual: count,
                limit: limits.glyphs_per_layer,
            });
        }
        for (_, file) in glyphs {
            checked_name(&contents, &file)?;
        }
    }
    Ok(())
}

/// Sums file sizes under `dir` without following links; refuses links and big files.
fn walk(dir: &Path, limits: Limits, total: &mut u64) -> Result<(), IoError> {
    let entries = std::fs::read_dir(dir).map_err(|e| IoError::io(dir, &e))?;
    for entry in entries {
        let entry = entry.map_err(|e| IoError::io(dir, &e))?;
        let path = entry.path();
        // `symlink_metadata` does not follow links; on Windows `is_symlink` also covers
        // junctions (name-surrogate reparse points).
        let meta = std::fs::symlink_metadata(&path).map_err(|e| IoError::io(&path, &e))?;
        if meta.file_type().is_symlink() {
            return Err(IoError::PathOutsideProject {
                path,
                reason: "links (symlinks, junctions) inside a UFO are not supported".into(),
            });
        }
        if meta.is_dir() {
            walk(&path, limits, total)?;
            continue;
        }
        let size = meta.len();
        if size > limits.file_bytes {
            return Err(IoError::LimitExceeded {
                path,
                what: "the file size in bytes",
                actual: size,
                limit: limits.file_bytes,
            });
        }
        *total += size;
        if *total > limits.ufo_bytes {
            return Err(IoError::LimitExceeded {
                path: dir.to_path_buf(),
                what: "the total size of the UFO in bytes",
                actual: *total,
                limit: limits.ufo_bytes,
            });
        }
    }
    Ok(())
}

/// The `(key, string)` pairs of a plist that must be a dictionary of strings
/// (`contents.plist`) or an array of two-string arrays (`layercontents.plist`).
fn string_pairs(path: &Path) -> Result<Vec<(String, String)>, IoError> {
    let invalid = |message: &str| IoError::InvalidField {
        path: path.to_path_buf(),
        message: message.to_owned(),
    };
    let value = plist::Value::from_file(path).map_err(|e| IoError::io(path, &e))?;
    match value {
        plist::Value::Dictionary(dict) => dict
            .into_iter()
            .map(|(key, value)| match value {
                plist::Value::String(text) => Ok((key, text)),
                _ => Err(invalid("every value must be a string")),
            })
            .collect(),
        plist::Value::Array(items) => items
            .into_iter()
            .map(|item| match item {
                plist::Value::Array(pair) => match <[plist::Value; 2]>::try_from(pair) {
                    Ok([plist::Value::String(a), plist::Value::String(b)]) => Ok((a, b)),
                    _ => Err(invalid("every entry must be two strings")),
                },
                _ => Err(invalid("every entry must be an array")),
            })
            .collect(),
        _ => Err(invalid("the file must hold a dictionary or an array")),
    }
}

fn checked_name(file: &Path, name: &str) -> Result<String, IoError> {
    check_name(name).map_err(|reason| IoError::PathOutsideProject {
        path: file.to_path_buf(),
        reason: format!("{name:?}: {reason}"),
    })?;
    Ok(name.to_owned())
}

/// Checks one file or folder name from an untrusted file: a single, plain path component
/// that cannot point outside its folder, reach the network or open a device.
pub fn check_name(name: &str) -> Result<(), &'static str> {
    if name.is_empty() || name == "." || name == ".." {
        return Err("not a file name");
    }
    if name.contains(['/', '\\']) {
        return Err("only a plain name is allowed, without folders");
    }
    // A colon makes a drive-relative path (`C:x`) or an NTFS alternate data stream.
    if name.contains(':') || name.chars().any(char::is_control) {
        return Err("a colon or control character is not allowed");
    }
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let device = stem.to_ascii_uppercase();
    let numbered = |prefix: &str| {
        device
            .strip_prefix(prefix)
            .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
    };
    if ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&device.as_str())
        || numbered("COM")
        || numbered("LPT")
    {
        return Err("a Windows device name is not allowed");
    }
    Ok(())
}

/// Checks a relative, `/`-separated path from an untrusted file (designspace `filename`,
/// package entries: Steps 10 and 11): every component passes [`check_name`], so the path has
/// no root, drive, UNC prefix or `..`.
pub fn check_relative_path(path: &str) -> Result<PathBuf, &'static str> {
    if path.contains('\\') {
        return Err("backslashes are not allowed; use '/'");
    }
    path.split('/').try_fold(PathBuf::new(), |mut out, part| {
        check_name(part)?;
        out.push(part);
        Ok(out)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_names_pass_and_escapes_do_not() {
        for ok in [
            "A_.glif",
            "glyphs.public.background",
            "con_.glif",
            "COM10.glif",
            "a b",
        ] {
            assert_eq!(check_name(ok), Ok(()), "{ok}");
        }
        for bad in [
            "",
            ".",
            "..",
            "a/b",
            "a\\b",
            "C:x",
            "x:y",
            "CON",
            "con.glif",
            "Nul.txt",
            "COM1",
            "lpt9.glif",
            "CONIN$",
            "aux .glif",
            "a\u{0}b",
        ] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn relative_paths_are_checked_per_component() {
        assert_eq!(
            check_relative_path("masters/Regular.ufo"),
            Ok(PathBuf::from("masters").join("Regular.ufo"))
        );
        for bad in [
            "/abs",
            "../x",
            "a//b",
            "a/../b",
            "C:/x",
            "a\\b",
            "//host/share",
        ] {
            assert!(check_relative_path(bad).is_err(), "{bad}");
        }
    }

    fn scratch(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tf-io-limits-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("glyphs")).unwrap();
        dir
    }

    fn write_contents(dir: &Path, count: usize) {
        let entries: String = (0..count)
            .map(|i| format!("<key>g{i}</key><string>g{i}.glif</string>"))
            .collect();
        std::fs::write(
            dir.join("glyphs/contents.plist"),
            format!("<?xml version=\"1.0\"?><plist version=\"1.0\"><dict>{entries}</dict></plist>"),
        )
        .unwrap();
    }

    #[test]
    fn each_limit_is_enforced() {
        let dir = scratch("each");
        write_contents(&dir, 3);
        let roomy = Limits {
            file_bytes: 1 << 20,
            ufo_bytes: 1 << 20,
            glyphs_per_layer: 3,
        };
        check_ufo(&dir, roomy).unwrap();
        for (limits, what) in [
            (
                Limits {
                    glyphs_per_layer: 2,
                    ..roomy
                },
                "number of glyphs",
            ),
            (
                Limits {
                    file_bytes: 10,
                    ..roomy
                },
                "file size",
            ),
            (
                Limits {
                    ufo_bytes: 10,
                    ..roomy
                },
                "total size",
            ),
        ] {
            let error = check_ufo(&dir, limits).unwrap_err();
            assert_eq!(error.code(), "E_LIMIT_EXCEEDED");
            assert!(error.to_string().contains(what), "{error}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn malformed_name_lists_are_refused() {
        let dir = scratch("malformed");
        for (file, body) in [
            (
                "glyphs/contents.plist",
                "<dict><key>a</key><integer>1</integer></dict>",
            ),
            ("layercontents.plist", "<array><string>x</string></array>"),
            (
                "layercontents.plist",
                "<array><array><string>x</string></array></array>",
            ),
            ("layercontents.plist", "<string>x</string>"),
        ] {
            write_contents(&dir, 0);
            let _ = std::fs::remove_file(dir.join("layercontents.plist"));
            std::fs::write(
                dir.join(file),
                format!("<?xml version=\"1.0\"?><plist version=\"1.0\">{body}</plist>"),
            )
            .unwrap();
            let error = check_ufo(&dir, LIMITS).unwrap_err();
            assert_eq!(error.code(), "E_INVALID_FIELD", "{body}: {error}");
        }
        std::fs::write(dir.join("layercontents.plist"), "not a plist").unwrap();
        assert_eq!(check_ufo(&dir, LIMITS).unwrap_err().code(), "E_IO");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
