//! Builds with the real compiler, WOFF2 codec and folder: the files on the disk are readable
//! fonts with the names and the licence of the source, and the report describes them.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use skrifa::raw::TableProvider;
use skrifa::string::StringId;
use skrifa::{FontRef, MetadataProvider, Tag};
use tempfile::TempDir;
use tf_boolean::{Checked, Linesweeper};
use tf_build::{Build, BuildReport, CancelFlag, ExportProfile, ExportRequest, REPORT_FILE, Stage};
use tf_compile::{Compiler, Ttfautohint, Woff2};
use tf_io::{FolderSink, load_designspace, load_ufo};
use tf_model::{Font, LibValue};
use tf_ports::CompileRequest;

const DESIGNSPACE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<designspace format="4.1">
  <axes><axis tag="wght" name="Weight" minimum="400" maximum="700" default="400"/></axes>
  <sources>
    <source filename="Regular.ufo" name="Regular"><location><dimension name="Weight" xvalue="400"/></location></source>
    <source filename="Bold.ufo" name="Bold"><location><dimension name="Weight" xvalue="700"/></location></source>
  </sources>
</designspace>
"#;

const LICENCE: [(&str, StringId, &str); 3] = [
    (
        "copyright",
        StringId::COPYRIGHT_NOTICE,
        "Copyright 2027 Nobody",
    ),
    (
        "openTypeNameLicense",
        StringId::LICENSE_DESCRIPTION,
        "Free to test",
    ),
    (
        "openTypeNameLicenseURL",
        StringId::LICENSE_URL,
        "https://example.com/licence",
    ),
];

fn min_ufo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/min.ufo")
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        match entry.file_type().unwrap().is_dir() {
            true => copy_dir(&entry.path(), &target),
            false => drop(std::fs::copy(entry.path(), target).unwrap()),
        }
    }
}

fn licensed(mut font: Font) -> Font {
    let id = font.default_source();
    let mut source = (**font.source(id).unwrap()).clone();
    let info = Arc::make_mut(&mut source.font_info);
    for (key, _, value) in LICENCE {
        info.fields
            .insert(key.into(), LibValue::String(value.into()));
    }
    font.replace_source(id, Arc::new(source)).unwrap();
    font
}

fn build(font: &Font, source: &Path, out: &Path, profile: ExportProfile) -> BuildReport {
    let start = Instant::now();
    let build = Build {
        engine: &Checked(Linesweeper),
        compiler: &Compiler::default(),
        hinter: &Ttfautohint::new("not used"),
        woff2: &Woff2,
        sink: &FolderSink::new(out),
        clock: &|| start.elapsed(),
    };
    let request = ExportRequest {
        compile: CompileRequest {
            source: Some(source.into()),
            ..CompileRequest::default()
        },
        ..ExportRequest::new(profile)
    };
    let plan = request.plan(font).validate().unwrap();
    let report = build
        .run(plan, &CancelFlag::default(), &mut |_| {})
        .unwrap();

    let mut expected: BTreeSet<String> = report.outputs.iter().map(|o| o.name.clone()).collect();
    expected.insert(REPORT_FILE.into());
    let entries = std::fs::read_dir(out).unwrap();
    let found = entries.map(|e| e.unwrap().file_name().into_string().unwrap());
    assert_eq!(found.collect::<BTreeSet<_>>(), expected);
    let json = std::fs::read(out.join(REPORT_FILE)).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert_eq!(json, serde_json::to_value(&report).unwrap());
    assert!(report.compiler.contains("fontc"), "{}", report.compiler);
    assert!(report.timings.iter().any(|t| t.stage == Stage::Write));
    report
}

/// The font file `name`, unpacked when it is a WOFF2, after the checks for every font.
fn read(out: &Path, name: &str) -> Vec<u8> {
    let mut bytes = std::fs::read(out.join(name)).unwrap();
    if name.ends_with(".woff2") {
        assert!(bytes.starts_with(b"wOF2"));
        bytes = woofwoof::decompress(&bytes).unwrap();
    }
    let font = FontRef::new(&bytes).unwrap();
    for (_, id, value) in LICENCE {
        assert_eq!(string(&font, id), value, "{name}");
    }
    // .notdef, space, A, O, acute, Aacute.
    assert_eq!(font.maxp().unwrap().num_glyphs(), 6, "{name}");
    assert!(font.charmap().map('Á').is_some(), "{name}");
    for (tag, table) in [("head", 54), ("hhea", 36)] {
        let data = font.table_data(Tag::new(tag.as_bytes().try_into().unwrap()));
        assert_eq!(data.unwrap().len(), table, "{name}: {tag}");
    }
    font.os2().unwrap();
    font.post().unwrap();
    font.hmtx().unwrap();
    bytes
}

fn string(font: &FontRef, id: StringId) -> String {
    let string = font.localized_strings(id).english_or_first();
    string.unwrap().chars().collect()
}

#[test]
fn one_ufo_gives_desktop_and_web_fonts() {
    let temp = TempDir::new().unwrap();
    let font = licensed(load_ufo(&min_ufo()).unwrap().0);
    let (desktop, web) = (temp.path().join("desktop"), temp.path().join("web"));

    let report = build(&font, &min_ufo(), &desktop, ExportProfile::Desktop);
    build(&font, &min_ufo(), &web, ExportProfile::Web);

    assert_eq!(report.outputs.len(), 2);
    for output in &report.outputs {
        let size = std::fs::metadata(desktop.join(&output.name)).unwrap().len();
        assert_eq!(u64::from(output.size), size);
    }
    let files = [
        (&desktop, "TypefacedTest-Regular.ttf", "glyf"),
        (&desktop, "TypefacedTest-Regular.otf", "CFF "),
        (&web, "TypefacedTest-Regular.woff2", "glyf"),
    ];
    for (folder, name, outlines) in files {
        let bytes = read(folder, name);
        let font = FontRef::new(&bytes).unwrap();
        // The file name follows fontc's PostScript name.
        assert_eq!(
            string(&font, StringId::POSTSCRIPT_NAME),
            "TypefacedTest-Regular"
        );
        let tag = Tag::new(outlines.as_bytes().try_into().unwrap());
        assert!(font.table_data(tag).is_some(), "{name}");
        assert!(font.fvar().is_err(), "{name}");
    }
}

#[test]
fn a_designspace_gives_a_variable_font() {
    let temp = TempDir::new().unwrap();
    let source = temp.path().join("Test.designspace");
    std::fs::write(&source, DESIGNSPACE).unwrap();
    for ufo in ["Regular.ufo", "Bold.ufo"] {
        copy_dir(&min_ufo(), &temp.path().join(ufo));
    }
    let font = licensed(load_designspace(&source).unwrap().0);
    let out = temp.path().join("out");

    build(&font, &source, &out, ExportProfile::Variable);

    for name in ["TypefacedTest[wght].ttf", "TypefacedTest[wght].woff2"] {
        let bytes = read(&out, name);
        let font = FontRef::new(&bytes).unwrap();
        let axis = font.axes().get(0).unwrap();
        assert_eq!(
            (axis.tag(), axis.min_value(), axis.max_value()),
            (Tag::new(b"wght"), 400.0, 700.0)
        );
        font.glyf().unwrap();
    }
}
