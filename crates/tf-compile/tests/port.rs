//! The `FontCompiler` port: a font from the model compiles to the same font as its files, its
//! includes are checked and copied, every error has a stable code, and no temporary folder is
//! left behind. Corpus tests need `cargo xtask corpus fetch`.

// A test binary: helpers outside `#[test]` functions unwrap too (clippy.toml covers tests only).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use skrifa::raw::TableProvider;
use skrifa::raw::types::GlyphId;
use skrifa::{FontRef, MetadataProvider, Tag};
use tempfile::TempDir;
use tf_compile::{CompileOptions, Compiler, compile_to_otf, compile_to_ttf, compile_to_ttf_with};
use tf_model::{Font, LibValue, Name};
use tf_ports::{CompileRequest, FontCompiler, PortError};

const DESIGNSPACE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<designspace format="4.1">
  <axes><axis tag="wght" name="Weight" minimum="100" maximum="900" default="100"/></axes>
  <sources>
    <source filename="masters/Light.ufo" name="Light"><location><dimension name="Weight" xvalue="100"/></location></source>
    <source filename="masters/Bold.ufo" name="Bold"><location><dimension name="Weight" xvalue="900"/></location></source>
  </sources>
</designspace>
"#;

fn repo(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(relative)
}

fn min_ufo() -> PathBuf {
    repo("tests/fixtures/min.ufo")
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// The fixture at `path`, with this feature code.
fn ufo(path: &Path, features: &str) {
    copy_dir(&min_ufo(), path);
    std::fs::write(path.join("features.fea"), features).unwrap();
}

fn load(path: &Path) -> Font {
    match path.extension().unwrap() == "designspace" {
        true => tf_io::load_designspace(path).unwrap().0,
        false => tf_io::load_ufo(path).unwrap().0,
    }
}

fn from(source: &Path) -> CompileRequest {
    CompileRequest {
        source: Some(source.to_path_buf()),
        ..CompileRequest::default()
    }
}

#[test]
fn a_temporary_folder_that_cannot_be_made_is_an_io_error_without_its_path() {
    let temp = TempDir::new().unwrap();
    let gone = temp.path().join("gone");
    let font = load(&min_ufo());
    let result = Compiler::with_temp(gone).compile_ttf(&font, &CompileRequest::default());
    let error = result.unwrap_err();
    assert_eq!(error.code, "E_IO");
    let name = temp.path().file_name().unwrap().to_str().unwrap();
    assert!(!error.message.contains(name), "{error}");
}

/// Runs `job` with a compiler whose temporary folder must be empty afterwards.
fn clean<T>(job: impl FnOnce(&Compiler) -> T) -> T {
    let temp = TempDir::new().unwrap();
    let result = job(&Compiler::with_temp(temp.path().to_path_buf()));
    assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
    result
}

fn ttf(font: &Font, request: &CompileRequest) -> Result<Vec<u8>, PortError> {
    clean(|compiler| compiler.compile_ttf(font, request))
}

fn otf(font: &Font, request: &CompileRequest) -> Result<Vec<u8>, PortError> {
    clean(|compiler| compiler.compile_otf(font, request))
}

/// Compares every table. Only the build time in `head`, and the checksum over it, may differ.
fn assert_same(a: &[u8], b: &[u8]) {
    let (a, b) = (FontRef::new(a).unwrap(), FontRef::new(b).unwrap());
    let tags = |font: &FontRef| -> Vec<Tag> {
        let records = font.table_directory().table_records();
        records.iter().map(|record| record.tag()).collect()
    };
    assert_eq!(tags(&a), tags(&b));
    for tag in tags(&a) {
        let table = |font: &FontRef| {
            let mut bytes = font.table_data(tag).unwrap().as_bytes().to_vec();
            if tag == Tag::new(b"head") {
                bytes[8..12].fill(0);
                bytes[20..36].fill(0);
            }
            bytes
        };
        assert!(table(&a) == table(&b), "{tag} differs");
    }
}

#[test]
fn the_model_compiles_to_the_same_fonts_as_its_ufo() {
    let (path, font) = (min_ufo(), load(&min_ufo()));

    assert_same(
        &ttf(&font, &from(&path)).unwrap(),
        &compile_to_ttf(&path).unwrap(),
    );
    assert_same(
        &otf(&font, &from(&path)).unwrap(),
        &compile_to_otf(&path).unwrap(),
    );
}

#[test]
fn a_font_that_was_never_saved_compiles() {
    let font = load(&min_ufo());

    assert!(ttf(&font, &CompileRequest::default()).is_ok());
    assert!(Compiler::default().version().contains("3.0.0"));
}

#[test]
fn a_designspace_compiles_to_the_same_variable_font_as_its_files() {
    let dir = TempDir::new().unwrap();
    // Different code that fontc can merge: the kerning varies.
    let kern = |value: i32| format!("feature kern {{ pos A O {value}; }} kern;");
    ufo(&dir.path().join("masters/Light.ufo"), &kern(-10));
    ufo(&dir.path().join("masters/Bold.ufo"), &kern(-50));
    let path = dir.path().join("Test.designspace");
    std::fs::write(&path, DESIGNSPACE).unwrap();
    let font = load(&path);

    let bytes = ttf(&font, &from(&path)).unwrap();

    let axes = FontRef::new(&bytes).unwrap().axes();
    assert_eq!(axes.get(0).unwrap().tag(), Tag::new(b"wght"));
    assert_same(&bytes, &compile_to_ttf(&path).unwrap());
    let error = otf(&font, &from(&path)).unwrap_err();
    assert_eq!(error.code, "E_COMPILE_FAILED");
}

#[test]
fn a_discrete_axis_is_a_panic_with_a_code() {
    let dir = TempDir::new().unwrap();
    let text = std::fs::read_to_string(repo(
        "crates/tf-compile/tests/data/discrete-axis.designspace",
    ));
    let path = dir.path().join("Test.designspace");
    let text = text.unwrap().replace("../../../../tests/fixtures/", "");
    std::fs::write(&path, text).unwrap();
    copy_dir(&min_ufo(), &dir.path().join("min.ufo"));

    let error = ttf(&load(&path), &from(&path)).unwrap_err();

    assert_eq!(error.code, "E_COMPILER_PANICKED", "{error}");
}

#[test]
fn feature_code_that_fontc_refuses_fails_with_a_code() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("font.ufo");
    ufo(&path, "feature liga { sub nowhere by A; } liga;");

    let error = ttf(&load(&path), &from(&path)).unwrap_err();

    assert_eq!(error.code, "E_COMPILE_FAILED", "{error}");
}

