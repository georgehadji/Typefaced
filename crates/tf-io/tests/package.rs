//! `.typefaced` packages (M1 Step 11, gate G5): a single-UFO and a designspace project round
//! trip, an unchanged save gives the same bytes, the output is deterministic, `assets/` and
//! `ai/` bytes survive, and a newer `formatVersion` opens read-only. The malicious-archive
//! cases are unit tests in `src/package.rs` (they need small limits).

// A test binary: helpers outside `#[test]` functions unwrap too (clippy.toml covers tests only).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;

use common::rich::assert_code;
use common::{TempDir, copy_dir, files, min_ufo};
use tf_io::{FORMAT_VERSION, load_package, load_ufo, save_package};
use tf_model::{LayerId, ProjectFiles};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

const ID: &str = "0b6f2c4e-7d2a-4b8e-9f3c-1a2b3c4d5e6f";

const DESIGNSPACE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<designspace format="5.0">
  <axes>
    <axis tag="wght" name="Weight" minimum="100" maximum="900" default="400"/>
  </axes>
  <sources>
    <source filename="masters/Light.ufo" name="Light">
      <location>
        <dimension name="Weight" xvalue="400"/>
      </location>
    </source>
    <source filename="masters/Bold.ufo" name="Bold">
      <location>
        <dimension name="Weight" xvalue="900"/>
      </location>
    </source>
  </sources>
</designspace>
"#;

fn manifest(version: u32, entry: &str) -> Vec<u8> {
    format!(
        r#"{{"formatVersion":{version},"appVersion":"0.1.0","projectId":"{ID}","entry":"{entry}","note":"kept"}}"#
    )
    .into_bytes()
}

/// `assets/` and `ai/` files, in name order: a JSON log and a PNG-named file (stored on save).
fn kept_files() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("ai/log.json", b"{\"turns\":[]}".to_vec()),
        ("assets/scan.png", (0..=255).cycle().take(5000).collect()),
    ]
}

/// Writes a package as another tool might: `extra` entries first, then every file under
/// `project` in reverse order, deflated.
fn package(project: &Path, extra: &[(&str, Vec<u8>)], out: &Path) {
    let mut zip = ZipWriter::new(std::fs::File::create(out).unwrap());
    let entries = extra
        .iter()
        .map(|(n, b)| ((*n).to_owned(), b.clone()))
        .chain(files(project).into_iter().rev());
    for (name, bytes) in entries {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(&bytes).unwrap();
    }
    zip.finish().unwrap();
}

/// A package of the project under `dir/src` with a manifest and the kept files.
fn input(dir: &TempDir, version: u32, entry: &str) -> std::path::PathBuf {
    let mut extra = vec![("manifest.json", manifest(version, entry))];
    extra.extend(kept_files());
    let path = dir.join("in.typefaced");
    package(&dir.join("src"), &extra, &path);
    path
}

/// Checks G5's deterministic form: sorted names, no folder entries, the fixed timestamp, no
/// extra fields, PNG stored and the rest deflated.
fn assert_deterministic(path: &Path) {
    let mut archive = ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut names = Vec::new();
    for i in 0..archive.len() {
        let file = archive.by_index(i).unwrap();
        let name = file.name().unwrap().into_owned();
        assert_eq!(file.last_modified(), Some(DateTime::default()), "{name}");
        assert!(file.extra_data().is_none_or(|e| e.is_empty()), "{name}");
        let expected = if name.ends_with(".png") {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        assert_eq!(file.compression(), expected, "{name}");
        names.push(name);
    }
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);
    assert!(names.iter().all(|n| !n.ends_with('/')), "{names:?}");
}

/// Loads `input`, saves it twice and loads the result again: returns the saved bytes.
fn round_trip(dir: &TempDir, input: &Path) -> Vec<u8> {
    let (font, mut session) = load_package(input, &dir.join("work1")).unwrap();
    assert!(!session.read_only());
    let first = dir.join("first.typefaced");
    save_package(&font, &mut session, &first, false).unwrap();
    let bytes = std::fs::read(&first).unwrap();
    save_package(&font, &mut session, &first, false).unwrap();
    assert_eq!(
        std::fs::read(&first).unwrap(),
        bytes,
        "an unchanged save changed the package"
    );
    assert_deterministic(&first);

    let (again, mut session) = load_package(&first, &dir.join("work2")).unwrap();
    assert_eq!(again, font);
    let second = dir.join("second.typefaced");
    save_package(&again, &mut session, &second, false).unwrap();
    assert_eq!(
        std::fs::read(&second).unwrap(),
        bytes,
        "load and save is not a fixpoint"
    );
    bytes
}

#[test]
fn a_single_ufo_project_round_trips_with_its_kept_files() {
    let dir = TempDir::new("pkg-ufo");
    copy_dir(&min_ufo(), &dir.join("src/masters/min.ufo"));
    let input = input(&dir, 1, "masters/min.ufo");

    let (font, _) = load_package(&input, &dir.join("work0")).unwrap();
    let project = font.project();
    assert_eq!(project.id.as_deref(), Some(ID));
    let kept: Vec<(&str, Vec<u8>)> = project
        .files
        .iter()
        .map(|(k, v)| (k.as_str(), v.to_vec()))
        .collect();
    assert_eq!(kept, kept_files());
    let mut plain = font.clone();
    plain.set_project(ProjectFiles::default());
    assert_eq!(plain, load_ufo(&min_ufo()).unwrap().0);

    let bytes = round_trip(&dir, &input);
    let mut archive = ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut manifest = String::new();
    archive
        .by_name("manifest.json")
        .unwrap()
        .read_to_string(&mut manifest)
        .unwrap();
    assert!(manifest.contains("\"note\": \"kept\""), "{manifest}");
    assert!(archive.by_name("font.designspace").is_err());
}

