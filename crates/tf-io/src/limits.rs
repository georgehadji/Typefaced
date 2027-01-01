//! Checks on an untrusted UFO folder **before** norad parses it (R16, §11.1, M1 deviation 8):
//! size, count and nesting limits, and paths that could leave the folder.
//!
//! norad joins the names in `layercontents.plist` and `contents.plist` to the UFO folder and
//! reads them without checks; on Windows an absolute or UNC name opens an SMB connection. So
//! this module walks the folder without following links, then parses both plists itself and
//! accepts only names that are real entries of the folder, byte for byte, each used once.
//! That also closes the Windows aliases of a file (other case, trailing dots or spaces, 8.3
//! short names), so norad parses every checked file at most once.
//!
//! Links (symlinks, junctions) anywhere inside the UFO, and a UFO folder that is itself a
//! link, are refused rather than resolved: resolving one could itself reach the network (a
//! link to a link to a UNC share), and the UFO spec forbids them in `data/` and `images/`.
//!
//! norad and plist call themselves once per level of nested XML, so a small file could overflow
//! the stack, which stops the whole program. [`check_xml`] therefore reads every XML file first,
//! in a loop, and refuses deep nesting. Property lists must be XML, as the UFO spec says: plist
//! would also read its binary and its old text format, which nothing here checks.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use quick_xml::events::Event;

use crate::IoError;

/// Maximum size of one file in a UFO.
pub const MAX_FILE_BYTES: u64 = 16 << 20;
/// Maximum total size of the files in a UFO.
pub const MAX_UFO_BYTES: u64 = 512 << 20;
/// Maximum number of glyphs (`contents.plist` entries) in one layer.
pub const MAX_GLYPHS_PER_LAYER: u64 = 100_000;
/// Maximum number of layers in one UFO.
pub const MAX_LAYERS: u64 = 1_000;
/// Maximum number of files and folders in one UFO.
pub const MAX_ENTRIES: u64 = 1_000_000;
/// Maximum folder depth inside a UFO (`glyphs/` is depth 1).
pub const MAX_DEPTH: u64 = 32;
/// Maximum nesting of XML elements in a property list, a `.glif` or a designspace (the root
/// element is level 1).
pub const MAX_XML_DEPTH: u64 = 128;

/// The limits [`check_ufo`] applies; tests use smaller ones.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    pub file_bytes: u64,
    pub ufo_bytes: u64,
    pub glyphs_per_layer: u64,
    pub layers: u64,
    pub entries: u64,
    pub depth: u64,
}

pub(crate) const LIMITS: Limits = Limits {
    file_bytes: MAX_FILE_BYTES,
    ufo_bytes: MAX_UFO_BYTES,
    glyphs_per_layer: MAX_GLYPHS_PER_LAYER,
    layers: MAX_LAYERS,
    entries: MAX_ENTRIES,
    depth: MAX_DEPTH,
};

