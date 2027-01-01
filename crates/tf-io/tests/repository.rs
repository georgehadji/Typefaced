//! `Repository`, `tf-io`'s `FontRepository` (M1 Step 13): load by extension, save in
//! place, save-as between UFO, designspace and `.typefaced`, `E_TARGET_EXISTS`, closing a
//! package session deletes its work folder.

// A test binary: helpers outside `#[test]` functions unwrap too (clippy.toml covers tests only).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::Path;

use common::{TempDir, copy_dir, min_ufo};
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
    let packaged = to_package(loaded.session).unwrap();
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
        .unwrap();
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
