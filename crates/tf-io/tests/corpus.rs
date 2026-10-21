//! Corpus round trip (G1) and the full-load timing. They need the pinned corpus:
//! `cargo xtask corpus fetch`, then `cargo test -p tf-io -- --ignored --nocapture`.

// A test binary: helpers outside `#[test]` functions unwrap too (clippy.toml covers tests only).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::{Path, PathBuf};
use std::time::Instant;

use common::{TempDir, check_g1, check_g1_designspace, error_chain};

fn corpus_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/.cache")
}

/// Every `*.ufo` folder under the corpus cache, sorted.
fn corpus_ufos() -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if path.extension().is_some_and(|e| e == "ufo") {
                    out.push(path);
                } else {
                    walk(&path, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(&corpus_root(), &mut out);
    out.sort();
    out
}

/// UFOs that `norad::Font::load` refuses, with the reason; the selection rule leaves them
/// out of G1. These are fontc test inputs for other tools' behaviour.
const REFUSED_BY_NORAD: &[(&str, &str)] = &[
    (
        "fontc-testdata/CustomBaseTableInFea.ufo",
        "layer `{600}` (folder `glyphs.{600}`) has no contents.plist",
    ),
    (
        "fontc-testdata/Ufo2Kern-Regular.ufo",
        "glyphs/bar.glif is empty (norad: wrong first XML element in glif file)",
    ),
    (
        "fontc-testdata/fea_include_ufo/FeaInc-Regular.ufo",
        "layer `{600}` (folder `glyphs.{600}`) has no contents.plist",
    ),
];

#[test]
#[ignore = "needs corpus: cargo xtask corpus fetch"]
fn every_corpus_ufo_that_norad_loads_passes_g1() {
    let ufos = corpus_ufos();
    assert!(
        !ufos.is_empty(),
        "no corpus: run `cargo xtask corpus fetch`"
    );
    let root = corpus_root();
    let (mut accepted, mut refused, mut baseline_failed) = (0, Vec::new(), Vec::new());
    for ufo in &ufos {
        let rel = ufo
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if let Err(e) = norad::Font::load(ufo) {
            refused.push((rel, error_chain(&e)));
            continue;
        }
        accepted += 1;
        let scratch = TempDir::new("corpus");
        let report = check_g1(ufo, scratch.path());
        println!("ACCEPTED {rel}");
        if let Some(reason) = &report.baseline_save_failed {
            println!("  norad cannot save it (G1(a) skipped): {reason}");
            baseline_failed.push(rel.clone());
        }
        for kept in &report.kept_extra_files {
            println!("  kept unknown file: {kept}");
        }
        for loss in &report.losses {
            println!("  G1(d): {loss}");
        }
    }
    for (rel, reason) in &refused {
        println!("REFUSED BY NORAD {rel}: {reason}");
    }
    println!(
        "G1 corpus: {} UFOs, {accepted} accepted, {} refused by norad, {} that norad cannot save",
        ufos.len(),
        refused.len(),
        baseline_failed.len()
    );
    let listed: Vec<&str> = REFUSED_BY_NORAD.iter().map(|(rel, _)| *rel).collect();
    let found: Vec<&str> = refused.iter().map(|(rel, _)| rel.as_str()).collect();
    assert_eq!(found, listed, "update REFUSED_BY_NORAD");
}

/// Every `*.designspace` file under the corpus cache, sorted.
fn corpus_designspaces() -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if path.extension().is_none_or(|e| e != "ufo") {
                    walk(&path, out);
                }
            } else if path.extension().is_some_and(|e| e == "designspace") {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(&corpus_root(), &mut out);
    out.sort();
    out
}

/// Why norad cannot load a designspace or one of its UFOs; `None` when all load.
fn norad_refusal(path: &Path) -> Option<String> {
    let doc = match norad::designspace::DesignSpaceDocument::load(path) {
        Ok(doc) => doc,
        Err(e) => return Some(error_chain(&e)),
    };
    let root = path.parent().unwrap();
    doc.sources.iter().find_map(|source| {
        norad::Font::load(root.join(&source.filename))
            .err()
            .map(|e| format!("{}: {}", source.filename, error_chain(&e)))
    })
}

/// Designspaces the selection rule leaves out: norad cannot load the file or one of its UFOs.
/// Both name a UFO in `REFUSED_BY_NORAD`.
const DESIGNSPACES_REFUSED_BY_NORAD: &[&str] = &[
    "fontc-testdata/fea_include.designspace",
    "fontc-testdata/ufo2_kern.designspace",
];

/// Designspaces whose source `filename` leaves the designspace's folder (`../x.ufo`): tf-io
/// refuses them with `E_PATH_OUTSIDE_PROJECT` (Step 10: paths are untrusted).
const DESIGNSPACES_WITH_OUTSIDE_SOURCES: &[&str] = &[
    "fontc-testdata/dspace_rules/Basic.designspace",
    "fontc-testdata/dspace_rules/CustomFeatures.designspace",
    "fontc-testdata/dspace_rules/Last.designspace",
];

#[test]
#[ignore = "needs corpus: cargo xtask corpus fetch"]
fn every_corpus_designspace_that_norad_loads_passes_g1() {
    let designspaces = corpus_designspaces();
    assert!(
        !designspaces.is_empty(),
        "no corpus: run `cargo xtask corpus fetch`"
    );
    let root = corpus_root();
    let (mut refused, mut outside) = (Vec::new(), Vec::new());
    for path in &designspaces {
        let rel = path
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if let Some(reason) = norad_refusal(path) {
            println!("REFUSED BY NORAD {rel}: {reason}");
            refused.push(rel);
            continue;
        }
        // A source outside the designspace's folder is refused on purpose (untrusted paths).
        if let Err(e) = tf_io::load_designspace(path)
            && e.code() == "E_PATH_OUTSIDE_PROJECT"
        {
            println!("REFUSED BY TF-IO {rel}: {e}");
            outside.push(rel);
            continue;
        }
        let scratch = TempDir::new("corpus-ds");
        let losses = check_g1_designspace(path, scratch.path());
        println!("ACCEPTED {rel}");
        for loss in &losses {
            println!("  G1(d): {loss}");
        }
    }
    println!(
        "G1 designspace corpus: {} files, {} refused by norad, {} with a source outside their folder",
        designspaces.len(),
        refused.len(),
        outside.len()
    );
    assert_eq!(
        refused, DESIGNSPACES_REFUSED_BY_NORAD,
        "update DESIGNSPACES_REFUSED_BY_NORAD"
    );
    assert_eq!(
        outside, DESIGNSPACES_WITH_OUTSIDE_SOURCES,
        "update DESIGNSPACES_WITH_OUTSIDE_SOURCES"
    );
}

#[test]
#[ignore = "needs corpus: cargo xtask corpus fetch"]
fn loading_one_inria_sans_style_is_timed() {
    let ufo = corpus_root().join("inria-sans/InriaSans-Regular.ufo");
    let start = Instant::now();
    let (font, _) = tf_io::load_ufo(&ufo).unwrap();
    let elapsed = start.elapsed();
    // §10.4: full load < 2 s. Printed, not gated: shared CI runners are noisy, and a local
    // debug run is slower (Step 14 records a release run).
    println!(
        "full load of InriaSans-Regular ({} glyphs): {elapsed:?}",
        font.glyphs().len()
    );
    assert_eq!(font.glyphs().len(), 591);
}
