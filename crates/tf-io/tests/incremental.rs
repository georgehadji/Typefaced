//! Incremental saves and the external-change guard (M1 Step 12): an unchanged save writes
//! nothing, a one-glyph edit rewrites one `.glif` with the bytes a full save writes, other
//! changes save the whole UFO, and files another program changed are not overwritten unless
//! the save is forced (UFO, designspace file, package file).

// A test binary: helpers outside `#[test]` functions unwrap too (clippy.toml covers tests only).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use common::rich::assert_code;
use common::{TempDir, copy_dir, files, min_ufo, needs_full_save};
use tf_io::{load_designspace, load_ufo, save_designspace, save_ufo};
use tf_model::{Font, LayerId};

/// Every file under `root` with its modified time.
fn times(root: &Path) -> BTreeMap<String, SystemTime> {
    files(root)
        .into_keys()
        .map(|rel| {
            let time = std::fs::metadata(root.join(&rel))
                .unwrap()
                .modified()
                .unwrap();
            (rel, time)
        })
        .collect()
}

/// [`times`] after giving every file an old time: a file written within one tick of the clock
/// would else have the time of the file it replaces.
fn old_times(root: &Path) -> BTreeMap<String, SystemTime> {
    for file in files(root).keys() {
        let file = std::fs::File::options().write(true).open(root.join(file));
        file.unwrap().set_modified(SystemTime::UNIX_EPOCH).unwrap();
    }
    times(root)
}

/// The glyph names of the UFO at `path` and, per name, its first layer's width.
fn glyphs_of(path: &Path) -> BTreeMap<String, f64> {
    glyphs_in(&load_ufo(path).unwrap().0)
}

/// The glyph names of `font` and, per name, its first layer's width (glyph IDs differ after
/// a reload when a rename changed the name order).
fn glyphs_in(font: &Font) -> BTreeMap<String, f64> {
    font.glyphs()
        .iter()
        .map(|(_, g)| (g.name.to_string(), g.layers.values().next().unwrap().width))
        .collect()
}

