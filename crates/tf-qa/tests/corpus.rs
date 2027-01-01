//! The checks on real families. They need the corpus (`cargo xtask corpus fetch`), so they are
//! ignored by default.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use tf_commands::query::{ExportProfile, Severity};
use tf_model::Font;

use ExportProfile::{Desktop, Variable, Web};

fn load(path: &str) -> Font {
    let cache = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/.cache");
    let path = cache.join(path);
    match path.extension().unwrap().to_str() {
        Some("ufo") => tf_io::load_ufo(&path).unwrap().0,
        _ => tf_io::load_designspace(&path).unwrap().0,
    }
}

/// The checks that stop the export, each once.
fn stops(path: &str, profile: ExportProfile) -> Vec<String> {
    let findings = tf_qa::run(&load(path), profile).into_iter();
    let mut ids: Vec<String> = findings
        .filter(|f| f.severity == Severity::Blocking)
        .map(|f| {
            println!("{path}: {} {}", f.check, f.message);
            f.check
        })
        .collect();
    ids.dedup();
    ids
}

/// ADR-0006 records what fontc 3.0.0 does with these families.
#[test]
#[ignore = "needs the corpus: cargo xtask corpus fetch"]
fn only_what_fontc_refuses_is_stopped() {
    for (path, profile) in [
        ("exo-2/Exo2-Italic.designspace", Variable),
        ("exo-2/Exo2-Italic.designspace", Web),
        ("exo-2/Exo2-Italic.designspace", Desktop),
        ("exo-2/Exo2.designspace", Desktop),
        (
            "source-sans-upright/Upright/SourceSans3VF-Upright.designspace",
            Desktop,
        ),
        ("inria-sans/InriaSans-Regular.ufo", Desktop),
        ("inria-sans/InriaSans-BoldItalic.ufo", Web),
    ] {
        assert_eq!(stops(path, profile), [""; 0], "{path} {profile:?}");
    }
    // Its masters have other substitutions.
    assert_eq!(stops("exo-2/Exo2.designspace", Variable), ["features"]);
}
