//! `Repository`, `tf-io`'s `FontRepository` (M1 Step 13): load by extension, save in
//! place, save-as between UFO, designspace and `.typefaced`, `E_TARGET_EXISTS`, closing a
//! package session deletes its work folder.

// A test binary: helpers outside `#[test]` functions unwrap too (clippy.toml covers tests only).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::Path;

use common::{TempDir, copy_dir, min_ufo, write_edited};
use tf_io::{Repository, load_ufo};
use tf_model::{Font, ProjectFiles};
use tf_ports::{FontRepository, Format};

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

/// `font` without its project files (a package adds its id).
fn plain(font: &Font) -> Font {
    let mut font = font.clone();
    font.set_project(ProjectFiles::default());
    font
}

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

#[test]
fn a_ufo_goes_to_a_package_and_back() {
    let dir = TempDir::new("repo-ufo");
    let ufo = dir.join("min.ufo");
    copy_dir(&min_ufo(), &ufo);
    let repo = Repository::new(dir.join("work"), Some(dir.join("locks")), "0.1.0");
    let loaded = repo.load(text(&ufo)).unwrap();
    assert!(!loaded.read_only);
    repo.save(loaded.session, &loaded.font, false).unwrap();

    let package = dir.join("min.typefaced");
    let to_package = |session| {
        repo.save_as(
            Some(session),
            &loaded.font,
            Format::Typefaced,
            text(&package),
            false,
        )
    };
    let packaged = to_package(loaded.session).unwrap().session;
    assert_ne!(packaged, loaded.session);
    assert_eq!(
        to_package(loaded.session).unwrap_err().code,
        "E_TARGET_EXISTS"
    );

    let reopened = repo.load(text(&package)).unwrap();
    assert_eq!(plain(&reopened.font), loaded.font);
    assert!(reopened.font.project().id.is_some());
    let work = std::fs::read_dir(dir.join("work")).unwrap().count();
    assert_eq!(work, 2, "one work folder per package session");

    let back = dir.join("back.ufo");
    repo.save_as(
        Some(reopened.session),
        &reopened.font,
        Format::Ufo,
        text(&back),
        false,
    )
    .unwrap();
    assert_eq!(load_ufo(&back).unwrap().0, loaded.font);
    // The UFO kept its glyph file names (G10).
    assert!(back.join("glyphs/A_.glif").is_file());

    repo.close(reopened.session);
    repo.close(packaged);
    assert_eq!(std::fs::read_dir(dir.join("work")).unwrap().count(), 0);
}

#[test]
fn a_designspace_goes_to_a_package_but_not_to_one_ufo() {
    let dir = TempDir::new("repo-ds");
    for name in ["Light.ufo", "Bold.ufo"] {
        copy_dir(&min_ufo(), &dir.join("masters").join(name));
    }
    let path = dir.join("font.designspace");
    std::fs::write(&path, DESIGNSPACE).unwrap();
    let repo = Repository::new(dir.join("work"), Some(dir.join("locks")), "0.1.0");
    let loaded = repo.load(text(&path)).unwrap();
    let one = dir.join("one.ufo");
    let error = repo
        .save_as(
            Some(loaded.session),
            &loaded.font,
            Format::Ufo,
            text(&one),
            false,
        )
        .unwrap_err();
    assert_eq!(error.code, "E_SAVE_FAILED");

    let package = dir.join("font.typefaced");
    repo.save_as(
        Some(loaded.session),
        &loaded.font,
        Format::Typefaced,
        text(&package),
        false,
    )
    .unwrap();
    let reopened = repo.load(text(&package)).unwrap();
    assert_eq!(plain(&reopened.font), loaded.font);

    let copy = dir.join("copy").join("font.designspace");
    std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
    // A master UFO already at the target is not replaced without overwrite.
    copy_dir(&min_ufo(), &dir.join("copy/masters/Light.ufo"));
    let taken = repo.save_as(
        Some(reopened.session),
        &reopened.font,
        Format::Designspace,
        text(&copy),
        false,
    );
    assert_eq!(taken.unwrap_err().code, "E_TARGET_EXISTS");
    assert!(!copy.exists());
    std::fs::remove_dir_all(dir.join("copy/masters")).unwrap();
    repo.save_as(
        Some(reopened.session),
        &reopened.font,
        Format::Designspace,
        text(&copy),
        false,
    )
    .unwrap();
    assert!(dir.join("copy/masters/Bold.ufo/metainfo.plist").is_file());

    // UFOs outside `masters/` cannot go into a package (G5).
    std::fs::rename(dir.join("masters"), dir.join("ufos")).unwrap();
    let elsewhere = dir.join("elsewhere.designspace");
    std::fs::write(&elsewhere, DESIGNSPACE.replace("masters/", "ufos/")).unwrap();
    let loaded = repo.load(text(&elsewhere)).unwrap();
    let error = repo
        .save_as(
            Some(loaded.session),
            &loaded.font,
            Format::Typefaced,
            text(&dir.join("elsewhere.typefaced")),
            false,
        )
        .unwrap_err();
    assert_eq!(error.code, "E_SAVE_FAILED");
    assert!(
        error.message.contains("under masters/"),
        "{}",
        error.message
    );
}

