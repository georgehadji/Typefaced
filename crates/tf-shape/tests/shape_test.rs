//! `shape.test` with the real compiler: what an agent sees while it writes feature code. The
//! corpus test needs `cargo xtask corpus fetch`.

// A test binary: helpers outside `#[test]` functions unwrap too (clippy.toml covers tests only).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use tempfile::TempDir;
use tf_commands::command::{DocOpen, FeaturesEditCode, SourceId};
use tf_commands::query::{QueryResponse, SandboxId, ShapeTest, ShapedText};
use tf_commands::{Command, CommandError, ErrorCode, Query};
use tf_compile::Compiler;
use tf_engine::{DocHandle, Engine, ExecCtx, MemoryJournal, Origin};
use tf_model::Font;
use tf_ports::{CompileRequest, FontCompiler, PortError};
use tf_shape::Shaper;

const LIGA: &str = "feature liga {\n  sub f i by f_i;\n} liga;\n";

/// The real compiler, which counts its fonts.
#[derive(Default)]
struct Counting(Arc<AtomicUsize>);

impl FontCompiler for Counting {
    fn compile_ttf(&self, font: &Font, request: &CompileRequest) -> Result<Vec<u8>, PortError> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Compiler::default().compile_ttf(font, request)
    }

    fn compile_otf(&self, _: &Font, _: &CompileRequest) -> Result<Vec<u8>, PortError> {
        unreachable!("shaping needs no OTF")
    }

    fn version(&self) -> String {
        Compiler::default().version()
    }
}

/// An open document, its folder and how many fonts were compiled for it.
struct Test {
    handle: DocHandle,
    folder: TempDir,
    compiled: Arc<AtomicUsize>,
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/ligatures.ufo")
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        match entry.path().is_dir() {
            true => copy(&entry.path(), &to),
            false => drop(std::fs::copy(entry.path(), to).unwrap()),
        }
    }
}

/// Opens `font/<file>` in a temporary folder, after `prepare` has changed the files in `font/`,
/// where `a.ufo` and `b.ufo` are copies of the fixture.
fn open(file: &str, prepare: impl FnOnce(&Path)) -> Test {
    let folder = tempfile::tempdir().unwrap();
    let project = folder.path().join("font");
    for name in ["a.ufo", "b.ufo"] {
        copy(&fixture(), &project.join(name));
    }
    prepare(&project);
    let (handle, compiled) = open_path(&project.join(file), folder.path());
    Test {
        handle,
        folder,
        compiled,
    }
}

fn open_path(path: &Path, work: &Path) -> (DocHandle, Arc<AtomicUsize>) {
    let repository = tf_io::Repository::new(work.join("work"), Some(work.join("locks")), "test");
    let compiler = Counting::default();
    let compiled = Arc::clone(&compiler.0);
    let engine = Engine::new()
        .with_repository(Arc::new(repository))
        .with_shaper(Arc::new(Shaper::new(Box::new(compiler))));
    let open = Command::DocOpen(DocOpen {
        path: path.to_str().unwrap().into(),
    });
    let created = engine.create(&open, Box::new(MemoryJournal::new()));
    (created.unwrap().handle, compiled)
}

impl Test {
    fn ask(
        &self,
        query: ShapeTest,
        sandbox: Option<SandboxId>,
    ) -> Result<ShapedText, CommandError> {
        ask(&self.handle, query, sandbox)
    }

    /// The names of the glyphs of `text`, where the source compiles.
    fn names(&self, text: &str, sandbox: Option<SandboxId>) -> Vec<String> {
        let shaped = self.ask(line(text), sandbox).unwrap();
        assert_eq!(shaped.error, None);
        shaped.glyphs.into_iter().map(|g| g.name).collect()
    }

    /// Why the source does not compile. The text never names a folder of this computer.
    fn refused(&self, sandbox: SandboxId) -> String {
        let shaped = self.ask(line("fi"), Some(sandbox)).unwrap();
        assert!(shaped.glyphs.is_empty());
        let error = shaped.error.unwrap();
        for folder in [self.folder.path(), &std::env::temp_dir()] {
            let name = folder.file_name().unwrap().to_str().unwrap();
            assert!(!error.contains(name), "{error}");
        }
        error
    }

    fn edit(&self, sandbox: SandboxId, find: &str, replace: &str) {
        let mut inside = ExecCtx::new(Origin::User, 0);
        inside.sandbox = Some(sandbox);
        let edit = FeaturesEditCode {
            source: None,
            find: find.into(),
            replace: replace.into(),
        };
        let edit = Command::FeaturesEditCode(edit);
        self.handle.execute(&inside, &edit).unwrap();
    }

