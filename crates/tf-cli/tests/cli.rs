//! The `typefaced` binary on `tests/fixtures/min.ufo` (M1 Step 13): `info` text and JSON,
//! `convert` UFO → `.typefaced` → UFO back to what norad reads from the fixture, an existing
//! output refused without `--force`, `build` with each profile, usage errors
//! with exit status 2, warnings on the error stream, and output that cannot be written.

// A test binary: helpers outside `#[test]` functions unwrap too (clippy.toml covers tests only).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/min.ufo")
}

/// Runs the binary with its save locks in a folder of these tests, not the user's.
fn typefaced(args: &[&str]) -> Output {
    command(args).output().unwrap()
}

fn command(args: &[impl AsRef<OsStr>]) -> Command {
    let state = std::env::temp_dir().join("tf-cli-state");
    let mut command = Command::new(env!("CARGO_BIN_EXE_typefaced"));
    command
        .envs(["LOCALAPPDATA", "XDG_STATE_HOME", "HOME"].map(|name| (name, &state)))
        .args(args);
    command
}

/// An output stream that nobody reads any more.
fn closed_pipe() -> Stdio {
    let (_, writer) = std::io::pipe().unwrap();
    writer.into()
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

const DESIGNSPACE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<designspace format="5.0">
  <axes><axis tag="wght" name="Weight" minimum="100" maximum="900" default="400"/></axes>
  <sources>
    <source filename="min.ufo" name="Regular">
      <location><dimension name="Weight" xvalue="400"/></location>
    </source>
  </sources>
  <instances>
    <instance familyname="Test" stylename="Bold" name="Test Bold">
      <location><dimension name="Weight" xvalue="700"/></location>
    </instance>
  </instances>
</designspace>
"#;

/// A designspace with one master and one instance; the master holds a file that its
/// `contents.plist` does not list.
fn designspace(scratch: &Scratch) -> String {
    let ufo = scratch.0.join("min.ufo");
    std::fs::create_dir_all(ufo.join("glyphs")).unwrap();
    for folder in ["", "glyphs"] {
        for entry in std::fs::read_dir(fixture().join(folder)).unwrap() {
            let from = entry.unwrap().path();
            if from.is_file() {
                let to = ufo.join(folder).join(from.file_name().unwrap());
                std::fs::copy(&from, to).unwrap();
            }
        }
    }
    std::fs::write(ufo.join("glyphs/stray.txt"), "stray").unwrap();
    let path = scratch.path("font.designspace");
    std::fs::write(&path, DESIGNSPACE).unwrap();
    path
}

#[test]
fn warnings_go_to_the_error_stream() {
    let scratch = Scratch::new("warnings");
    let (input, output) = (designspace(&scratch), scratch.path("out.ufo"));
    let out = typefaced(&["convert", &input, &output]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), format!("{input} -> {output}\n"));
    let stderr = text(&out.stderr);
    let lines: Vec<&str> = stderr.lines().collect();
    // One from the load, then what the save left out.
    let expected = [
        "stray.txt is not in its layer's contents.plist",
        "1 axis is not saved",
        "1 instance is not saved, because a .ufo cannot hold it: Test Bold",
        "1 file is not saved",
    ];
    assert_eq!(lines.len(), expected.len(), "{stderr}");
    for (line, expected) in lines.iter().zip(expected) {
        assert!(line.starts_with("warning: "), "{line}");
        assert!(line.contains(expected), "{line}");
    }

    // The load warning also shows when the save then fails.
    let out = typefaced(&["convert", &input, &output]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = text(&out.stderr);
    assert!(stderr.starts_with("warning: "), "{stderr}");
    assert!(stderr.contains("error E_TARGET_EXISTS"), "{stderr}");

    let out = typefaced(&["info", &input]);
    assert!(!text(&out.stdout).contains("warning"));
    assert!(text(&out.stderr).starts_with("warning: "));
    // In JSON the warnings are part of the answer.
    let out = typefaced(&["info", &input, "--json"]);
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["warnings"].as_array().unwrap().len(), 1);
    assert!(out.stderr.is_empty(), "{}", text(&out.stderr));
}