#[test]
fn a_new_document_is_packaged_and_bad_paths_are_refused() {
    let dir = TempDir::new("repo-new");
    let repo = Repository::new(dir.join("work"), Some(dir.join("locks")), "0.1.0");
    let (font, _) = load_ufo(&min_ufo()).unwrap();
    let package = dir.join("new.typefaced");
    let session = repo
        .save_as(None, &font, Format::Typefaced, text(&package), false)
        .unwrap()
        .session;
    let reopened = repo.load(text(&package)).unwrap();
    assert_eq!(plain(&reopened.font), font);
    repo.save(session, &font, false).unwrap();

    assert_eq!(
        repo.load(text(&dir.join("x.otf"))).unwrap_err().code,
        "E_IO"
    );
    let missing = dir.join("missing.ufo");
    assert_eq!(repo.load(text(&missing)).unwrap_err().code, "E_IO");
    let designspace = dir.join("a.designspace");
    let error = repo
        .save_as(None, &font, Format::Designspace, text(&designspace), false)
        .unwrap_err();
    assert_eq!(error.code, "E_SAVE_FAILED");
    let unknown = repo.save(tf_ports::SessionId(999), &font, false);
    assert_eq!(unknown.unwrap_err().code, "E_IO");
    // The extension must name the format, or the file would not load back.
    let error = repo
        .save_as(
            None,
            &font,
            Format::Ufo,
            text(&dir.join("x.typefaced")),
            false,
        )
        .unwrap_err();
    assert_eq!(error.code, "E_INVALID_FIELD");
}

/// `font` with glyph `A` renamed: it keeps its ID, and a load gives it another one.
fn renamed(font: &Font) -> Font {
    let font = common::needs_full_save(font);
    assert!(font.glyphs().id_of("A").is_none());
    font
}

