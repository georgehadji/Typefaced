//! What a save owes the user: it says what the file does not hold, it refuses what a load would
//! refuse, and it never takes two masters for one.

// A test binary: helpers outside `#[test]` functions unwrap too (clippy.toml covers tests only).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{TempDir, files, min_ufo, needs_full_save, write_edited};
use proptest::prelude::*;
use tf_io::{IoError, Repository, load_designspace, load_ufo, save_designspace, save_ufo};
use tf_model::{Font, Glyph, GlyphLayer, LayerId, LibDict, LibValue, Name, SourceLayer};
use tf_ports::{FontRepository, Format, Loaded, Saved};

/// One master with a sparse layer, a location label, a variable font, two instances (one without
/// a name), a rule and a lib.
const ONE_MASTER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<designspace format="5.0">
  <axes>
    <axis tag="wght" name="Weight" minimum="100" maximum="900" default="400"/>
    <axis tag="opsz" name="Size" minimum="8" maximum="72" default="12"/>
  </axes>
  <labels>
    <label name="Poster">
      <location><dimension name="Weight" uservalue="850"/></location>
    </label>
  </labels>
  <rules>
    <rule name="heavy">
      <conditionset>
        <condition name="Weight" minimum="700" maximum="900"/>
      </conditionset>
      <sub name="A" with="O"/>
    </rule>
  </rules>
  <sources>
    <source filename="masters/Regular.ufo" name="Regular">
      <location><dimension name="Weight" xvalue="400"/></location>
    </source>
    <source filename="masters/Regular.ufo" name="Medium support" layer="support">
      <location><dimension name="Weight" xvalue="500"/></location>
    </source>
  </sources>
  <variable-fonts>
    <variable-font name="TestVF">
      <axis-subsets><axis-subset name="Weight"/></axis-subsets>
    </variable-font>
  </variable-fonts>
  <instances>
    <instance familyname="Test" stylename="Light" name="Test Light">
      <location><dimension name="Weight" xvalue="300"/></location>
    </instance>
    <instance familyname="Test" stylename="Bold">
      <location><dimension name="Weight" xvalue="700"/></location>
    </instance>
  </instances>
  <lib><dict><key>com.example.note</key><string>kept</string></dict></lib>
</designspace>
"#;

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

fn repository(dir: &TempDir) -> Repository {
    Repository::new(dir.join("work"), Some(dir.join("locks")), "0.1.0")
}

/// Saves `loaded` at `path`, as the format its extension names.
fn save_as(repo: &Repository, loaded: &Loaded, path: &Path) -> Saved {
    let format = match path.extension().unwrap().to_str().unwrap() {
        "ufo" => Format::Ufo,
        "designspace" => Format::Designspace,
        _ => Format::Typefaced,
    };
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    repo.save_as(
        Some(loaded.session),
        &loaded.font,
        format,
        text(path),
        false,
    )
    .unwrap()
}

/// `min.ufo` with a `support` layer, a file no program knows and a `.glif` name of its own.
fn master(path: &Path) {
    let mut font = norad::Font::load(min_ufo()).unwrap();
    let a = font.get_glyph("A").unwrap().clone();
    font.layers.new_layer("support").unwrap().insert_glyph(a);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    font.save(path).unwrap();
    std::fs::write(path.join("notes.txt"), "kept").unwrap();
    std::fs::rename(path.join("glyphs/O_.glif"), path.join("glyphs/odd.glif")).unwrap();
    let contents = path.join("glyphs/contents.plist");
    let listed = std::fs::read_to_string(&contents).unwrap();
    std::fs::write(&contents, listed.replace("O_.glif", "odd.glif")).unwrap();
}

/// A designspace with one master in `dir`.
fn one_master(dir: &Path) -> PathBuf {
    master(&dir.join("masters/Regular.ufo"));
    let path = dir.join("font.designspace");
    std::fs::write(&path, ONE_MASTER).unwrap();
    path
}

