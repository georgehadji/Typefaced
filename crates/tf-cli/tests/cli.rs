//! The `typefaced` binary on `tests/fixtures/min.ufo` (M1 Step 13): `info` text and JSON,
//! `convert` UFO → `.typefaced` → UFO back to what norad reads from the fixture, an existing
//! output refused without `--force`, usage errors with exit status 2.

// A test binary: helpers outside `#[test]` functions unwrap too (clippy.toml covers tests only).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/min.ufo")
}

/// Runs the binary with its save locks in a folder of these tests, not the user's.
fn typefaced(args: &[&str]) -> Output {
    let state = std::env::temp_dir().join("tf-cli-state");
    Command::new(env!("CARGO_BIN_EXE_typefaced"))
        .envs(["LOCALAPPDATA", "XDG_STATE_HOME", "HOME"].map(|name| (name, &state)))
        .args(args)
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// An empty folder under the system temp dir, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("tf-cli-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn info_prints_the_summary_as_text_and_json() {
    let ufo = fixture();
    let ufo = ufo.to_str().unwrap();
    let out = typefaced(&["info", ufo]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let stdout = text(&out.stdout);
    for line in [
        "family: Typefaced Test",
        "units per em: 1000",
        "glyphs: 6",
        "sources: 1",
        "axes: none",
    ] {
        assert!(stdout.contains(line), "{stdout}");
    }

    let out = typefaced(&["info", ufo, "--json"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["summary"]["glyphCount"], 6);
    assert_eq!(json["summary"]["familyName"], "Typefaced Test");
    assert_eq!(json["readOnly"], false);
}

#[test]
fn convert_round_trips_through_a_package() {
    let scratch = Scratch::new("convert");
    let ufo = fixture();
    let package = scratch.path("min.typefaced");
    let back = scratch.path("back.ufo");
    let out = typefaced(&["convert", ufo.to_str().unwrap(), &package]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let out = typefaced(&["convert", &package, &back]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let original = norad::Font::load(&ufo).unwrap();
    let mut round_tripped = norad::Font::load(&back).unwrap();
    // Every norad save writes its own creator.
    round_tripped.meta = original.meta.clone();
    assert!(round_tripped == original, "the UFO changed on the way");
    let out = typefaced(&["info", &package]);
    assert!(text(&out.stdout).contains("glyphs: 6"));
}

#[test]
fn convert_refuses_an_existing_output_without_force() {
    let scratch = Scratch::new("exists");
    let ufo = fixture();
    let ufo = ufo.to_str().unwrap();
    let package = scratch.path("min.typefaced");
    assert!(typefaced(&["convert", ufo, &package]).status.success());
    let out = typefaced(&["convert", ufo, &package]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("E_TARGET_EXISTS"),
        "{}",
        text(&out.stderr)
    );
    let out = typefaced(&["convert", ufo, &package, "--force"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
}

#[test]
fn engine_errors_exit_1_and_usage_errors_exit_2() {
    let scratch = Scratch::new("errors");
    let missing = scratch.path("missing.ufo");
    let out = typefaced(&["info", &missing]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("error E_IO"),
        "{}",
        text(&out.stderr)
    );

    let ufo = fixture();
    let ufo = ufo.to_str().unwrap();
    let otf = scratch.path("out.otf");
    for args in [
        &[][..],
        &["build"][..],
        &["info"][..],
        &["info", ufo, "--yaml"][..],
        &["convert", ufo][..],
        &["convert", ufo, &otf][..],
    ] {
        let out = typefaced(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(text(&out.stderr).contains("usage: typefaced"), "{args:?}");
    }
}