#[test]
fn a_saved_file_is_resumed_with_the_ids_of_the_document() {
    for kind in ["ufo", "designspace", "typefaced"] {
        let dir = TempDir::new("repo-resume");
        let repo = Repository::new(dir.join("work"), Some(dir.join("locks")), "0.1.0");
        for name in ["Light.ufo", "Bold.ufo"] {
            copy_dir(&min_ufo(), &dir.join("masters").join(name));
        }
        std::fs::write(dir.join("font.designspace"), DESIGNSPACE).unwrap();
        let (source, path) = match kind {
            "ufo" => (dir.join("masters/Light.ufo"), dir.join("masters/Light.ufo")),
            "designspace" => (dir.join("font.designspace"), dir.join("font.designspace")),
            _ => (dir.join("font.designspace"), dir.join("font.typefaced")),
        };
        let loaded = repo.load(text(&source)).unwrap();
        let font = renamed(&loaded.font);
        if kind == "typefaced" {
            let to = Format::Typefaced;
            let session = repo.save_as(Some(loaded.session), &font, to, text(&path), false);
            repo.close(session.unwrap().session);
        } else {
            repo.save(loaded.session, &font, false).unwrap();
        }
        repo.close(loaded.session);
        let plain_load = repo.load(text(&path)).unwrap();
        assert_ne!(
            plain(&plain_load.font),
            font,
            "{kind}: a load gives other IDs"
        );
        repo.close(plain_load.session);

        // The session goes on with the document's IDs: an edit is saved where it belongs.
        let session = repo.resume(text(&path), &font).unwrap();
        let id = font.glyphs().id_of("space").unwrap();
        let layer = font.default_layer();
        let mut glyph = (**font.glyph(id).unwrap()).clone();
        let mut space = (*glyph.layers[&layer]).clone();
        space.width = 321.0;
        glyph.layers.insert(layer, space.into());
        let mut edited = font.clone();
        edited.replace_glyph(id, glyph.into()).unwrap();
        repo.save(session, &edited, false).unwrap();
        repo.close(session);
        let back = repo.load(text(&path)).unwrap();
        repo.close(back.session);
        let space = back.font.glyphs().id_of("space").unwrap();
        let space = back.font.glyph(space).unwrap();
        assert!((space.layers[&back.font.default_layer()].width - 321.0).abs() < f64::EPSILON);

        // The file now holds something else than `font`.
        let refused = repo.resume(text(&path), &font).unwrap_err();
        assert_eq!(refused.code, "E_EXTERNAL_CHANGE", "{kind}");
        let session = repo.resume(text(&path), &edited).unwrap();
        repo.close(session);
        let missing = repo.resume(text(&dir.join("no.ufo")), &font).unwrap_err();
        assert_eq!(missing.code, "E_IO");
        // No session is left open, so no work folder is either.
        assert_eq!(std::fs::read_dir(dir.join("work")).unwrap().count(), 0);
    }
}

#[test]
fn a_document_is_not_resumed_on_another_kind_of_project() {
    let dir = TempDir::new("repo-resume-other");
    let repo = Repository::new(dir.join("work"), Some(dir.join("locks")), "0.1.0");
    for name in ["Light.ufo", "Bold.ufo"] {
        copy_dir(&min_ufo(), &dir.join("masters").join(name));
    }
    let designspace = dir.join("font.designspace");
    std::fs::write(&designspace, DESIGNSPACE).unwrap();
    let ufo = dir.join("masters/Light.ufo");
    let one = repo.load(text(&ufo)).unwrap().font;
    let two = repo.load(text(&designspace)).unwrap().font;
    for (path, font) in [(&ufo, &two), (&designspace, &one)] {
        let refused = repo.resume(text(path), font).unwrap_err();
        assert_eq!(refused.code, "E_EXTERNAL_CHANGE");
    }
    // Another axis range is another project, even with the same UFOs.
    let changed = DESIGNSPACE.replace("maximum=\"900\"", "maximum=\"800\"");
    std::fs::write(&designspace, changed).unwrap();
    let refused = repo.resume(text(&designspace), &two).unwrap_err();
    assert_eq!(refused.code, "E_EXTERNAL_CHANGE");
}