/// The paths whose modified time or presence differs.
fn touched(a: &BTreeMap<String, SystemTime>, b: &BTreeMap<String, SystemTime>) -> Vec<String> {
    a.keys()
        .chain(b.keys())
        .filter(|k| a.get(*k) != b.get(*k))
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// `font` with the advance width of glyph `name` in `layer` set to `width`.
fn widen(font: &Font, name: &str, layer: LayerId, width: f64) -> Font {
    let mut font = font.clone();
    let id = font.glyphs().id_of(name).unwrap();
    let mut glyph = (**font.glyph(id).unwrap()).clone();
    Arc::make_mut(glyph.layers.get_mut(&layer).unwrap()).width = width;
    font.replace_glyph(id, Arc::new(glyph)).unwrap();
    font
}

#[test]
fn an_unchanged_save_writes_nothing() {
    let dir = TempDir::new("inc-none");
    let target = dir.join("font.ufo");
    copy_dir(&min_ufo(), &target);
    let before = (files(&target), times(&target));
    let (font, mut session) = load_ufo(&target).unwrap();
    save_ufo(&font, &mut session, &target, false).unwrap();
    save_ufo(&font, &mut session, &target, false).unwrap();
    assert_eq!(files(&target), before.0);
    assert_eq!(touched(&before.1, &times(&target)), Vec::<String>::new());
}

#[test]
fn a_one_glyph_edit_rewrites_one_glif_with_the_bytes_of_a_full_save() {
    let dir = TempDir::new("inc-one");
    let target = dir.join("font.ufo");
    copy_dir(&min_ufo(), &target);
    let (font, mut session) = load_ufo(&target).unwrap();
    let before = (files(&target), old_times(&target));
    let edited = widen(&font, "A", font.default_layer(), 777.0);
    save_ufo(&edited, &mut session, &target, false).unwrap();
    let after = files(&target);
    assert_eq!(touched(&before.1, &times(&target)), ["glyphs/A_.glif"]);
    assert_eq!(common::differing(&before.0, &after), ["glyphs/A_.glif"]);

    // A full save of the same state (a save-as) writes the same bytes for the glyph.
    let full = dir.join("full.ufo");
    let (_, mut fresh) = load_ufo(&min_ufo()).unwrap();
    save_ufo(&edited, &mut fresh, &full, false).unwrap();
    assert_eq!(
        after["glyphs/A_.glif"],
        std::fs::read(full.join("glyphs/A_.glif")).unwrap()
    );
    let (reloaded, _) = load_ufo(&target).unwrap();
    assert_eq!(reloaded, edited);
}

#[test]
fn other_changes_save_the_whole_ufo() {
    let dir = TempDir::new("inc-full");
    let target = dir.join("font.ufo");
    copy_dir(&min_ufo(), &target);
    let (font, mut session) = load_ufo(&target).unwrap();
    let before = old_times(&target);
    let renamed = needs_full_save(&font);
    save_ufo(&renamed, &mut session, &target, false).unwrap();
    // The folder was replaced: every file is new.
    let after = times(&target);
    assert!(
        after.keys().all(|k| before.get(k) != after.get(k)),
        "{after:?}"
    );
    assert_eq!(glyphs_of(&target), glyphs_in(&renamed));
    // The next glyph edit is incremental again.
    let after = old_times(&target);
    let edited = widen(&renamed, "Renamed", renamed.default_layer(), 640.0);
    save_ufo(&edited, &mut session, &target, false).unwrap();
    assert_eq!(touched(&after, &times(&target)), ["glyphs/R_enamed.glif"]);
}

#[test]
fn an_external_edit_is_refused_and_force_overwrites_it() {
    let dir = TempDir::new("inc-external");
    let target = dir.join("font.ufo");
    copy_dir(&min_ufo(), &target);
    let (font, mut session) = load_ufo(&target).unwrap();
    let glif = target.join("glyphs/A_.glif");
    let foreign = b"<glyph name=\"A\" format=\"2\"/>";
    std::fs::write(&glif, foreign).unwrap();

    // The incremental path checks the file it rewrites.
    let edited = widen(&font, "A", font.default_layer(), 700.0);
    assert_code(
        save_ufo(&edited, &mut session, &target, false),
        "E_EXTERNAL_CHANGE",
        "glyphs/A_.glif",
    );
    assert_eq!(std::fs::read(&glif).unwrap(), foreign);
    save_ufo(&edited, &mut session, &target, true).unwrap();
    assert_eq!(load_ufo(&target).unwrap().0, edited);

    // The full path checks every file, and sees added ones.
    std::fs::write(target.join("note.txt"), b"added").unwrap();
    let renamed = needs_full_save(&edited);
    assert_code(
        save_ufo(&renamed, &mut session, &target, false),
        "E_EXTERNAL_CHANGE",
        "note.txt",
    );
    assert!(target.join("note.txt").exists());
    save_ufo(&renamed, &mut session, &target, true).unwrap();
    assert_eq!(glyphs_of(&target), glyphs_in(&renamed));
}

const DESIGNSPACE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<designspace format="5.0">
  <axes>
    <axis tag="wght" name="Weight" minimum="100" maximum="900" default="400"/>
  </axes>
  <sources>
    <source filename="Light.ufo" name="Light">
      <location>
        <dimension name="Weight" xvalue="400"/>
      </location>
    </source>
    <source filename="Bold.ufo" name="Bold">
      <location>
        <dimension name="Weight" xvalue="900"/>
      </location>
    </source>
  </sources>
</designspace>
"#;

#[test]
fn a_designspace_project_saves_incrementally_and_guards_its_file() {
    let dir = TempDir::new("inc-ds");
    for name in ["Light.ufo", "Bold.ufo"] {
        copy_dir(&min_ufo(), &dir.join(name));
    }
    let path = dir.join("font.designspace");
    std::fs::write(&path, DESIGNSPACE).unwrap();
    let (font, mut session) = load_designspace(&path).unwrap();
    let before = times(dir.path());
    save_designspace(&font, &mut session, &path, false).unwrap();
    assert_eq!(touched(&before, &times(dir.path())), Vec::<String>::new());

    let bold = font.sources().nth(1).unwrap().1.layers[0].id;
    let edited = widen(&font, "A", bold, 880.0);
    save_designspace(&edited, &mut session, &path, false).unwrap();
    assert_eq!(
        touched(&before, &times(dir.path())),
        ["Bold.ufo/glyphs/A_.glif"]
    );

    // A designspace another program rewrote is not overwritten by a changed one.
    std::fs::write(&path, DESIGNSPACE.replace("\"Light\"", "\"Thin\"")).unwrap();
    let mut changed = edited.clone();
    let mut designspace = (**changed.designspace().unwrap()).clone();
    designspace.masters[0].name = Some("Regular".into());
    changed.set_designspace(Some(designspace)).unwrap();
    assert_code(
        save_designspace(&changed, &mut session, &path, false),
        "E_EXTERNAL_CHANGE",
        "font.designspace",
    );
    save_designspace(&changed, &mut session, &path, true).unwrap();
    assert_eq!(load_designspace(&path).unwrap().0, changed);
}

#[test]
fn review_cases_data_store_paths_deleted_folders_and_leftovers() {
    let dir = TempDir::new("inc-review");
    let target = dir.join("font.ufo");
    copy_dir(&min_ufo(), &target);
    let (font, mut session) = load_ufo(&target).unwrap();

    // `tf_model::diff` leaves out the data store; the save does not.
    let mut stored = font.clone();
    let id = stored.default_source();
    let mut source = (**stored.source(id).unwrap()).clone();
    let mut data = (*source.data).clone();
    data.insert("com.example/note.txt".into(), Arc::from(&b"kept"[..]));
    source.data = Arc::new(data);
    stored.replace_source(id, Arc::new(source)).unwrap();
    save_ufo(&stored, &mut session, &target, false).unwrap();
    assert_eq!(
        std::fs::read(target.join("data/com.example/note.txt")).unwrap(),
        b"kept"
    );

    // Another spelling of the same folder is still the session's folder.
    let other = dir.join("sub/../font.ufo");
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    let before = times(&target);
    save_ufo(&stored, &mut session, &other, false).unwrap();
    assert_eq!(touched(&before, &times(&target)), Vec::<String>::new());

    // A leftover temporary file does not block the next full save.
    std::fs::write(target.join("glyphs/A_.glif.tf-tmp"), b"partial").unwrap();
    save_ufo(&needs_full_save(&stored), &mut session, &target, false).unwrap();

    // A folder deleted behind the session's back is an external change, even unchanged.
    let (font, mut session) = load_ufo(&target).unwrap();
    std::fs::remove_dir_all(&target).unwrap();
    assert_code(
        save_ufo(&font, &mut session, &target, false),
        "E_EXTERNAL_CHANGE",
        "metainfo.plist",
    );
    save_ufo(&font, &mut session, &target, true).unwrap();
    load_ufo(&target).unwrap();
}

#[test]
fn a_designspace_save_checks_every_ufo_before_writing_any() {
    let dir = TempDir::new("inc-ds-guard");
    for name in ["Light.ufo", "Bold.ufo"] {
        copy_dir(&min_ufo(), &dir.join(name));
    }
    let path = dir.join("font.designspace");
    std::fs::write(&path, DESIGNSPACE).unwrap();
    let (font, mut session) = load_designspace(&path).unwrap();
    let (light, bold) = {
        let mut ids = font.sources().map(|(_, s)| s.layers[0].id);
        (ids.next().unwrap(), ids.next().unwrap())
    };
    let edited = widen(&widen(&font, "A", light, 510.0), "A", bold, 920.0);
    std::fs::write(dir.join("Bold.ufo/glyphs/A_.glif"), b"<glyph/>").unwrap();
    let before = files(dir.path());
    assert_code(
        save_designspace(&edited, &mut session, &path, false),
        "E_EXTERNAL_CHANGE",
        "glyphs/A_.glif",
    );
    assert_eq!(files(dir.path()), before, "the Light master was written");
}