    fn compiled(&self) -> usize {
        self.compiled.load(Ordering::Relaxed)
    }
}

fn ask(
    handle: &DocHandle,
    query: ShapeTest,
    sandbox: Option<SandboxId>,
) -> Result<ShapedText, CommandError> {
    match handle.query(&Query::ShapeTest(query), sandbox)? {
        QueryResponse::Shaped(shaped) => Ok(shaped),
        other => panic!("{other:?}"),
    }
}

fn line(text: &str) -> ShapeTest {
    ShapeTest {
        text: text.into(),
        features: Vec::new(),
        source: None,
    }
}

#[test]
fn a_rule_in_a_sandbox_works_there_and_not_in_the_document() {
    let test = open("a.ufo", |_| ());
    let sandbox = test.handle.fork("ligatures").unwrap();
    test.edit(sandbox, "", LIGA);

    assert_eq!(test.names("fi", Some(sandbox)), ["f_i"]);
    assert_eq!(test.names("fi", None), ["f", "i"]);

    let off = ShapeTest {
        features: vec!["-liga".into()],
        ..line("fil")
    };
    let shaped = test.ask(off, Some(sandbox)).unwrap();
    let places: Vec<_> = shaped
        .glyphs
        .iter()
        .map(|g| (g.cluster, g.x_advance))
        .collect();
    assert_eq!(places, [(0, 300), (1, 240), (2, 240)]);
}

#[test]
fn clusters_count_characters_and_a_character_without_a_glyph_is_notdef() {
    let test = open("a.ufo", |_| ());
    let shaped = test.ask(line("é😀f"), None).unwrap();
    let places: Vec<_> = shaped
        .glyphs
        .iter()
        .map(|g| (&*g.name, g.cluster))
        .collect();
    assert_eq!(places, [(".notdef", 0), (".notdef", 1), ("f", 2)]);
    assert!(test.names("", None).is_empty());
}

#[test]
fn broken_code_gives_the_line_and_the_session_goes_on() {
    let test = open("a.ufo", |_| ());
    let sandbox = test.handle.fork("ligatures").unwrap();
    test.edit(sandbox, "", &LIGA.replace("f_i", "f_x"));
    let error = test.refused(sandbox);
    assert!(error.contains("glyph not in font"), "{error}");
    assert!(error.contains("features.fea at 2:13"), "{error}");

    test.edit(sandbox, "f_x", "f_i");
    assert_eq!(test.names("fi", Some(sandbox)), ["f_i"]);
}

#[test]
fn several_texts_cost_one_compile_until_something_changes() {
    let test = open("a.ufo", |_| ());
    let sandbox = test.handle.fork("ligatures").unwrap();
    test.names("fi", None);
    test.names("fl", None);
    assert_eq!(test.compiled(), 1);
    test.edit(sandbox, "", LIGA);
    test.names("fi", Some(sandbox));
    assert_eq!(test.compiled(), 2);
    // A refusal is not kept: its cause can go away.
    test.edit(sandbox, "f_i", "f_x");
    test.refused(sandbox);
    test.refused(sandbox);
    assert_eq!(test.compiled(), 4);
}

#[test]
fn bad_requests_are_refused_before_anything_is_compiled() {
    let test = open("a.ufo", |_| ());
    let code = |query| test.ask(query, None).unwrap_err().code;
    assert_eq!(code(line(&"f".repeat(1001))), ErrorCode::LimitExceeded);
    assert_eq!(code(line("f\ni")), ErrorCode::InvalidField);
    let features = vec!["ligatures".into()];
    let feature = ShapeTest {
        features,
        ..line("f")
    };
    assert_eq!(code(feature), ErrorCode::InvalidField);
    let source = Some(SourceId(9));
    let source = ShapeTest {
        source,
        ..line("f")
    };
    assert_eq!(code(source), ErrorCode::SourceNotFound);
    assert_eq!(test.compiled(), 0);
}