/// Top-level entries norad reads and writes itself; layer folders come from
/// `layercontents.plist`.
pub(crate) const NORAD_ENTRIES: &[&str] = &[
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

const LAYER_CONTENTS: &str = "layercontents.plist";
const CONTENTS: &str = "contents.plist";
const LAYER_INFO: &str = "layerinfo.plist";

/// Checks a UFO folder: not a link and no links inside, sizes, counts and depth within the
/// limits, plain names in `data/` and `images/`, and every layer folder and `.glif` name an
/// existing entry of its folder, used once. Returns the entries of layer folders that
/// `contents.plist` does not list (`glyphs/stray.glif`): norad ignores them, so a save drops
/// them.
pub(crate) fn check_ufo(root: &Path, limits: Limits) -> Result<Vec<String>, IoError> {
    let meta = std::fs::symlink_metadata(root).map_err(|e| IoError::io(root, &e))?;
    if meta.file_type().is_symlink() {
        return Err(outside(
            root,
            "the UFO folder is a link; open its target instead",
        ));
    }
    let mut count = Count::default();
    walk(root, 1, false, limits, &mut count)?;
    let top = entries(root)?;
    for name in NORAD_ENTRIES
        .iter()
        .filter(|n| n.ends_with(".plist") && **n != LAYER_CONTENTS)
    {
        if top.contains(*name) {
            read_plist(&root.join(name))?;
        }
    }
    let layers_file = root.join(LAYER_CONTENTS);
    // UFO 1 and 2 have no `layercontents.plist`: norad reads `glyphs/` only.
    let layer_dirs: Vec<String> = if top.contains(LAYER_CONTENTS) {
        string_pairs(&layers_file)?
            .into_iter()
            .map(|(_, dir)| dir)
            .collect()
    } else {
        vec!["glyphs".to_owned()]
    };
    if layer_dirs.len() as u64 > limits.layers {
        return Err(IoError::LimitExceeded {
            path: layers_file,
            what: "the number of layers",
            actual: layer_dirs.len() as u64,
            limit: limits.layers,
        });
    }
    // A name norad opens case-insensitively on Windows and macOS must be exactly norad's.
    let norad_names: BTreeSet<String> = NORAD_ENTRIES
        .iter()
        .map(|n| (*n).to_owned())
        .chain(layer_dirs.iter().cloned())
        .collect();
    for name in &top {
        if let Some(known) = norad_names
            .iter()
            .find(|k| *k != name && k.eq_ignore_ascii_case(name))
        {
            return Err(IoError::InvalidField {
                path: root.join(name),
                message: format!("the name differs from {known:?} only in case"),
            });
        }
    }
    let mut used = BTreeSet::new();
    let mut unlisted = Vec::new();
    for dir in &layer_dirs {
        checked_entry(&layers_file, dir, &top, &mut used)?;
        let folder = root.join(dir);
        let names = entries(&folder)?;
        if !names.contains(CONTENTS) {
            continue; // norad reports the missing file.
        }
        let contents = folder.join(CONTENTS);
        let glyphs = string_pairs(&contents)?;
        if glyphs.len() as u64 > limits.glyphs_per_layer {
            return Err(IoError::LimitExceeded {
                path: contents,
                what: "the number of glyphs in the layer",
                actual: glyphs.len() as u64,
                limit: limits.glyphs_per_layer,
            });
        }
        let mut files = BTreeSet::new();
        for (_, file) in &glyphs {
            checked_entry(&contents, file, &names, &mut files)?;
            let glif = folder.join(file);
            check_xml(&glif, &read(&glif)?)?;
        }
        if names.contains(LAYER_INFO) {
            read_plist(&folder.join(LAYER_INFO))?;
        }
        let listed: BTreeSet<&str> = glyphs.iter().map(|(_, file)| file.as_str()).collect();
        unlisted.extend(
            names
                .iter()
                .filter(|n| !listed.contains(n.as_str()) && *n != CONTENTS && *n != LAYER_INFO)
                .map(|n| format!("{dir}/{n}")),
        );
    }
    Ok(unlisted)
}

#[derive(Default)]
struct Count {
    bytes: u64,
    entries: u64,
}

fn outside(path: &Path, reason: &str) -> IoError {
    IoError::PathOutsideProject {
        path: path.to_path_buf(),
        reason: reason.to_owned(),
    }
}

/// Walks `dir` (at `depth`) without following links: refuses links, too many entries, too
/// deep folders, big files and bad names in `data/` and `images/`, and sums file sizes.
fn walk(
    dir: &Path,
    depth: u64,
    in_store: bool,
    limits: Limits,
    count: &mut Count,
) -> Result<(), IoError> {
    if depth > limits.depth {
        return Err(IoError::LimitExceeded {
            path: dir.to_path_buf(),
            what: "the folder depth",
            actual: depth,
            limit: limits.depth,
        });
    }
    let read = std::fs::read_dir(dir).map_err(|e| IoError::io(dir, &e))?;
    for entry in read {
        let entry = entry.map_err(|e| IoError::io(dir, &e))?;
        let path = entry.path();
        count.entries += 1;
        if count.entries > limits.entries {
            return Err(IoError::LimitExceeded {
                path,
                what: "the number of files and folders",
                actual: count.entries,
                limit: limits.entries,
            });
        }
        // norad joins store keys to the store folder when it saves; refuse at load what a
        // save would refuse (`mapping::store_to`), so a loaded UFO can always be saved.
        if in_store {
            let name = entry.file_name();
            let name = name
                .to_str()
                .ok_or_else(|| outside(&path, "a file name in data/ or images/ is not UTF-8"))?;
            check_name(name).map_err(|reason| outside(&path, reason))?;
        }
        // `symlink_metadata` does not follow links; on Windows `is_symlink` also covers
        // junctions (name-surrogate reparse points).
        let meta = std::fs::symlink_metadata(&path).map_err(|e| IoError::io(&path, &e))?;
        if meta.file_type().is_symlink() {
            return Err(outside(
                &path,
                "links (symlinks, junctions) inside a UFO are not supported",
            ));
        }
        if meta.is_dir() {
            let store = in_store
                || (depth == 1 && (entry.file_name() == "data" || entry.file_name() == "images"));
            walk(&path, depth + 1, store, limits, count)?;
            continue;
        }
        let size = meta.len();
        if size > limits.file_bytes {
            return Err(too_big(path, size, limits));
        }
        count.bytes += size;
        if count.bytes > limits.ufo_bytes {
            return Err(IoError::LimitExceeded {
                path: dir.to_path_buf(),
                what: "the total size of the UFO in bytes",
                actual: count.bytes,
                limit: limits.ufo_bytes,
            });
        }
    }
    Ok(())
}

/// The names in a folder, exactly as the file system lists them. A non-UTF-8 name comes back
/// lossy (with U+FFFD): it is still listed as unlisted, and a plist naming the lossy form
/// makes norad open a file that does not exist, which fails the load.
fn entries(dir: &Path) -> Result<BTreeSet<String>, IoError> {
    let mut out = BTreeSet::new();
    for entry in std::fs::read_dir(dir).map_err(|e| IoError::io(dir, &e))? {
        let entry = entry.map_err(|e| IoError::io(dir, &e))?;
        out.insert(entry.file_name().to_string_lossy().into_owned());
    }
    Ok(out)
}

fn read(path: &Path) -> Result<Vec<u8>, IoError> {
    std::fs::read(path).map_err(|e| IoError::io(path, &e))
}

/// Reads a property list and checks it as [`check_xml`] does.
fn read_plist(path: &Path) -> Result<Vec<u8>, IoError> {
    let bytes = read(path)?;
    let root = check_xml(path, &bytes)?;
    // With any other root element plist would go on to read the file as its old text format.
    if !["plist", "dict", "array"].contains(&root.as_str()) {
        return Err(IoError::Malformed {
            path: path.to_path_buf(),
            message: "not an XML property list: the root element is not <plist>".into(),
        });
    }
    Ok(bytes)
}

/// Checks a `.glif` file before it is written at `path`, as [`check_ufo`] checks it when it is
/// read.
pub(crate) fn check_glif(path: &Path, bytes: &[u8], limits: Limits) -> Result<(), IoError> {
    let size = bytes.len() as u64;
    if size > limits.file_bytes {
        return Err(too_big(path.to_path_buf(), size, limits));
    }
    check_xml(path, bytes).map(|_| ())
}

fn too_big(path: PathBuf, size: u64, limits: Limits) -> IoError {
    IoError::LimitExceeded {
        path,
        what: "the file size in bytes",
        actual: size,
        limit: limits.file_bytes,
    }
}

/// Reads `bytes` as XML in a loop, keeping only a counter, and refuses elements nested deeper
/// than [`MAX_XML_DEPTH`]. Returns the name of the root element, without a namespace prefix.
///
/// `path` is for the error. What this function cannot read is refused too: the parsers after it
/// must not find nesting it did not see. A `DOCTYPE` may not hold declarations: no file of a
/// font needs them, and none of the parsers here reads them, so a text that uses one would
/// lose it without a word.
pub(crate) fn check_xml(path: &Path, bytes: &[u8]) -> Result<String, IoError> {
    let malformed = |message: String| IoError::Malformed {
        path: path.to_path_buf(),
        message,
    };
    let mut reader = quick_xml::Reader::from_reader(bytes);
    let mut root = None;
    let mut depth = 0_u64;
    loop {
        let event = reader
            .read_event()
            .map_err(|e| malformed(format!("not valid XML: {}", crate::error::chain(&e))))?;
        let level = match &event {
            Event::Start(_) => {
                depth += 1;
                depth
            }
            Event::Empty(_) => depth + 1,
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                continue;
            }
            Event::DocType(text) if text.contains(['[', '<', '>']) => {
                return Err(malformed(
                    "a DOCTYPE that holds declarations is not supported".into(),
                ));
            }
            Event::Text(text) if root.is_none() && !text.trim_ascii().is_empty() => break,
            Event::CData(_) | Event::GeneralRef(_) if root.is_none() => break,
            Event::Eof => break,
            _ => continue,
        };
        if level > MAX_XML_DEPTH {
            return Err(IoError::LimitExceeded {
                path: path.to_path_buf(),
                what: "the nesting of XML elements",
                actual: level,
                limit: MAX_XML_DEPTH,
            });
        }
        if let (None, Event::Start(element) | Event::Empty(element)) = (&root, &event) {
            root = Some(element.local_name().as_ref().to_owned());
        }
    }
    root.ok_or_else(|| malformed("not an XML file".into()))
}

