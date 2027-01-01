//! Saves next to other loads and after interrupted saves: a second process that keeps
//! loading never damages a save, loads delete nothing, an interrupted swap is undone once,
//! planted links at temporary names are not followed, and a save needs its lock folder.

// A test binary: helpers outside `#[test]` functions unwrap too (clippy.toml covers tests only).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use common::{TempDir, copy_dir, files, link_file, min_ufo, needs_full_save};
use tf_io::{Repository, load_ufo, save_ufo};
use tf_model::{Font, Name};
use tf_ports::{FontRepository, Format};

const SAVES: usize = 20;

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

/// A repository like a program of its own: its work folder is not shared, the locks are.
fn repository(dir: &Path, program: &str) -> Repository {
    Repository::new(dir.join(program), Some(dir.join("locks")), "0.1.0")
}

/// `min.ufo` with `count` more glyphs.
fn large_font(count: usize) -> Font {
    let (mut font, _) = load_ufo(&min_ufo()).unwrap();
    let id = font.glyphs().id_of("A").unwrap();
    let mut glyph = (**font.glyph(id).unwrap()).clone();
    let layer = glyph.layers.get_mut(&font.default_layer()).unwrap();
    Arc::make_mut(layer).codepoints.clear();
    for n in 0..count {
        glyph.name = Name::new(&format!("extra{n}")).unwrap();
        font.insert_glyph(Arc::new(glyph.clone())).unwrap();
    }
    font
}

/// The child process of the tests below: loads `TF_IO_LOAD` until `TF_IO_STOP` exists, and
/// writes the number of loads there is. Does nothing when run on its own.
#[test]
#[ignore = "the child process of the concurrent save tests"]
fn child_loads_in_a_loop() {
    let (Some(target), Some(dir)) = (
        std::env::var_os("TF_IO_LOAD").map(PathBuf::from),
        std::env::var_os("TF_IO_DIR").map(PathBuf::from),
    ) else {
        return;
    };
    let repo = repository(&dir, "child");
    let mut loads = 0;
    while !dir.join("stop").exists() {
        let t = Instant::now();
        let loaded = repo.load(text(&target)).unwrap();
        eprintln!("TRACE child load {:?}", t.elapsed());
        repo.close(loaded.session);
        loads += 1;
        std::fs::write(dir.join("loads"), loads.to_string()).unwrap();
    }
}

/// Saves a font of `glyphs` more glyphs `SAVES` times in full while a second process loads
/// it in a loop, and checks every save.
fn save_while_another_process_loads(label: &str, glyphs: usize) {
    let dir = TempDir::new(label);
    let target = dir.join("font.ufo");
    let repo = repository(dir.path(), "parent");
    let font = large_font(glyphs);
    let renamed = needs_full_save(&font);
    let session = repo
        .save_as(None, &font, Format::Ufo, text(&target), false)
        .unwrap();
    let first = files(&target);

    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child_loads_in_a_loop", "--ignored"])
        .env("TF_IO_LOAD", &target)
        .env("TF_IO_DIR", dir.path())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let started = Instant::now();
    while !dir.join("loads").exists() {
        assert!(started.elapsed() < Duration::from_secs(60), "no first load");
        std::thread::sleep(Duration::from_millis(10));
    }

    let mut slowest = Duration::ZERO;
    for n in 0..SAVES {
        // A glyph renamed there and back: each save writes the whole folder.
        let font = if n % 2 == 0 { &renamed } else { &font };
        let started = Instant::now();
        repo.save(session, font, false)
            .unwrap_or_else(|e| panic!("save {n}: {e}"));
        eprintln!("TRACE save {n} {:?}", started.elapsed());
        slowest = slowest.max(started.elapsed());
        assert_eq!(files(&target).len(), first.len(), "files after save {n}");
    }
    std::fs::write(dir.join("stop"), b"").unwrap();
    assert!(child.wait().unwrap().success(), "a load failed");
    let loads = std::fs::read_to_string(dir.join("loads")).unwrap();
    println!(
        "{SAVES} saves of {} files, the slowest {slowest:?}; {loads} loads",
        first.len()
    );
    // The last save wrote the font of the first one.
    assert!(files(&target) == first);
    let mut left: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.contains(".tf-"))
        .collect();
    left.sort();
    assert_eq!(left, Vec::<String>::new());
}