#[test]
fn a_designspace_project_round_trips_and_an_edit_reaches_the_package() {
    let dir = TempDir::new("pkg-ds");
    let src = dir.join("src");
    for name in ["Light.ufo", "Bold.ufo"] {
        copy_dir(&min_ufo(), &src.join("masters").join(name));
    }
    std::fs::write(src.join("font.designspace"), DESIGNSPACE).unwrap();
    let input = input(&dir, 1, "font.designspace");
    round_trip(&dir, &input);

    let (mut font, mut session) = load_package(&input, &dir.join("work-edit")).unwrap();
    assert_eq!(font.sources().count(), 2);
    let id = font.glyphs().id_of("A").unwrap();
    let mut glyph = (**font.glyph(id).unwrap()).clone();
    Arc::make_mut(glyph.layers.get_mut(&LayerId(0)).unwrap()).width = 950.0;
    font.replace_glyph(id, Arc::new(glyph)).unwrap();
    let edited = dir.join("edited.typefaced");
    save_package(&font, &mut session, &edited, false).unwrap();
    let (reloaded, _) = load_package(&edited, &dir.join("work-reload")).unwrap();
    assert_eq!(reloaded, font);
}

#[test]
fn a_newer_format_opens_read_only_and_is_not_saved() {
    let dir = TempDir::new("pkg-newer");
    copy_dir(&min_ufo(), &dir.join("src/masters/min.ufo"));
    let input = input(&dir, FORMAT_VERSION + 1, "masters/min.ufo");
    let (font, mut session) = load_package(&input, &dir.join("work")).unwrap();
    assert!(session.read_only());
    assert_eq!(session.format_version(), FORMAT_VERSION + 1);
    let out = dir.join("out.typefaced");
    assert_code(
        save_package(&font, &mut session, &out, false),
        "E_READ_ONLY",
        "format version 2",
    );
    assert!(!out.exists());
}

#[test]
fn kept_files_outside_assets_and_ai_are_refused_on_save() {
    let dir = TempDir::new("pkg-kept");
    copy_dir(&min_ufo(), &dir.join("src/masters/min.ufo"));
    let input = input(&dir, 1, "masters/min.ufo");
    let (font, mut session) = load_package(&input, &dir.join("work")).unwrap();
    for name in ["notes.txt", "assets/../x", "assets\\x"] {
        let mut font = font.clone();
        let mut project = (**font.project()).clone();
        project.files.insert(name.to_owned(), Arc::from(&b"x"[..]));
        font.set_project(project);
        let out = dir.join("out.typefaced");
        assert_code(
            save_package(&font, &mut session, &out, false),
            "E_SAVE_FAILED",
            "not a plain path",
        );
        assert!(!out.exists());
    }
}

#[test]
fn a_save_never_writes_a_package_its_own_load_refuses() {
    let dir = TempDir::new("pkg-self");
    copy_dir(&min_ufo(), &dir.join("src/masters/min.ufo"));
    let input = input(&dir, 1, "masters/min.ufo");
    let (font, mut session) = load_package(&input, &dir.join("work")).unwrap();

    // A large repetitive asset deflates far beyond 100:1: the save stores it instead.
    let mut big = font.clone();
    let mut project = (**big.project()).clone();
    project
        .files
        .insert("assets/raw.bin".into(), Arc::from(vec![0_u8; 1 << 20]));
    big.set_project(project);
    let out = dir.join("big.typefaced");
    save_package(&big, &mut session, &out, false).unwrap();
    let mut archive = ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
    assert_eq!(
        archive.by_name("assets/raw.bin").unwrap().compression(),
        CompressionMethod::Stored
    );
    let (reloaded, _) = load_package(&out, &dir.join("work-big")).unwrap();
    assert_eq!(reloaded, big);

    // Two names that one file system folds into one.
    let mut clash = font.clone();
    let mut project = (**clash.project()).clone();
    for name in ["ai/Log.json", "ai/log.json"] {
        project.files.insert(name.into(), Arc::from(&b"x"[..]));
    }
    clash.set_project(project);
    assert_code(
        save_package(&clash, &mut session, &dir.join("clash.typefaced"), false),
        "E_SAVE_FAILED",
        "collides",
    );
}

#[test]
fn a_package_another_program_changed_is_not_overwritten_unless_forced() {
    let dir = TempDir::new("pkg-external");
    copy_dir(&min_ufo(), &dir.join("src/masters/min.ufo"));
    let input = input(&dir, 1, "masters/min.ufo");
    let (font, mut session) = load_package(&input, &dir.join("work")).unwrap();
    save_package(&font, &mut session, &input, false).unwrap();
    let mut changed = std::fs::read(&input).unwrap();
    changed.extend_from_slice(b"trailing bytes from another program");
    std::fs::write(&input, &changed).unwrap();
    assert_code(
        save_package(&font, &mut session, &input, false),
        "E_EXTERNAL_CHANGE",
        "in.typefaced",
    );
    assert_eq!(std::fs::read(&input).unwrap(), changed);
    save_package(&font, &mut session, &input, true).unwrap();
    load_package(&input, &dir.join("work-again")).unwrap();
}
