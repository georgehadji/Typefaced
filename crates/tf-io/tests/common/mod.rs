//! Shared helpers for the `tf-io` tests: temporary folders and the G1 round-trip checks
//! (a) lossless against norad's own save, (b) fixpoint, (c) semantic, (d) loss report.

#![allow(dead_code)] // Each test binary uses a different subset.

pub mod rich;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use tf_io::{load_designspace, load_ufo, save_designspace, save_ufo};

/// A folder under the system temp dir, removed on drop.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(label: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("tf-io-{label}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn join(&self, part: &str) -> PathBuf {
        self.0.join(part)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `font` with glyph `A` renamed: a change only a full save writes (an unchanged in-place
/// save writes nothing, M1 Step 12).
pub fn needs_full_save(font: &tf_model::Font) -> tf_model::Font {
    let mut font = font.clone();
    let id = font.glyphs().id_of("A").unwrap();
    let mut glyph = (**font.glyph(id).unwrap()).clone();
    glyph.name = tf_model::Name::new("Renamed").unwrap();
    font.replace_glyph(id, std::sync::Arc::new(glyph)).unwrap();
    font
}

/// The committed fixture `tests/fixtures/min.ufo`.
pub fn min_ufo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/min.ufo")
}

/// Writes `min.ufo` to `input`, with the first `from` in `file` replaced by `to`.
pub fn write_edited(input: &Path, file: &str, from: &str, to: &str) {
    copy_dir(&min_ufo(), input);
    let path = input.join(file);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains(from), "{file}: {from}");
    std::fs::write(&path, text.replacen(from, to, 1)).unwrap();
}