#[test]
fn feature_code_that_crashes_the_parser_is_a_panic_with_a_code() {
    let mut font = load(&min_ufo());
    let id = font.default_source();
    let mut source = Arc::clone(font.source(id).unwrap());
    Arc::make_mut(&mut source).features = "include;".into();
    font.replace_source(id, source).unwrap();

    let error = ttf(&font, &from(&min_ufo())).unwrap_err();

    assert_eq!(error.code, "E_COMPILER_PANICKED", "{error}");
}

#[test]
fn a_problem_of_the_font_names_the_file_of_the_user() {
    let mut font = load(&min_ufo());
    let id = font.glyphs().id_of("O").unwrap();
    let mut glyph = (**font.glyph(id).unwrap()).clone();
    let layer = glyph.layers.get_mut(&font.default_layer()).unwrap();
    Arc::make_mut(layer).width = 1e9;
    font.replace_glyph(id, Arc::new(glyph)).unwrap();

    let error = ttf(&font, &from(&min_ufo())).unwrap_err();

    assert_eq!(error.code, "E_PREFLIGHT_FAILED");
    assert!(error.message.contains("min.ufo"), "{error}");
    assert!(error.message.contains("\"O\""), "{error}");
}

#[test]
fn a_glyph_name_that_cannot_be_a_file_fails_with_a_code() {
    let mut font = load(&min_ufo());
    let id = font.glyphs().id_of("O").unwrap();
    let mut glyph = (**font.glyph(id).unwrap()).clone();
    glyph.name = Name::new("com0").unwrap();
    font.replace_glyph(id, Arc::new(glyph)).unwrap();

    let error = ttf(&font, &from(&min_ufo())).unwrap_err();

    assert_eq!(error.code, "E_COMPILE_FAILED", "{error}");
    assert!(error.message.contains("com0"), "{error}");
}

#[test]
fn production_names_that_collide_are_numbered_as_fontc_does() {
    let mut font = load(&min_ufo());
    let id = font.default_source();
    let mut source = Arc::clone(font.source(id).unwrap());
    let same = |name: &str| (name.to_owned(), LibValue::String("same".into()));
    let names = ["A", "O", "acute"].map(same).into_iter().collect();
    let lib = &mut Arc::make_mut(&mut source).lib;
    Arc::make_mut(lib).insert("public.postscriptNames".into(), LibValue::Dict(names));
    font.replace_source(id, source).unwrap();

    let ttf = ttf(&font, &CompileRequest::default()).unwrap();
    let otf = otf(&font, &CompileRequest::default()).unwrap();

    let (ttf, otf) = (FontRef::new(&ttf).unwrap(), FontRef::new(&otf).unwrap());
    let post = ttf.post().unwrap();
    let names: Vec<_> = (0..post.num_glyphs().unwrap())
        .filter_map(|gid| post.glyph_name(skrifa::raw::types::GlyphId16::new(gid)))
        .filter(|name| name.starts_with("same"))
        .collect();
    assert_eq!(names, ["same", "same.1", "same.2"]);
    // Each name leads to its own outline.
    for gid in 0..ttf.maxp().unwrap().num_glyphs() {
        let bounds = |font: &FontRef| {
            let size = skrifa::prelude::Size::unscaled();
            let metrics = font.glyph_metrics(size, skrifa::prelude::LocationRef::default());
            metrics
                .bounds(GlyphId::from(gid))
                .map(|b| (b.x_max.round(), b.y_max.round()))
                // An empty glyph has no bounds in CFF.
                .unwrap_or_default()
        };
        assert_eq!(bounds(&ttf), bounds(&otf), "glyph {gid}");
    }
}