#[test]
fn a_save_survives_another_process_that_keeps_loading() {
    save_while_another_process_loads("concurrent", 200);
}

#[test]
#[ignore = "1,500 glyphs: run in release"]
fn a_large_save_survives_another_process_that_keeps_loading() {
    save_while_another_process_loads("concurrent-large", 1_500);
}

#[test]
fn a_load_deletes_nothing() {
    let dir = TempDir::new("load-keeps");
    let target = dir.join("font.ufo");
    copy_dir(&min_ufo(), &target);
    let leftovers = ["tf-tmp", "tf-old", "tf-done"].map(|s| dir.join(&format!("font.ufo.{s}")));
    for leftover in &leftovers {
        copy_dir(&min_ufo(), leftover);
    }
    repository(dir.path(), "a").load(text(&target)).unwrap();
    for leftover in &leftovers {
        assert_eq!(files(leftover), files(&min_ufo()), "{}", leftover.display());
    }
}

#[test]
fn two_loaders_restore_an_interrupted_save_once() {
    let dir = TempDir::new("restore-race");
    let target = dir.join("font.ufo");
    copy_dir(&min_ufo(), &dir.join("font.ufo.tf-old"));
    std::fs::create_dir(dir.join("font.ufo.tf-tmp")).unwrap();
    let barrier = Barrier::new(2);
    std::thread::scope(|scope| {
        for program in ["a", "b"] {
            let (barrier, dir, target) = (&barrier, dir.path(), &target);
            scope.spawn(move || {
                let repo = repository(dir, program);
                barrier.wait();
                let loaded = repo.load(text(target)).unwrap();
                assert!(loaded.font.glyphs().id_of("A").is_some());
            });
        }
    });
    assert_eq!(files(&target), files(&min_ufo()));
    assert!(!dir.join("font.ufo.tf-old").exists());
    // The unfinished copy may belong to a running save on another computer.
    assert!(dir.join("font.ufo.tf-tmp").exists());
}