/// Adds `files` to the package at `path`.
fn add_to_package(path: &Path, files: &[(&str, &str)]) {
    let bytes = std::fs::File::options().read(true).write(true).open(path);
    let mut zip = zip::ZipWriter::new_append(bytes.unwrap()).unwrap();
    for (name, content) in files {
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(*name, options).unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

/// `font` with a glyph `name` in its default layer.
fn with_glyph(font: &Font, name: &str, data: GlyphLayer) -> Font {
    let mut font = font.clone();
    let mut glyph = Glyph::new(Name::new(name).unwrap());
    glyph.layers.insert(font.default_layer(), Arc::new(data));
    font.insert_glyph(Arc::new(glyph)).unwrap();
    font
}

/// `font` with the default layer of glyph `name` changed by `edit`.
fn edited(font: &Font, name: &str, edit: impl FnOnce(&mut GlyphLayer)) -> Font {
    let mut font = font.clone();
    let id = font.glyphs().id_of(name).unwrap();
    let mut glyph = (**font.glyph(id).unwrap()).clone();
    edit(Arc::make_mut(
        glyph.layers.get_mut(&font.default_layer()).unwrap(),
    ));
    font.replace_glyph(id, Arc::new(glyph)).unwrap();
    font
}

// ---- what a save leaves out ---------------------------------------------------------------

#[test]
fn a_designspace_saved_as_a_ufo_names_what_is_left_out() {
    let dir = TempDir::new("saves-ds");
    let repo = repository(&dir);
    let loaded = repo.load(text(&one_master(&dir.join("in")))).unwrap();
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);

    let out = dir.join("out.ufo");
    let saved = save_as(&repo, &loaded, &out);
    let expected = [
        "2 axes are not saved, because a .ufo cannot hold them: Weight, Size",
        "1 sparse master is not saved, because a .ufo cannot hold it: Medium support",
        "1 location label is not saved, because a .ufo cannot hold it: Poster",
        "1 variable font is not saved, because a .ufo cannot hold it: TestVF",
        "2 instances are not saved, because a .ufo cannot hold them: Test Light, Bold",
        "1 substitution rule is not saved, because a .ufo cannot hold it: heavy",
        "1 designspace lib entry is not saved, because a .ufo cannot hold it: com.example.note",
    ];
    assert_eq!(saved.warnings, expected);
    // What a UFO can hold is all there: unknown files, file names and layers.
    assert_eq!(std::fs::read(out.join("notes.txt")).unwrap(), b"kept");
    assert!(out.join("glyphs/odd.glif").is_file());
    assert!(out.join("glyphs.support/A_.glif").is_file());

    // The next save there has nothing to add, and a copy as a package lacks the same things.
    let again = repo.save(saved.session, &loaded.font, false).unwrap();
    assert!(again.is_empty(), "{again:?}");
    let converted = Loaded {
        session: saved.session,
        ..loaded
    };
    let packaged = save_as(&repo, &converted, &dir.join("out.typefaced"));
    assert_eq!(packaged.warnings.len(), expected.len());
    assert!(packaged.warnings[0].contains("this .typefaced package cannot hold"));
}

#[test]
fn a_package_saved_as_something_else_names_its_files() {
    let dir = TempDir::new("saves-package");
    let repo = repository(&dir);
    let mut ufo = dir.join("in/Regular.ufo");
    master(&ufo);
    for input in [&ufo.clone(), &one_master(&dir.join("in"))] {
        let package = dir.join("in.typefaced");
        let loaded = repo.load(text(input)).unwrap();
        let _ = std::fs::remove_file(&package);
        assert!(save_as(&repo, &loaded, &package).warnings.is_empty());
        let files: Vec<(String, String)> = (0..7)
            .map(|n| (format!("assets/{n}.txt"), n.to_string()))
            .collect();
        let files: Vec<(&str, &str)> = files.iter().map(|(a, b)| (&a[..], &b[..])).collect();
        add_to_package(&package, &files);

        let loaded = repo.load(text(&package)).unwrap();
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        ufo = dir.join(&format!("{}.ufo", loaded.session.0));
        let lost = "7 project files are not saved, because a .ufo cannot hold them: \
                    assets/0.txt, assets/1.txt, assets/2.txt, assets/3.txt, assets/4.txt and 2 more";
        let warnings = save_as(&repo, &loaded, &ufo).warnings;
        assert_eq!(warnings.last().unwrap(), lost);
        assert!(ufo.join("glyphs/odd.glif").is_file());
        // A copy of the package keeps everything.
        let copy = dir.join(&format!("{}.typefaced", loaded.session.0));
        assert!(save_as(&repo, &loaded, &copy).warnings.is_empty());
        assert_eq!(
            repo.load(text(&copy)).unwrap().font.project().files.len(),
            7
        );
        if loaded.font.designspace().is_some() {
            let designspace = dir.join("out/font.designspace");
            let warnings = save_as(&repo, &loaded, &designspace).warnings;
            assert_eq!(warnings, [lost.replace(".ufo", ".designspace")]);
        }
    }
}

#[test]
fn a_manifest_field_of_another_program_is_kept_or_named() {
    let dir = TempDir::new("saves-manifest");
    let repo = repository(&dir);
    let loaded = repo.load(text(&min_ufo())).unwrap();
    let plain = dir.join("plain.typefaced");
    save_as(&repo, &loaded, &plain);
    // The same package with one more field in the manifest.
    let package = dir.join("in.typefaced");
    let mut from = zip::ZipArchive::new(std::fs::File::open(&plain).unwrap()).unwrap();
    let mut to = zip::ZipWriter::new(std::fs::File::create(&package).unwrap());
    for index in 0..from.len() {
        let mut entry = from.by_index(index).unwrap();
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut bytes).unwrap();
        let name = entry.name().unwrap().into_owned();
        if name == "manifest.json" {
            let json = String::from_utf8(bytes).unwrap();
            bytes = json.replacen('{', r#"{"note": "kept","#, 1).into_bytes();
        }
        to.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        to.write_all(&bytes).unwrap();
    }
    to.finish().unwrap();

    let loaded = repo.load(text(&package)).unwrap();
    let copy = dir.join("copy.typefaced");
    assert!(save_as(&repo, &loaded, &copy).warnings.is_empty());
    let loaded = repo.load(text(&copy)).unwrap();
    assert_eq!(
        save_as(&repo, &loaded, &dir.join("out.ufo")).warnings,
        ["1 package manifest field is not saved, because a .ufo cannot hold it: note"]
    );
}

#[test]
fn a_conversion_that_loses_nothing_says_nothing() {
    let dir = TempDir::new("saves-quiet");
    let repo = repository(&dir);
    let ufo = dir.join("in/Regular.ufo");
    master(&ufo);
    let project = one_master(&dir.join("in"));
    for (input, outputs) in [
        (&ufo, &["a/out.ufo", "a/out.typefaced"][..]),
        (&project, &["b/out.designspace", "b/out.typefaced"]),
    ] {
        let mut loaded = repo.load(text(input)).unwrap();
        for output in outputs {
            let saved = save_as(&repo, &loaded, &dir.join(output));
            assert!(saved.warnings.is_empty(), "{output}: {:?}", saved.warnings);
            loaded = repo.load(text(&dir.join(output))).unwrap();
            assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
            let again = repo.save(loaded.session, &needs_full_save(&loaded.font), false);
            assert!(again.unwrap().is_empty(), "{output}");
        }
    }
}

#[test]
fn feature_code_with_windows_line_ends_is_the_same_document_before_and_after_a_save() {
    let dir = TempDir::new("saves-line-ends");
    let repo = repository(&dir);
    let ufo = dir.join("in/Regular.ufo");
    master(&ufo);
    let fea = ufo.join("features.fea");
    std::fs::write(&fea, "# a\r\n# b\r\r\n").unwrap();

    let loaded = repo.load(text(&ufo)).unwrap();
    assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    let source = loaded.font.source(loaded.font.default_source()).unwrap();
    assert_eq!(&*source.features, "# a\n# b\n");
    // Nothing changed, so nothing is written, and the document is resumed on the file.
    assert!(
        repo.save(loaded.session, &loaded.font, false)
            .unwrap()
            .is_empty()
    );
    assert_eq!(std::fs::read(&fea).unwrap(), b"# a\r\n# b\r\r\n");
    repo.close(repo.resume(text(&ufo), &loaded.font).unwrap());

    // A full save writes the file again.
    let edited = needs_full_save(&loaded.font);
    repo.save(loaded.session, &edited, false).unwrap();
    assert_eq!(std::fs::read(&fea).unwrap(), b"# a\n# b\n");
    repo.close(repo.resume(text(&ufo), &edited).unwrap());
}

#[test]
fn files_no_contents_plist_lists_are_named_when_they_open_and_when_they_go() {
    let dir = TempDir::new("saves-unlisted");
    let repo = repository(&dir);
    let project = one_master(&dir.join("in"));
    let folder = dir.join("in/masters/Regular.ufo/glyphs");
    std::fs::write(folder.join("stray.glif"), "stray").unwrap();
    std::fs::write(folder.join("stray.txt"), "stray").unwrap();

    let loaded = repo.load(text(&project)).unwrap();
    assert_eq!(loaded.warnings.len(), 2, "{:?}", loaded.warnings);
    let first = &loaded.warnings[0];
    assert!(
        first.contains("masters/Regular.ufo/glyphs/stray.glif is not in"),
        "{first}"
    );
    let gone = "2 files are not saved, because no contents.plist lists them: \
                masters/Regular.ufo/glyphs/stray.glif, masters/Regular.ufo/glyphs/stray.txt";
    // Package saved from the designspace: the files are left out of its first save.
    let packaged = save_as(&repo, &loaded, &dir.join("out.typefaced"));
    assert_eq!(packaged.warnings, [gone]);
    let as_ufo = save_as(&repo, &loaded, &dir.join("out.ufo"));
    assert_eq!(as_ufo.warnings.last().unwrap(), gone);

    // In place: an edit of one glyph leaves them alone, a full save drops them and says so.
    let widened = edited(&loaded.font, "A", |layer| layer.width = 1.0);
    assert!(
        repo.save(loaded.session, &widened, false)
            .unwrap()
            .is_empty()
    );
    assert!(folder.join("stray.txt").is_file());
    let renamed = needs_full_save(&widened);
    assert_eq!(repo.save(loaded.session, &renamed, false).unwrap(), [gone]);
    assert!(!folder.join("stray.txt").exists());
    let widened = edited(&renamed, "O", |layer| layer.width = 1.0);
    assert!(
        repo.save(loaded.session, &widened, false)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_number_no_save_can_write_is_named_when_it_opens() {
    let dir = TempDir::new("saves-numbers");
    let repo = repository(&dir);
    let ufo = dir.join("big.ufo");
    write_edited(&ufo, "fontinfo.plist", ">700<", ">3000000000<");
    let kerning = r#"<plist version="1.0"><dict><key>A</key><dict><key>O</key>
        <integer>-3000000000</integer><key>A</key><real>3000000000.5</real></dict></dict></plist>"#;
    std::fs::write(ufo.join("kerning.plist"), kerning).unwrap();

    let loaded = repo.load(text(&ufo)).unwrap();
    let path = ufo.display();
    let expected = [
        format!(
            "{path}: fontinfo.plist, capHeight: 3000000000 does not fit in 32 bits and is read \
             as 2147483647"
        ),
        format!(
            "{path}: kerning.plist, A O: -3000000000 does not fit in 32 bits and is read as \
             -2147483648"
        ),
    ];
    assert_eq!(loaded.warnings, expected);
    // The document holds what a save writes, so the two never differ without a word.
    let out = dir.join("out.ufo");
    save_as(&repo, &loaded, &out);
    let reopened = repo.load(text(&out)).unwrap();
    assert!(reopened.warnings.is_empty(), "{:?}", reopened.warnings);
    assert_eq!(reopened.font, loaded.font);
    assert!(repo.resume(text(&ufo), &loaded.font).is_ok());
}

// ---- what a save refuses ------------------------------------------------------------------

/// Names whose files norad would call after a Windows device.
const DEVICES: [&str; 8] = [
    "com0",
    "lpt0",
    "conin$",
    "conout$",
    "com¹",
    "lpt³.alt",
    "com1 ",
    "con .x",
];

fn assert_refused(result: Result<(), IoError>, needles: &[&str]) {
    let error = result.unwrap_err();
    assert_eq!(error.code(), "E_SAVE_FAILED", "{error}");
    for needle in needles {
        assert!(error.to_string().contains(needle), "{needle}: {error}");
    }
}

#[test]
fn a_glyph_whose_file_could_not_be_opened_again_is_refused_by_name() {
    let dir = TempDir::new("saves-devices");
    let (font, session) = load_ufo(&min_ufo()).unwrap();
    for name in DEVICES {
        let named = with_glyph(&font, name, GlyphLayer::default());
        let target = dir.join("out.ufo");
        let result = save_ufo(&named, &mut session.clone(), &target, false);
        let quoted = format!("{name:?}");
        assert_refused(
            result,
            &[&quoted, "Windows device name", "rename the glyph"],
        );
        assert!(files(dir.path()).is_empty(), "{name}");

        // As a layer the name is not the whole folder name, so it is fine.
        let mut layered = font.clone();
        let id = layered.default_source();
        let mut source = (**layered.source(id).unwrap()).clone();
        let layer = SourceLayer::new(LayerId(7), Name::new(name).unwrap());
        source.layers.push(layer);
        layered.replace_source(id, Arc::new(source)).unwrap();
        save_ufo(&layered, &mut session.clone(), &target, false).unwrap();
        let layers = &load_ufo(&target).unwrap().0;
        let source = layers.source(layers.default_source()).unwrap();
        assert_eq!(source.layers[1].name.as_str(), name);
        std::fs::remove_dir_all(&target).unwrap();
    }
    // A name from a file another program wrote keeps its file name.
    let odd = dir.join("odd.ufo");
    write_edited(
        &odd,
        "glyphs/contents.plist",
        "<key>O</key>",
        "<key>com0</key>",
    );
    let (font, mut session) = load_ufo(&odd).unwrap();
    save_ufo(&needs_full_save(&font), &mut session, &odd, false).unwrap();
    assert!(load_ufo(&odd).is_ok());
}

#[test]
fn the_hundred_and_first_glyph_with_one_file_name_is_refused() {
    let dir = TempDir::new("saves-clash");
    let (mut font, session) = load_ufo(&min_ufo()).unwrap();
    // Each of these characters becomes `_` in the file name.
    let special = [':', '?', '"', '(', ')', '[', ']', '*', '/', '+', '<'];
    let mut names = special
        .iter()
        .flat_map(|a| special.iter().map(move |b| format!("x{a}{b}")));
    for name in names.by_ref().take(100) {
        font = with_glyph(&font, &name, GlyphLayer::default());
    }
    let target = dir.join("out.ufo");
    save_ufo(&font, &mut session.clone(), &target, false).unwrap();
    assert_eq!(load_ufo(&target).unwrap().0.glyphs().len(), 106);

    let last = names.next().unwrap();
    let font = with_glyph(&font, &last, GlyphLayer::default());
    let quoted = format!("{last:?}");
    for mut session in [session, load_ufo(&target).unwrap().1] {
        let result = save_ufo(&font, &mut session, &dir.join("more.ufo"), false);
        assert_refused(result, &[&quoted, "x__.glif", "rename the glyph"]);
    }
}

#[test]
fn a_glyph_with_a_long_name_is_saved_more_than_once() {
    let dir = TempDir::new("saves-long");
    let (font, mut session) = load_ufo(&min_ufo()).unwrap();
    for name in ["a".repeat(300), "ж".repeat(150)] {
        let font = with_glyph(&font, &name, GlyphLayer::default());
        let target = dir.join("out.ufo");
        save_ufo(&font, &mut session, &target, false).unwrap();
        let font = edited(&font, &name, |layer| layer.width = 321.0);
        save_ufo(&font, &mut session, &target, false).unwrap();
        let (loaded, _) = load_ufo(&target).unwrap();
        let glyph = loaded.glyph(loaded.glyphs().id_of(&name).unwrap());
        assert_eq!(glyph.unwrap().layers[&loaded.default_layer()].width, 321.0);
    }
}

#[test]
fn what_is_over_a_load_limit_is_not_written() {
    let dir = TempDir::new("saves-limits");
    let (font, mut session) = load_ufo(&min_ufo()).unwrap();
    let target = dir.join("out.ufo");
    save_ufo(&font, &mut session, &target, false).unwrap();
    let before = files(dir.path());

    // A file over 16 MiB, and a lib nested deeper than a load follows; each in a save of one
    // glyph and in a full save.
    let long = |layer: &mut GlyphLayer| layer.note = Some("x".repeat(17 << 20));
    let deep = |layer: &mut GlyphLayer| {
        let mut value = LibValue::Integer(1);
        for _ in 0..130 {
            value = LibValue::Array(vec![value]);
        }
        layer.lib = Arc::new(LibDict::from_iter([("com.example.deep".to_owned(), value)]));
    };
    for (bad, needle) in [
        (edited(&font, "O", long), "over the limit"),
        (edited(&font, "O", deep), "nesting"),
    ] {
        for font in [needs_full_save(&bad), bad] {
            let result = save_ufo(&font, &mut session, &target, false);
            assert_refused(result, &["could not be opened again", "O_.glif", needle]);
            assert!(files(dir.path()) == before, "{needle}: the target changed");
        }
    }
}

// ---- masters ------------------------------------------------------------------------------

/// Windows and macOS cannot hold the two folders; `designspace.rs` tests two spellings there.
#[cfg(target_os = "linux")]
mod linux {
    use super::*;

    const TWO_MASTERS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<designspace format="5.0">
  <axes><axis tag="wght" name="Weight" minimum="100" maximum="900" default="400"/></axes>
  <sources>
    <source filename="masters/Bold.ufo" name="Light">
      <location><dimension name="Weight" xvalue="400"/></location>
    </source>
    <source filename="masters/bold.ufo" name="Bold">
      <location><dimension name="Weight" xvalue="900"/></location>
    </source>
  </sources>
</designspace>
"#;

    /// The project of [`TWO_MASTERS`] in `dir`, `bold.ufo` with a wider `A`.
    fn two_masters(dir: &Path) -> PathBuf {
        common::copy_dir(&min_ufo(), &dir.join("masters/Bold.ufo"));
        write_edited(
            &dir.join("masters/bold.ufo"),
            "glyphs/A_.glif",
            "advance width=\"",
            "advance width=\"1",
        );
        let path = dir.join("font.designspace");
        std::fs::write(&path, TWO_MASTERS).unwrap();
        path
    }

    #[test]
    fn two_masters_that_differ_only_in_case_stay_two() {
        let dir = TempDir::new("saves-case");
        let repo = repository(&dir);
        let loaded = repo.load(text(&two_masters(&dir.join("in")))).unwrap();
        assert_eq!(loaded.font.sources().count(), 2);
        let [warning] = &loaded.warnings[..] else {
            panic!("{:?}", loaded.warnings)
        };
        assert!(
            warning.contains("masters/Bold.ufo and masters/bold.ufo differ only in case"),
            "{warning}"
        );
        assert!(warning.contains("Windows"), "{warning}");

        // Each is saved to its own folder.
        let widths = |folder: &str| {
            ["Bold.ufo", "bold.ufo"].map(|name| {
                let (font, _) = load_ufo(&dir.join(folder).join(name)).unwrap();
                let id = font.glyphs().id_of("A");
                let id = id.or(font.glyphs().id_of("Renamed")).unwrap();
                font.glyph(id).unwrap().layers[&font.default_layer()].width
            })
        };
        let before = widths("in/masters");
        assert_ne!(before[0], before[1]);
        save_as(&repo, &loaded, &dir.join("out/font.designspace"));
        repo.save(loaded.session, &needs_full_save(&loaded.font), false)
            .unwrap();
        assert_eq!(widths("out/masters"), before);
        assert_eq!(widths("in/masters"), before);

        // A package is for every system: its names may not differ only in case.
        let package = dir.join("out.typefaced");
        let format = Format::Typefaced;
        let refused = repo.save_as(
            Some(loaded.session),
            &loaded.font,
            format,
            text(&package),
            false,
        );
        assert_eq!(refused.unwrap_err().code, "E_SAVE_FAILED");
    }
}

#[test]
fn a_master_cannot_be_renamed_by_its_case_alone() {
    let dir = TempDir::new("saves-moved");
    let path = one_master(&dir.join("in"));
    let (mut font, mut session) = load_designspace(&path).unwrap();
    let mut designspace = (**font.designspace().unwrap()).clone();
    designspace.masters[0].filename = "masters/regular.ufo".into();
    font.set_designspace(Some(designspace)).unwrap();
    // On Linux the saved project would name a UFO that does not exist.
    let result = save_designspace(&font, &mut session, &path, false);
    assert_refused(result, &["masters/regular.ufo", "cannot move a UFO"]);
}

// ---- every font that saves loads again ------------------------------------------------------

/// Names that are hard to turn into file names.
fn hard_name() -> impl Strategy<Value = String> {
    let stem = prop::sample::select(vec![
        "com", "COM", "lpt", "con", "conin$", "nul", "aux", "a", "A", ".", "..", " ", "é", "É",
        "e\u{301}", "¹", "x(", "glyphs", "contents",
    ]);
    let end = prop::sample::select(vec![
        "", "0", "1", "9", "²", ".", " ", ".alt", ":", "/", "\\", "_", "01", "|", "ß", "İ",
    ]);
    prop_oneof![
        8 => (stem, end).prop_map(|(stem, end)| format!("{stem}{end}")),
        1 => (200..300_usize).prop_map(|n| "x".repeat(n)),
        1 => "\\PC{1,4}",
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn every_font_that_saves_loads_again(
        glyphs in prop::collection::btree_set(hard_name(), 1..30),
        layers in prop::collection::btree_set(hard_name(), 0..5),
        depth in 0..140_usize,
    ) {
        let dir = TempDir::new("saves-any");
        let (mut font, mut session) = load_ufo(&min_ufo()).unwrap();
        let id = font.default_source();
        let mut source = (**font.source(id).unwrap()).clone();
        for (n, name) in (1..).zip(&layers) {
            source.layers.push(SourceLayer::new(LayerId(n), Name::new(name).unwrap()));
        }
        let mut value = LibValue::Integer(1);
        for _ in 0..depth {
            value = LibValue::Array(vec![value]);
        }
        Arc::make_mut(&mut source.lib).insert("com.example.deep".into(), value);
        let ids: Vec<LayerId> = source.layers.iter().map(|layer| layer.id).collect();
        prop_assume!(font.replace_source(id, Arc::new(source)).is_ok());
        for (n, name) in glyphs.iter().enumerate() {
            let mut glyph = Glyph::new(Name::new(name).unwrap());
            for layer in ids.iter().skip(n % ids.len()) {
                glyph.layers.insert(*layer, Arc::default());
            }
            let _ = font.insert_glyph(Arc::new(glyph));
        }
        let target = dir.join("out.ufo");
        match save_ufo(&font, &mut session, &target, false) {
            Ok(()) => {
                let loaded = load_ufo(&target);
                prop_assert!(loaded.is_ok(), "{}", loaded.unwrap_err());
                prop_assert_eq!(loaded.unwrap().0.glyphs().len(), font.glyphs().len());
            }
            Err(error) => {
                prop_assert_eq!(error.code(), "E_SAVE_FAILED", "{}", error);
                prop_assert!(!target.exists());
            }
        }
    }
}