/// Files that hold what Typefaced itself never writes still open, with one warning each, and
/// keep their content.
#[test]
fn bad_em_sizes_and_texts_open_with_one_warning() {
    let dir = TempDir::new("repo-warnings");
    let repo = Repository::new(dir.join("work"), Some(dir.join("locks")), "0.1.0");
    let xml = "which XML files cannot store; other programs may not open the file";
    let note = "<note>a\u{fffe}</note><outline>";
    let cases = [
        (
            "fontinfo.plist",
            "<integer>1000</integer>",
            "<integer>0</integer>",
            "fontinfo.plist, unitsPerEm is 0 and must be greater than 0; set it before exporting"
                .to_owned(),
        ),
        (
            "fontinfo.plist",
            "Typefaced Test",
            "Typefaced\u{1}Test",
            format!("fontinfo.plist, familyName holds the character U+0001, {xml}"),
        ),
        (
            "glyphs/A_.glif",
            "<outline>",
            note,
            format!(
                "glyph \"A\", layer \"public.default\", the note holds the character U+FFFE, {xml}"
            ),
        ),
    ];
    for (i, (file, from, to, warning)) in cases.into_iter().enumerate() {
        let input = dir.join(&format!("in-{i}.ufo"));
        write_edited(&input, file, from, to);
        let loaded = repo.load(text(&input)).unwrap();
        assert_eq!(loaded.warnings, [warning]);
        let out = dir.join(&format!("out-{i}.ufo"));
        let (session, font) = (Some(loaded.session), &loaded.font);
        repo.save_as(session, font, Format::Ufo, text(&out), false)
            .unwrap();
        assert_eq!(load_ufo(&out).unwrap().0, loaded.font);
    }
}

#[test]
fn a_fingerprint_covers_every_byte_and_every_name_of_a_project() {
    let dir = TempDir::new("repo-fingerprint");
    let repo = Repository::new(dir.join("work"), Some(dir.join("locks")), "0.1.0");
    let print = |path: &Path| repo.fingerprint(text(path)).unwrap();
    for ufo in ["masters/Light.ufo", "masters/Bold.ufo"] {
        copy_dir(&min_ufo(), &dir.join(ufo));
    }
    let project = dir.join("min.designspace");
    std::fs::write(&project, DESIGNSPACE).unwrap();

    let ufo = print(&dir.join("masters/Bold.ufo"));
    // Made once and written down: another value would orphan the proposals that wait.
    assert_eq!(
        ufo,
        "4124ef29812cb33e1d30baba45c1f522ab4e80dc363946db02b7cdba9ca58d87"
    );
    assert_eq!(ufo, print(&dir.join("masters/Light.ufo")));
    let whole = print(&project);
    assert_eq!(whole, print(&project));

    for file in ["min.designspace", "masters/Bold.ufo/glyphs/A_.glif"] {
        let original = std::fs::read(dir.join(file)).unwrap();
        std::fs::write(dir.join(file), [&original[..], b" "].concat()).unwrap();
        assert_ne!(whole, print(&project), "{file}");
        std::fs::write(dir.join(file), original).unwrap();
        assert_eq!(whole, print(&project));
    }
    // A file that the program does not know counts too, and so does its name.
    let note = dir.join("masters/Bold.ufo/data/note.txt");
    std::fs::create_dir(note.parent().unwrap()).unwrap();
    std::fs::write(&note, "x").unwrap();
    let noted = print(&project);
    assert_ne!(whole, noted);
    std::fs::rename(&note, note.with_file_name("other.txt")).unwrap();
    assert_ne!(noted, print(&project));

    let package = dir.join("min.typefaced");
    std::fs::write(&package, "one").unwrap();
    let one = print(&package);
    std::fs::write(&package, "two").unwrap();
    assert_ne!(one, print(&package));
    assert_eq!(
        repo.fingerprint(text(&dir.join("none.ufo")))
            .unwrap_err()
            .code,
        "E_IO"
    );
    // Any other folder or file is refused unread.
    let folder = dir.join("folder.typefaced");
    std::fs::create_dir(&folder).unwrap();
    for (path, why) in [
        (dir.join("masters"), "unknown format"),
        (
            dir.join("masters/Bold.ufo/fontinfo.plist"),
            "unknown format",
        ),
        (folder, "not a file"),
    ] {
        let error = repo.fingerprint(text(&path)).unwrap_err();
        assert!(error.message.contains(why), "{error:?}");
    }
}