#[test]
fn of_two_save_as_calls_without_overwrite_one_is_refused() {
    let dir = TempDir::new("save-as-race");
    let target = dir.join("font.ufo");
    let font = large_font(50);
    let barrier = Barrier::new(2);
    let results: Vec<Result<(), &str>> = std::thread::scope(|scope| {
        let threads = ["a", "b"].map(|program| {
            let (barrier, dir, target, font) = (&barrier, dir.path(), &target, &font);
            scope.spawn(move || {
                let repo = repository(dir, program);
                barrier.wait();
                repo.save_as(None, font, Format::Ufo, text(target), false)
                    .map(|_| ())
                    .map_err(|e| e.code)
            })
        });
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert!(results.contains(&Ok(())), "{results:?}");
    assert!(results.contains(&Err("E_TARGET_EXISTS")), "{results:?}");
}

#[test]
fn a_designspace_load_restores_its_masters() {
    let dir = TempDir::new("restore-ds");
    copy_dir(&min_ufo(), &dir.join("masters/Light.ufo.tf-old"));
    let path = dir.join("font.designspace");
    std::fs::write(
        &path,
        r#"<designspace format="5.0"><sources><source filename="masters/Light.ufo"><location><dimension name="Weight" xvalue="400"/></location></source></sources></designspace>"#,
    )
    .unwrap();
    repository(dir.path(), "a").load(text(&path)).unwrap();
    assert_eq!(files(&dir.join("masters/Light.ufo")), files(&min_ufo()));
    assert!(!dir.join("masters/Light.ufo.tf-old").exists());
}

#[test]
fn a_load_outside_the_repository_changes_nothing_and_names_the_kept_original() {
    let dir = TempDir::new("plain-load");
    copy_dir(&min_ufo(), &dir.join("font.ufo.tf-old"));
    let error = load_ufo(&dir.join("font.ufo")).unwrap_err();
    assert_eq!(error.code(), "E_IO");
    assert!(error.to_string().contains("font.ufo.tf-old"), "{error}");
    assert!(!dir.join("font.ufo").exists());
}

#[test]
fn planted_links_at_temporary_names_are_not_followed() {
    let dir = TempDir::new("planted");
    let victim = dir.join("victim.txt");
    std::fs::write(&victim, b"keep").unwrap();
    let target = dir.join("font.ufo");
    copy_dir(&min_ufo(), &target);
    let package = dir.join("font.typefaced");
    let links = [
        target.join("glyphs/A_.glif.tf-tmp"),
        dir.join("font.typefaced.tf-tmp"),
    ];

    let repo = repository(dir.path(), "a");
    let loaded = repo.load(text(&target)).unwrap();
    for link in &links {
        if !link_file(&victim, link) {
            eprintln!("skipped: this OS refused to create a file link");
            return;
        }
    }
    let mut font = loaded.font;
    let id = font.glyphs().id_of("A").unwrap();
    let mut glyph = (**font.glyph(id).unwrap()).clone();
    Arc::make_mut(glyph.layers.get_mut(&font.default_layer()).unwrap()).width = 7.0;
    font.replace_glyph(id, Arc::new(glyph)).unwrap();
    repo.save(loaded.session, &font, false).unwrap();
    repo.save_as(
        Some(loaded.session),
        &font,
        Format::Typefaced,
        text(&package),
        false,
    )
    .unwrap();
    assert_eq!(std::fs::read(&victim).unwrap(), b"keep");
    for link in &links {
        assert!(std::fs::symlink_metadata(link).unwrap().is_symlink());
    }
}

#[test]
fn without_a_lock_folder_loads_work_and_saves_are_refused() {
    let dir = TempDir::new("no-locks");
    let target = dir.join("font.ufo");
    copy_dir(&min_ufo(), &target);
    std::fs::write(dir.join("file"), b"").unwrap();
    for locks in [None, Some(dir.join("file/locks"))] {
        let repo = Repository::new(dir.join("work"), locks, "0.1.0");
        let loaded = repo.load(text(&target)).unwrap();
        let font = needs_full_save(&loaded.font);
        let error = repo.save(loaded.session, &font, false).unwrap_err();
        assert_eq!(error.code, "E_SAVE_FAILED");
        assert!(error.message.contains("lock"), "{}", error.message);
        assert_eq!(files(&target), files(&min_ufo()));
    }
}

#[test]
fn a_failed_incremental_save_leaves_no_temporary_file() {
    let dir = TempDir::new("glyph-blocked");
    let target = dir.join("font.ufo");
    copy_dir(&min_ufo(), &target);
    let (mut font, mut session) = load_ufo(&target).unwrap();
    for name in ["A", "O"] {
        let id = font.glyphs().id_of(name).unwrap();
        let mut glyph = (**font.glyph(id).unwrap()).clone();
        Arc::make_mut(glyph.layers.get_mut(&font.default_layer()).unwrap()).width = 7.0;
        font.replace_glyph(id, Arc::new(glyph)).unwrap();
    }
    // The second glyph's file cannot be replaced: a folder is in its place.
    let blocked = target.join("glyphs/O_.glif");
    std::fs::remove_file(&blocked).unwrap();
    std::fs::create_dir(&blocked).unwrap();
    let error = save_ufo(&font, &mut session, &target, true).unwrap_err();
    assert_eq!(error.code(), "E_SAVE_FAILED");
    let names: Vec<String> = files(&target).into_keys().collect();
    assert!(!names.iter().any(|n| n.ends_with(".tf-tmp")), "{names:?}");
}