// Includes

#[test]
fn includes_are_read_from_the_folder_of_the_font_and_from_its_ufo() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("font.ufo");
    ufo(
        &path,
        "# é\ninclude( features/kern.fea );\ninclude(own.fea);",
    );
    std::fs::write(path.join("own.fea"), "feature liga { sub A O by A; } liga;").unwrap();
    std::fs::create_dir(dir.path().join("features")).unwrap();
    let file = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
    file(
        "features/kern.fea",
        "feature kern { include(value.fea); } kern;",
    );
    file("features/value.fea", "pos A O -50;");

    let bytes = ttf(&load(&path), &from(&path)).unwrap();

    assert!(FontRef::new(&bytes).unwrap().gpos().is_ok());
    assert!(FontRef::new(&bytes).unwrap().gsub().is_ok());
    assert_same(&bytes, &compile_to_ttf(&path).unwrap());
}

#[test]
fn a_font_made_from_one_master_includes_from_the_ufo_of_that_master() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("masters/Light.ufo");
    // One file next to the UFO, and one in the folder of the designspace.
    ufo(&path, "include(own.fea);\ninclude(../common.fea);");
    let file = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
    file("masters/own.fea", "feature kern { pos A O -50; } kern;");
    file("common.fea", "feature liga { sub A O by A; } liga;");
    let request = CompileRequest {
        master: Some("masters/Light.ufo".into()),
        ..from(&dir.path().join("Test.designspace"))
    };

    let bytes = ttf(&load(&path), &request).unwrap();

    assert!(FontRef::new(&bytes).unwrap().gpos().is_ok());
    assert!(FontRef::new(&bytes).unwrap().gsub().is_ok());
}

#[test]
fn an_include_from_outside_is_refused_unless_the_user_shares_its_folder() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("family/font.ufo");
    ufo(&path, "include(../shared/kern.fea);");
    let shared = dir.path().join("shared");
    std::fs::create_dir(&shared).unwrap();
    std::fs::write(
        shared.join("kern.fea"),
        "feature kern { pos A O -50; } kern;",
    )
    .unwrap();
    let font = load(&path);

    let error = ttf(&font, &from(&path)).unwrap_err();
    assert_eq!(error.code, "E_PATH_OUTSIDE_PROJECT");
    assert!(error.message.contains("font.ufo"), "{error}");

    let request = CompileRequest {
        shared_features: Some(shared.clone()),
        ..from(&path)
    };
    let options = CompileOptions {
        shared_features: Some(shared.clone()),
    };
    assert_same(
        &ttf(&font, &request).unwrap(),
        &compile_to_ttf_with(&path, &options).unwrap(),
    );
}

#[test]
fn a_font_that_was_never_saved_includes_only_from_the_shared_folder() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("font.ufo");
    ufo(&path, "include(kern.fea);");
    std::fs::write(
        dir.path().join("kern.fea"),
        "feature kern { pos A O -50; } kern;",
    )
    .unwrap();
    let font = load(&path);

    let error = ttf(&font, &CompileRequest::default()).unwrap_err();
    assert_eq!(error.code, "E_PREFLIGHT_FAILED", "{error}");

    let request = CompileRequest {
        shared_features: Some(dir.path().to_path_buf()),
        ..CompileRequest::default()
    };
    assert!(ttf(&font, &request).is_ok());
}

// Corpus

#[test]
#[ignore = "needs corpus: cargo xtask corpus fetch"]
fn the_corpus_compiles_to_the_same_fonts_as_its_files() {
    let corpus = |path: &str| repo("tests/corpus/.cache").join(path);
    for style in [
        "Regular",
        "Italic",
        "Light",
        "LightItalic",
        "Bold",
        "BoldItalic",
    ] {
        let path = corpus(&format!("inria-sans/InriaSans-{style}.ufo"));
        let font = load(&path);
        let bytes = ttf(&font, &from(&path)).unwrap_or_else(|e| panic!("{style}: {e}"));
        assert_same(&bytes, &compile_to_ttf(&path).unwrap());
        let bytes = otf(&font, &from(&path)).unwrap_or_else(|e| panic!("{style}: {e}"));
        assert_same(&bytes, &compile_to_otf(&path).unwrap());
    }
    let path = corpus("exo-2/Exo2-Italic.designspace");
    let bytes = ttf(&load(&path), &from(&path)).unwrap();
    assert_same(&bytes, &compile_to_ttf(&path).unwrap());
}

#[test]
#[ignore = "needs corpus: cargo xtask corpus fetch"]
fn a_master_of_a_family_compiles_with_the_folder_of_the_family() {
    let family = repo("tests/corpus/.cache/fontc-testdata/fea_include_resolve");
    let path = family.join("sub/Bold.ufo");
    let request = CompileRequest {
        shared_features: Some(family),
        ..from(&path)
    };

    ttf(&load(&path), &request).unwrap();
}