#[test]
fn a_reader_that_stops_reading_is_no_error() {
    let ufo = fixture();
    let out = command(&["info", ufo.to_str().unwrap()])
        .stdout(closed_pipe())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert!(out.stderr.is_empty(), "{}", text(&out.stderr));

    // Nor does a closed error stream change the exit status.
    let status = |args: &[&str]| {
        let mut command = command(args);
        command.stdout(Stdio::null()).stderr(closed_pipe());
        command.status().unwrap().code()
    };
    assert_eq!(status(&["info"]), Some(2));
    assert_eq!(status(&["info", "missing.ufo"]), Some(1));
}

#[cfg(target_os = "linux")]
#[test]
fn output_that_cannot_be_written_exits_1() {
    let ufo = fixture();
    let full = std::fs::File::options().write(true).open("/dev/full");
    let out = command(&["info", ufo.to_str().unwrap()])
        .stdout(full.unwrap())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stderr = text(&out.stderr);
    assert!(
        stderr.starts_with("error: cannot write to the standard output: "),
        "{stderr}"
    );
    assert!(!stderr.contains("panicked"), "{stderr}");
}

#[cfg(unix)]
#[test]
fn an_argument_that_is_not_unicode_is_a_usage_error() {
    use std::os::unix::ffi::OsStrExt;
    let path = OsStr::from_bytes(b"caf\xe9.ufo");
    let out = command(&[OsStr::new("info"), path]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    let stderr = text(&out.stderr);
    assert!(stderr.contains("caf\u{fffd}.ufo"), "{stderr}");
    assert!(stderr.contains("usage: typefaced"), "{stderr}");
}

/// The names in `folder`, sorted.
fn names(folder: &str) -> Vec<String> {
    let entries = std::fs::read_dir(folder).unwrap();
    let mut names: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn build_writes_the_fonts_of_each_static_profile_and_a_report() {
    let scratch = Scratch::new("build");
    let input = fixture().to_str().unwrap().to_owned();
    let (desktop, web) = (scratch.path("desktop"), scratch.path("web"));

    let out = typefaced(&["build", &input, &desktop]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let (ttf, otf) = ("TypefacedTest-Regular.ttf", "TypefacedTest-Regular.otf");
    assert_eq!(names(&desktop), [otf, ttf, "build-report.json"]);
    let listed: Vec<PathBuf> = text(&out.stdout).lines().map(PathBuf::from).collect();
    assert_eq!(
        listed,
        [ttf, otf].map(|name| Path::new(&desktop).join(name))
    );

    let out = typefaced(&["build", "--profile", "web", &input, &web]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    assert_eq!(
        names(&web),
        ["TypefacedTest-Regular.woff2", "build-report.json"]
    );
}

#[test]
fn build_replaces_files_only_with_force() {
    let scratch = Scratch::new("build-force");
    let input = fixture().to_str().unwrap().to_owned();
    let folder = scratch.path("out");
    assert!(typefaced(&["build", &input, &folder]).status.success());

    let out = typefaced(&["build", &input, &folder]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("E_TARGET_EXISTS"));
    let out = typefaced(&["build", &input, &folder, "--force"]);
    assert!(out.status.success(), "{}", text(&out.stderr));
}

#[test]
fn build_says_why_it_cannot() {
    let scratch = Scratch::new("build-refused");
    let input = fixture().to_str().unwrap().to_owned();
    let folder = scratch.path("out");
    let missing = scratch.path("no-such-program");

    for (arguments, code, expected) in [
        (&["--profile", "variable"][..], 1, "E_PREFLIGHT_FAILED"),
        (&["--hint", "--ttfautohint", &missing], 1, "E_TOOL_MISSING"),
        (&["--profile", "proof"], 2, "unknown profile: proof"),
        (&["--profile"], 2, "--profile needs a value"),
        (&["--fast"], 2, "unknown option: --fast"),
        (&["extra"], 2, "an input and an output folder"),
    ] {
        let arguments = [&["build", &input, &folder][..], arguments].concat();
        let out = typefaced(&arguments);
        assert_eq!(out.status.code(), Some(code), "{arguments:?}");
        let stderr = text(&out.stderr);
        assert!(stderr.contains(expected), "{arguments:?}: {stderr}");
        assert!(!Path::new(&folder).exists(), "{arguments:?}");
    }
}

#[test]
fn build_makes_a_variable_font_of_a_designspace() {
    let scratch = Scratch::new("build-variable");
    let (input, folder) = (designspace(&scratch), scratch.path("out"));
    let out = typefaced(&["build", &input, &folder, "--profile", "variable"]);
    let stderr = text(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(stderr.contains("warning: "), "{stderr}");
    assert_eq!(names(&folder).len(), 3);
}

/// A copy of the fixture with a proposal for it in the data folder `data`, and its ID.
fn proposed(scratch: &Scratch) -> (String, String) {
    use tf_commands::Command;
    use tf_commands::command::{GlyphCreate, GlyphDelete, GlyphId};
    use tf_engine::proposal;

    let ufo = scratch.path("min.ufo");
    let status = typefaced(&["convert", fixture().to_str().unwrap(), &ufo]).status;
    assert!(status.success());
    let repository = tf_io::Repository::new(scratch.path("work"), None, "0.1.0");
    let engine = tf_engine::Engine::new().with_repository(std::sync::Arc::new(repository));
    let (_, base) = proposal::open(&engine, &ufo).unwrap();
    let commands = vec![
        Command::GlyphCreate(GlyphCreate {
            name: "f\u{202e}i".into(),
            codepoints: vec![],
            width: 500.0,
        }),
        Command::GlyphDelete(GlyphDelete {
            ids: vec![GlyphId(2)],
        }),
    ];
    let file = proposal::ProposalFile::new(
        0,
        "client \u{1b}[2J".into(),
        ufo.clone(),
        "Did it".into(),
        base,
        commands,
    );
    let store = tf_io::ProposalFolder::new(Path::new(&scratch.path("data")).join("proposals"));
    (ufo, proposal::write(&store, &file).unwrap())
}

#[test]
fn a_proposal_is_listed_shown_and_discarded() {
    let scratch = Scratch::new("proposal");
    let (_, id) = proposed(&scratch);
    let data = scratch.path("data");
    let proposal = |args: &[&str]| {
        let args = [&["proposal"], args].concat();
        let mut command = command(&args);
        command.env("TYPEFACED_DATA_DIR", &data).output().unwrap()
    };

    let listed = proposal(&["list"]);
    assert!(listed.status.success());
    assert!(text(&listed.stderr).contains("TYPEFACED_DATA_DIR is set"));
    let out = text(&listed.stdout);
    assert!(out.starts_with(&id), "{out}");
    assert!(out.contains(r"client \u{1b}[2J"), "{out}");

    let shown = text(&proposal(&["show", &id]).stdout);
    let (deleted, added) = (
        shown.find("deleted glyph Aacute"),
        shown.find("added glyph"),
    );
    assert!(deleted.unwrap() < added.unwrap(), "{shown}");
    assert!(shown.contains(r#"added glyph "f\u{202e}i""#), "{shown}");
    let json = proposal(&["show", &id, "--json"]);
    let json: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(json["changes"][1]["what"], "glyph \"f\u{202e}i\"");

    assert!(proposal(&["discard", &id]).status.success());
    assert_eq!(text(&proposal(&["list"]).stdout), "no proposals\n");
    let gone = proposal(&["show", &id]);
    assert_eq!(gone.status.code(), Some(1));
    assert!(text(&gone.stderr).contains("there is no proposal"));
    assert_eq!(proposal(&["show"]).status.code(), Some(2));
}

#[test]
fn a_proposal_is_not_accepted_without_a_terminal() {
    let scratch = Scratch::new("proposal-pipe");
    let (ufo, id) = proposed(&scratch);
    let layer = Path::new(&ufo).join("glyphs/contents.plist");
    let before = std::fs::read(&layer).unwrap();
    let data = scratch.path("data");
    let mut accept = command(&["proposal", "accept", &id])
        .env("TYPEFACED_DATA_DIR", &data)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // It may have ended already.
    let _ = std::io::Write::write_all(&mut accept.stdin.take().unwrap(), b"y\n");
    let out = accept.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("run this in a terminal"));
    assert!(before == std::fs::read(&layer).unwrap());
    let yes = typefaced(&["proposal", "accept", &id, "--yes"]);
    assert_eq!(yes.status.code(), Some(2));
}