/// The `(key, string)` pairs of a plist that must be a dictionary of strings
/// (`contents.plist`) or an array of two-string arrays (`layercontents.plist`).
fn string_pairs(path: &Path) -> Result<Vec<(String, String)>, IoError> {
    let invalid = |message: &str| IoError::Malformed {
        path: path.to_path_buf(),
        message: message.to_owned(),
    };
    let bytes = read_plist(path)?;
    let value =
        plist::Value::from_reader_xml(bytes.as_slice()).map_err(|e| IoError::Malformed {
            path: path.to_path_buf(),
            message: crate::error::chain(&e),
        })?;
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

/// Checks a name listed in `file`: a plain name ([`check_name`]), an existing entry of its
/// folder byte for byte, and not listed before (ignoring case, as Windows does).
fn checked_entry(
    file: &Path,
    name: &str,
    present: &BTreeSet<String>,
    used: &mut BTreeSet<String>,
) -> Result<(), IoError> {
    check_name(name).map_err(|reason| outside(file, &format!("{name:?}: {reason}")))?;
    if !present.contains(name) {
        return Err(IoError::InvalidField {
            path: file.to_path_buf(),
            message: format!("{name:?} is not an entry of its folder (names must match exactly)"),
        });
    }
    if !used.insert(name.to_lowercase()) {
        return Err(IoError::InvalidField {
            path: file.to_path_buf(),
            message: format!("{name:?} is listed more than once"),
        });
    }
    Ok(())
}

/// Checks one file or folder name from an untrusted file: a single, plain path component
/// that cannot point outside its folder, reach the network, open a device or alias another
/// name on Windows.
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
    // Windows drops trailing dots and spaces, so `a.glif.` opens `a.glif`.
    if name.ends_with(['.', ' ']) {
        return Err("a trailing dot or space is not allowed");
    }
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let device = stem.to_uppercase();
    // `COM¹`–`COM³` and `LPT¹`–`LPT³` are device names too.
    let digit = |n: &str| {
        let mut chars = n.chars();
        matches!(
            (chars.next(), chars.next()),
            (Some('0'..='9' | '¹' | '²' | '³'), None)
        )
    };
    let numbered = |prefix: &str| device.strip_prefix(prefix).is_some_and(digit);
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
            ".hidden",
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
            "COM¹",
            "lpt³.glif",
            "CONIN$",
            "aux .glif",
            "a\u{0}b",
            "a.glif.",
            "a.glif ",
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

    #[test]
    fn check_xml_names_the_root_and_refuses_what_it_cannot_follow() {
        let check = |text: &str| check_xml(Path::new("x.plist"), text.as_bytes());
        for (text, root) in [
            ("<plist/>", "plist"),
            (
                "\u{FEFF}<?xml version=\"1.0\"?>\n<a:glyph></a:glyph>",
                "glyph",
            ),
            (
                "<!DOCTYPE plist PUBLIC \"-//Apple//DTD\" \"http://x/y.dtd\">\n<plist>&#1;</plist>",
                "plist",
            ),
            ("<!-- <b> --><a>x &amp; <![CDATA[<b>]]></a>", "a"),
        ] {
            assert_eq!(check(text).unwrap(), root, "{text}");
        }
        for text in [
            "",
            "  ",
            "bplist00",
            "{ a = b; }",
            "x<a/>",
            "&lt;<a/>",
            "<![CDATA[x]]><a/>",
            "<a><b></a>",
            "</a>",
            "<a",
            "<a>&</a>",
            // Parsers can disagree on where the last ones end.
            "<!DOCTYPE a [<!ENTITY e \"x\">]><a/>",
            "<!DOCTYPE \"?><a>\"><a/>",
            "<!DOCTYPE '<a>->'<a/>",
        ] {
            let error = check(text).unwrap_err();
            assert_eq!(error.code(), "E_UFO_MALFORMED", "{text}: {error}");
        }
        assert!(check_xml(Path::new("x"), b"<a>\xFF</a>").is_err());
    }

    #[test]
    fn an_empty_element_counts_as_a_level() {
        let limit = usize::try_from(MAX_XML_DEPTH).unwrap();
        let nested = |n: usize| format!("{}<b/>{}", "<a>".repeat(n), "</a>".repeat(n));
        let path = Path::new("x.glif");
        check_xml(path, nested(limit - 1).as_bytes()).unwrap();
        let error = check_xml(path, nested(limit).as_bytes()).unwrap_err();
        assert_eq!(error.code(), "E_LIMIT_EXCEEDED", "{error}");
        // Elements side by side do not add up.
        let wide = format!("<a>{}</a>", "<b></b><c/>".repeat(limit));
        check_xml(path, wide.as_bytes()).unwrap();
    }

    fn scratch(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tf-io-limits-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("glyphs")).unwrap();
        dir
    }

    fn plist(body: &str) -> String {
        format!("<?xml version=\"1.0\"?><plist version=\"1.0\">{body}</plist>")
    }

    /// `glyphs/contents.plist` naming `files` (the glyph names are `g0`, `g1`, …), and the
    /// `.glif` files themselves.
    fn write_glyphs(dir: &Path, files: &[&str]) {
        let entries: String = files
            .iter()
            .enumerate()
            .map(|(i, f)| format!("<key>g{i}</key><string>{f}</string>"))
            .collect();
        std::fs::write(
            dir.join("glyphs/contents.plist"),
            plist(&format!("<dict>{entries}</dict>")),
        )
        .unwrap();
        for file in files {
            std::fs::write(dir.join("glyphs").join(file), "<glyph/>").unwrap();
        }
    }

    /// A file name that is not Unicode; `None` where the file system refuses one (macOS).
    fn non_unicode_name() -> Option<std::ffi::OsString> {
        #[cfg(windows)]
        let name = {
            use std::os::windows::ffi::OsStringExt;
            Some(std::ffi::OsString::from_wide(&[0xD800, u16::from(b'x')]))
        };
        #[cfg(target_os = "linux")]
        let name = {
            use std::os::unix::ffi::OsStringExt;
            Some(std::ffi::OsString::from_vec(vec![0xFF, b'x']))
        };
        #[cfg(not(any(windows, target_os = "linux")))]
        let name = None;
        name
    }

    #[test]
    fn unlisted_layer_files_are_returned_even_with_non_unicode_names() {
        let dir = scratch("unlisted");
        write_glyphs(&dir, &["a.glif"]);
        std::fs::write(dir.join("glyphs/layerinfo.plist"), plist("<dict/>")).unwrap();
        std::fs::write(dir.join("glyphs/stray.glif"), "x").unwrap();
        let mut expected = vec!["glyphs/stray.glif".to_owned()];
        if let Some(name) = non_unicode_name() {
            std::fs::write(dir.join("glyphs").join(name), "x").unwrap();
            expected.push("glyphs/\u{FFFD}x".to_owned());
        }
        assert_eq!(check_ufo(&dir, LIMITS).unwrap(), expected);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn roomy() -> Limits {
        Limits {
            file_bytes: 1 << 20,
            ufo_bytes: 1 << 20,
            glyphs_per_layer: 3,
            layers: 2,
            entries: 100,
            depth: 3,
        }
    }

    fn assert_refused(dir: &Path, limits: Limits, code: &str, needle: &str) {
        let error = check_ufo(dir, limits).unwrap_err();
        assert_eq!(error.code(), code, "{error}");
        assert!(
            error.to_string().contains(needle),
            "{error} lacks {needle:?}"
        );
    }

    #[test]
    fn each_limit_is_enforced() {
        let dir = scratch("each");
        write_glyphs(&dir, &["a.glif", "b.glif", "c.glif"]);
        std::fs::create_dir_all(dir.join("notes/a")).unwrap();
        check_ufo(&dir, roomy()).unwrap();
        for (limits, what) in [
            (
                Limits {
                    glyphs_per_layer: 2,
                    ..roomy()
                },
                "number of glyphs",
            ),
            (
                Limits {
                    file_bytes: 10,
                    ..roomy()
                },
                "file size",
            ),
            (
                Limits {
                    ufo_bytes: 10,
                    ..roomy()
                },
                "total size",
            ),
            (
                Limits {
                    entries: 4,
                    ..roomy()
                },
                "number of files and folders",
            ),
            (
                Limits {
                    depth: 2,
                    ..roomy()
                },
                "folder depth",
            ),
        ] {
            assert_refused(&dir, limits, "E_LIMIT_EXCEEDED", what);
        }
        let pairs: String = (0..3)
            .map(|i| format!("<array><string>l{i}</string><string>glyphs</string></array>"))
            .collect();
        std::fs::write(
            dir.join("layercontents.plist"),
            plist(&format!("<array>{pairs}</array>")),
        )
        .unwrap();
        assert_refused(&dir, roomy(), "E_LIMIT_EXCEEDED", "number of layers");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_name_must_be_an_existing_entry_used_once() {
        let dir = scratch("entries");
        // Two glyphs in one file: norad would parse it twice.
        write_glyphs(&dir, &["a.glif", "a.glif"]);
        assert_refused(&dir, LIMITS, "E_INVALID_FIELD", "more than once");
        write_glyphs(&dir, &["a.glif", "A.glif"]);
        // On Windows and macOS `A.glif` is the same file as `a.glif` (so it is not an entry
        // by its exact name); elsewhere it is a second file, listed again ignoring case.
        assert_refused(&dir, LIMITS, "E_INVALID_FIELD", "A.glif");
        std::fs::remove_dir_all(dir.join("glyphs")).unwrap();
        std::fs::create_dir(dir.join("glyphs")).unwrap();
        write_glyphs(&dir, &["a.glif"]);
        std::fs::write(
            dir.join("glyphs/contents.plist"),
            plist("<dict><key>a</key><string>missing.glif</string></dict>"),
        )
        .unwrap();
        assert_refused(&dir, LIMITS, "E_INVALID_FIELD", "not an entry");
        // Two layers in one folder.
        write_glyphs(&dir, &["a.glif"]);
        std::fs::write(
            dir.join("layercontents.plist"),
            plist(
                "<array><array><string>public.default</string><string>glyphs</string></array>\
                 <array><string>b</string><string>glyphs</string></array></array>",
            ),
        )
        .unwrap();
        assert_refused(&dir, LIMITS, "E_INVALID_FIELD", "more than once");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_top_level_name_that_differs_from_norads_only_in_case_is_refused() {
        let dir = scratch("case");
        write_glyphs(&dir, &["a.glif"]);
        std::fs::write(dir.join("FontInfo.plist"), plist("<dict/>")).unwrap();
        assert_refused(&dir, LIMITS, "E_INVALID_FIELD", "only in case");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn bad_names_in_the_stores_are_refused_at_load() {
        let dir = scratch("store");
        write_glyphs(&dir, &["a.glif"]);
        std::fs::create_dir_all(dir.join("data/com.example")).unwrap();
        std::fs::write(dir.join("data/com.example/ok.txt"), "x").unwrap();
        check_ufo(&dir, LIMITS).unwrap();
        // `con.txt` cannot be created through a normal Windows path; a verbatim one can.
        let store = std::fs::canonicalize(dir.join("data/com.example")).unwrap();
        std::fs::write(store.join("con.txt"), "x").unwrap();
        assert_refused(&dir, LIMITS, "E_PATH_OUTSIDE_PROJECT", "device name");
        std::fs::remove_file(store.join("con.txt")).unwrap();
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
            write_glyphs(&dir, &[]);
            let _ = std::fs::remove_file(dir.join("layercontents.plist"));
            std::fs::write(dir.join(file), plist(body)).unwrap();
            let error = check_ufo(&dir, LIMITS).unwrap_err();
            assert_eq!(error.code(), "E_UFO_MALFORMED", "{body}: {error}");
        }
        std::fs::write(dir.join("layercontents.plist"), "not a plist").unwrap();
        let error = check_ufo(&dir, LIMITS).unwrap_err();
        assert_eq!(error.code(), "E_UFO_MALFORMED");
        assert!(error.to_string().contains("layercontents.plist"), "{error}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