#[test]
fn an_include_cannot_read_outside_the_folder_or_show_a_file_inside() {
    let test = open("a.ufo", |project| {
        std::fs::write(project.join("../secret.fea"), "private").unwrap();
        std::fs::write(project.join("notes.txt"), "private words").unwrap();
        std::fs::write(project.join("liga.fea"), LIGA).unwrap();
    });
    let sandbox = test.handle.fork("includes").unwrap();
    let absolute = test.folder.path().join("secret.fea");
    let mut code = String::new();
    for (path, text) in [
        (absolute.to_str().unwrap(), "a file outside the folder"),
        ("../secret.fea", "a file outside the folder"),
        ("../gone.fea", "a file outside the folder"),
        ("includes/gone.fea", "which cannot be found"),
        (
            "notes.txt",
            "a file that the feature code includes has a problem",
        ),
    ] {
        let include = format!("include({path});");
        test.edit(sandbox, &code, &include);
        code = include;
        let shaped = test.ask(line("fi"), Some(sandbox)).unwrap();
        let error = shaped.error.unwrap();
        assert!(error.contains(text), "{error}");
        assert!(!error.contains("private"), "{error}");
    }

    // The place of a problem in the source's own code is kept.
    let both = "include(notes.txt);\nfeature liga { sub f i by f_x } liga;";
    test.edit(sandbox, &code, both);
    let error = test.refused(sandbox);
    assert!(error.contains("features.fea at 2:"), "{error}");
    assert!(!error.contains("private"), "{error}");

    test.edit(sandbox, both, "include(liga.fea);");
    assert_eq!(test.names("fi", Some(sandbox)), ["f_i"]);
    // The file is not part of the document: each answer reads it again.
    let changed = LIGA.replace("sub f i by f_i", "sub f i by f_l");
    std::fs::write(test.folder.path().join("font/liga.fea"), changed).unwrap();
    assert_eq!(test.names("fi", Some(sandbox)), ["f_l"]);
}

#[test]
fn glyphs_have_the_names_of_the_document() {
    let test = open("a.ufo", |project| {
        let lib = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>public.postscriptNames</key>
<dict><key>f</key><string>uni0066</string></dict></dict></plist>"#;
        std::fs::write(project.join("a.ufo/lib.plist"), lib).unwrap();
    });
    assert_eq!(test.names("fi", None), ["f", "i"]);
}

/// The masters do not match, so fontc makes no variable font of them: each still shapes.
#[test]
fn a_source_of_a_designspace_is_shaped_alone_with_its_own_code() {
    let designspace = r#"<?xml version="1.0" encoding="UTF-8"?>
<designspace format="4.1">
  <axes><axis tag="wght" name="Weight" minimum="100" maximum="900" default="100"/></axes>
  <sources>
    <source filename="a.ufo" name="Light"><location><dimension name="Weight" xvalue="100"/></location></source>
    <source filename="b.ufo" name="Bold"><location><dimension name="Weight" xvalue="900"/></location></source>
  </sources>
</designspace>"#;
    let test = open("font.designspace", |project| {
        std::fs::write(project.join("font.designspace"), designspace).unwrap();
        std::fs::write(project.join("b.ufo/features.fea"), LIGA).unwrap();
        let glyphs = project.join("b.ufo/glyphs");
        let stem = std::fs::read_to_string(glyphs.join("l.glif")).unwrap();
        let f = stem
            .replace(r#"name="l""#, r#"name="f""#)
            .replace("006C", "0066");
        std::fs::write(glyphs.join("f.glif"), f).unwrap();
    });
    let state = test.handle.snapshot();
    let bold = state.font.designspace().unwrap().masters[1].source;
    let shaped = test.ask(
        ShapeTest {
            source: Some(SourceId(bold.0)),
            ..line("fif")
        },
        None,
    );
    let shaped = shaped.unwrap();
    assert_eq!(shaped.error, None);
    let glyphs: Vec<_> = shaped
        .glyphs
        .iter()
        .map(|g| (&*g.name, g.x_advance))
        .collect();
    assert_eq!(glyphs, [("f_i", 500), ("f", 240)]);
    assert_eq!(test.names("fi", None), ["f", "i"]);
}

#[test]
#[ignore = "needs the corpus: cargo xtask corpus fetch"]
fn inria_sans_has_kerning_and_ligatures() {
    let cache = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/.cache");
    let path = cache.join("inria-sans/InriaSans-Regular.ufo");
    let work = tempfile::tempdir().unwrap();
    let (handle, _) = open_path(&path, work.path());
    let start = Instant::now();
    let kerned = ask(&handle, line("AV"), None).unwrap();
    println!("compiled and shaped in {:?}", start.elapsed());
    assert_eq!(kerned.error, None);
    let features = vec!["-kern".into()];
    let plain = ShapeTest {
        features,
        ..line("AV")
    };
    let plain = ask(&handle, plain, None).unwrap();
    assert!(kerned.glyphs[0].x_advance < plain.glyphs[0].x_advance);
    let names: Vec<_> = ask(&handle, line("fi fl"), None).unwrap().glyphs;
    let names: Vec<_> = names.iter().map(|g| &*g.name).collect();
    assert_eq!(names, ["fi", "space", "fl"]);
}