/// Copies a folder tree.
pub fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// Every file under `root`: `/`-separated relative path → bytes.
pub fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let rel = path.strip_prefix(root).unwrap();
                let key: Vec<_> = rel.iter().map(|c| c.to_string_lossy()).collect();
                out.insert(key.join("/"), std::fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

/// The paths whose bytes differ, or that only one side has.
pub fn differing(a: &BTreeMap<String, Vec<u8>>, b: &BTreeMap<String, Vec<u8>>) -> Vec<String> {
    let keys: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    keys.into_iter()
        .filter(|k| a.get(*k) != b.get(*k))
        .cloned()
        .collect()
}

/// What the G1 run found for one UFO.
#[derive(Debug, Default)]
pub struct G1Report {
    /// norad loads the UFO but cannot save it; (a) is skipped and this is the reason.
    pub baseline_save_failed: Option<String>,
    /// Files tf-io writes that norad does not (unknown top-level files kept from the input).
    pub kept_extra_files: Vec<String>,
    /// (d): every difference between the tf-io output and the input.
    pub losses: Vec<String>,
}

/// Runs G1 (a), (b), (c) and (d) on `input`; panics with a message when (a), (b) or (c)
/// fails. `scratch` is an empty folder.
pub fn check_g1(input: &Path, scratch: &Path) -> G1Report {
    // tf-io save of a tf-io load.
    let first = scratch.join("tf-first.ufo");
    let (font, mut session) = load_ufo(input).unwrap();
    let unlisted = session.unlisted_files().to_vec();
    save_ufo(&font, &mut session, &first, false).unwrap();
    let report = check_output(input, &first, &unlisted, &scratch.join("norad.ufo"));

    // (b) fixpoint: load + save of the output gives the same bytes.
    let second = scratch.join("tf-second.ufo");
    let (font, mut session) = load_ufo(&first).unwrap();
    save_ufo(&font, &mut session, &second, false).unwrap();
    let diff = differing(&files(&first), &files(&second));
    assert!(diff.is_empty(), "G1(b) {}: {diff:?}", input.display());
    report
}

/// G1 (a), (c) and (d) of one UFO that tf-io saved from `input` to `first`; `unlisted` are
/// the layer-folder files the load reported, `baseline` an unused path for norad's own save.
pub fn check_output(input: &Path, first: &Path, unlisted: &[String], baseline: &Path) -> G1Report {
    let mut report = G1Report::default();
    let original = norad::Font::load(input).unwrap();
    let first_files = files(first);

    // (a) lossless: byte-identical to norad's own save of the same input.
    match original.save(baseline) {
        Ok(()) => {
            let baseline_files = files(baseline);
            let ours: BTreeMap<String, Vec<u8>> = first_files
                .iter()
                .filter(|(k, _)| baseline_files.contains_key(*k))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            let diff = differing(&baseline_files, &ours);
            assert!(diff.is_empty(), "G1(a) {}: {diff:?}", input.display());
        }
        Err(e) => report.baseline_save_failed = Some(error_chain(&e)),
    }
    let input_files = files(input);
    let baseline_set: BTreeSet<String> = if report.baseline_save_failed.is_none() {
        files(baseline).into_keys().collect()
    } else {
        BTreeSet::new()
    };
    if report.baseline_save_failed.is_none() {
        for (path, bytes) in &first_files {
            if !baseline_set.contains(path) {
                assert_eq!(
                    input_files.get(path),
                    Some(bytes),
                    "kept file {path} changed"
                );
                report.kept_extra_files.push(path.clone());
            }
        }
    }

    // (c) semantic: norad reads the output equal to the input, minus what every norad save
    // changes (the `metainfo.plist` creator) and what tf-io drops on purpose
    // (`public.objectLibs` left in `lib.plist`, which no object owns).
    let mut expected = original;
    expected.lib.remove("public.objectLibs");
    let reloaded = norad::Font::load(first).unwrap();
    let creator = (expected.meta.creator.clone(), reloaded.meta.creator.clone());
    expected.meta = reloaded.meta.clone();
    assert!(reloaded == expected, "G1(c) {}", input.display());

    // (d) loss report: output against input.
    report.losses = loss_report(&input_files, &first_files);
    for path in unlisted {
        assert!(
            !first_files
                .keys()
                .any(|k| k == path || k.starts_with(&format!("{path}/"))),
            "unlisted {path} was written"
        );
        report.losses.push(format!(
            "{path}: in a layer folder but not in contents.plist, dropped"
        ));
    }
    if creator.0 != creator.1 {
        report.losses.push(format!(
            "metainfo.plist: creator {:?} -> {:?}",
            creator.0, creator.1
        ));
    }
    report
}

/// G1 on a designspace project: tf-io loads `input` and saves it into `scratch/first`.
/// The designspace file must keep its bytes (M1 deviation 19); every UFO passes (a), (c) and
/// (d) as in [`check_output`]; a second load and save is a byte fixpoint (b). Returns the (d)
/// differences, each prefixed with its UFO's `filename`.
pub fn check_g1_designspace(input: &Path, scratch: &Path) -> Vec<String> {
    let name = input.file_name().unwrap();
    let first = scratch.join("first").join(name);
    std::fs::create_dir_all(first.parent().unwrap()).unwrap();
    let (font, mut session) = load_designspace(input).unwrap();
    save_designspace(&font, &mut session, &first, false).unwrap();
    assert!(
        std::fs::read(&first).unwrap() == std::fs::read(input).unwrap(),
        "G1(a) {}: the designspace file changed",
        input.display()
    );

    let mut losses = Vec::new();
    for (id, _) in font.sources() {
        let (filename, ufo) = session.ufo(id).unwrap();
        let baseline = scratch.join("norad").join(filename);
        std::fs::create_dir_all(baseline.parent().unwrap()).unwrap();
        let report = check_output(
            &input.parent().unwrap().join(filename),
            &first.parent().unwrap().join(filename),
            &[],
            &baseline,
        );
        assert!(ufo.unlisted_files().is_empty());
        if let Some(reason) = report.baseline_save_failed {
            losses.push(format!("{filename}: norad cannot save it: {reason}"));
        }
        losses.extend(report.losses.iter().map(|l| format!("{filename}: {l}")));
    }

    let second = scratch.join("second").join(name);
    std::fs::create_dir_all(second.parent().unwrap()).unwrap();
    let (font, mut session) = load_designspace(&first).unwrap();
    save_designspace(&font, &mut session, &second, false).unwrap();
    let diff = differing(
        &files(first.parent().unwrap()),
        &files(second.parent().unwrap()),
    );
    assert!(diff.is_empty(), "G1(b) {}: {diff:?}", input.display());
    losses
}

/// The source chain of an error, joined with `: `.
pub fn error_chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

/// G1(d): file set, plist key paths per file and XML comments, output against input.
pub fn loss_report(
    input: &BTreeMap<String, Vec<u8>>,
    output: &BTreeMap<String, Vec<u8>>,
) -> Vec<String> {
    let mut losses = Vec::new();
    for path in input.keys().filter(|k| !output.contains_key(*k)) {
        losses.push(format!("file dropped: {path}"));
    }
    for path in output.keys().filter(|k| !input.contains_key(*k)) {
        losses.push(format!("file added: {path}"));
    }
    for (path, before) in input {
        let Some(after) = output.get(path) else {
            continue;
        };
        if path.ends_with(".plist") {
            let (old, new) = (plist_keys(before), plist_keys(after));
            for key in old.difference(&new) {
                losses.push(format!("{path}: key dropped: {key}"));
            }
            for key in new.difference(&old) {
                losses.push(format!("{path}: key added: {key}"));
            }
        }
        if path.ends_with(".plist") || path.ends_with(".glif") {
            let (old, new) = (comments(before), comments(after));
            if old != new {
                losses.push(format!("{path}: XML comments {old} -> {new}"));
            }
        }
    }
    losses
}

fn comments(bytes: &[u8]) -> usize {
    bytes.windows(4).filter(|w| w == b"<!--").count()
}

/// Every key path in a plist file (`a/b`, arrays as `a/[]/b`).
fn plist_keys(bytes: &[u8]) -> BTreeSet<String> {
    fn walk(value: &plist::Value, prefix: &str, out: &mut BTreeSet<String>) {
        match value {
            plist::Value::Dictionary(dict) => {
                for (key, value) in dict {
                    let path = format!("{prefix}{key}");
                    out.insert(path.clone());
                    walk(value, &format!("{path}/"), out);
                }
            }
            plist::Value::Array(items) => {
                for item in items {
                    walk(item, &format!("{prefix}[]/"), out);
                }
            }
            _ => {}
        }
    }
    let mut out = BTreeSet::new();
    match plist::Value::from_reader(std::io::Cursor::new(bytes)) {
        Ok(value) => walk(&value, "", &mut out),
        Err(e) => {
            out.insert(format!("<unreadable plist: {e}>"));
        }
    }
    out
}

/// Creates a file link; `false` when the OS refuses (Windows asks for a privilege).
pub fn link_file(target: &Path, link: &Path) -> bool {
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(target, link).is_ok();
    #[cfg(not(windows))]
    let made = std::os::unix::fs::symlink(target, link).is_ok();
    made
}

/// Creates a directory link (a junction on Windows, a symlink elsewhere). Without one a test
/// is skipped locally but fails in CI, so a green CI run proves the link checks.
pub fn link_dir(target: &Path, link: &Path) -> bool {
    #[cfg(windows)]
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .output()
        .is_ok_and(|out| out.status.success());
    #[cfg(not(windows))]
    let made = std::os::unix::fs::symlink(target, link).is_ok();
    assert!(
        made || std::env::var_os("CI").is_none(),
        "CI must allow directory links"
    );
    made
}
