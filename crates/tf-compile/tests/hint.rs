//! The ttfautohint adapter: its command line and failures with a fake program, and the real
//! program when it is there (ignored by default).
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use skrifa::raw::{FontRef, TableProvider, types::Tag};
use tf_compile::{Ttfautohint, compile_to_otf, compile_to_ttf};
use tf_ports::{HintOptions, Hinter, PortError};

const VARIABLE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/data/two-masters.designspace"
);

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

/// Compiled once: the font stores when it was made, so two compiles can differ.
fn ttf() -> Vec<u8> {
    static TTF: OnceLock<Vec<u8>> = OnceLock::new();
    TTF.get_or_init(|| compile_to_ttf(&fixture("min.ufo")).unwrap())
        .clone()
}

fn fake() -> Ttfautohint {
    Ttfautohint::new(env!("CARGO_BIN_EXE_fake-hinter"))
}

/// The fake program does what the limit says.
fn run_fake(limit: u16) -> Result<Vec<u8>, PortError> {
    let options = HintOptions {
        limit,
        ..HintOptions::default()
    };
    fake().hint_ttf(&ttf(), &options)
}

#[test]
fn the_programs_output_is_the_result() {
    assert_eq!(run_fake(200).unwrap(), ttf());
}

#[test]
fn a_failure_shows_the_exit_status_and_what_the_program_said() {
    let error = run_fake(1).unwrap_err();
    assert_eq!(error.code, "E_HINTING_FAILED");
    assert!(error.message.contains('3'), "{error}");
    assert!(
        error.message.ends_with(
            "args: --hinting-range-min=8 --hinting-range-max=50 --hinting-limit=1 --no-info \
             in.ttf out.ttf"
        ),
        "{error}"
    );
}

#[test]
fn a_program_that_hangs_is_stopped() {
    let start = Instant::now();
    let options = HintOptions {
        limit: 2,
        ..HintOptions::default()
    };
    let error = fake()
        .with_timeout(Duration::from_millis(200))
        .hint_ttf(&ttf(), &options)
        .unwrap_err();
    assert_eq!(error.code, "E_HINTING_FAILED");
    assert!(error.message.contains("did not finish"), "{error}");
    assert!(start.elapsed() < Duration::from_secs(30));
}

#[test]
fn a_program_that_writes_no_font_is_a_failure() {
    for limit in [3, 4] {
        assert_eq!(run_fake(limit).unwrap_err().code, "E_HINTING_FAILED");
    }
}

#[test]
fn much_output_neither_blocks_the_program_nor_fills_the_message() {
    let error = run_fake(5).unwrap_err();
    assert!(error.message.len() < 5000, "{}", error.message.len());
}

#[test]
fn a_missing_program_has_its_own_code() {
    let hinter = Ttfautohint::new("no/such/ttfautohint");
    let error = hinter
        .hint_ttf(&ttf(), &HintOptions::default())
        .unwrap_err();
    assert_eq!(error.code, "E_TOOL_MISSING");
    assert!(hinter.version().contains("E_TOOL_MISSING"));
}

#[test]
fn a_file_that_is_no_program_is_a_failure() {
    let hinter = Ttfautohint::new(fixture("min.ufo").join("metainfo.plist"));
    let error = hinter
        .hint_ttf(&ttf(), &HintOptions::default())
        .unwrap_err();
    assert_eq!(error.code, "E_HINTING_FAILED");
}

#[test]
fn only_static_truetype_fonts_are_hinted() {
    let otf = compile_to_otf(&fixture("min.ufo")).unwrap();
    let variable = compile_to_ttf(Path::new(VARIABLE)).unwrap();
    for font in [&otf[..], &variable[..], b"not a font"] {
        let error = fake().hint_ttf(font, &HintOptions::default()).unwrap_err();
        assert_eq!(error.code, "E_HINTING_FAILED");
    }
}

#[test]
fn the_version_is_the_first_line() {
    assert_eq!(fake().version(), "ttfautohint 0.0 (fake)");
}

/// The program to test with: `TTFAUTOHINT` when set, else the one `cargo xtask tools fetch`
/// unpacks.
fn real() -> Ttfautohint {
    let fetched = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.tools/ttfautohint-1.8.4/ttfautohint.exe");
    Ttfautohint::new(std::env::var_os("TTFAUTOHINT").map_or(fetched, PathBuf::from))
}

#[test]
#[ignore = "needs ttfautohint: cargo xtask tools fetch (Windows) or TTFAUTOHINT=<path>"]
fn hint_the_fixture_with_the_real_program() {
    let hinter = real();
    println!("{}", hinter.version());
    assert!(hinter.version().starts_with("ttfautohint 1.8.4"));

    let plain = ttf();
    let hinted = hinter.hint_ttf(&plain, &HintOptions::default()).unwrap();

    let (plain, hinted) = (
        FontRef::new(&plain).unwrap(),
        FontRef::new(&hinted).unwrap(),
    );
    for tag in [b"fpgm", b"prep", b"cvt "] {
        assert!(hinted.table_data(Tag::new(tag)).is_some(), "{tag:?}");
    }
    for tag in [b"cmap", b"name", b"hmtx", b"OS/2"] {
        let tag = Tag::new(tag);
        assert_eq!(
            plain.table_data(tag).map(|d| d.as_bytes().to_vec()),
            hinted.table_data(tag).map(|d| d.as_bytes().to_vec()),
            "{tag}"
        );
    }
    assert_eq!(
        plain.maxp().unwrap().num_glyphs(),
        hinted.maxp().unwrap().num_glyphs()
    );
}
