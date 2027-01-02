//! Builds the corpus families with the real adapters (M2 Step 11) into
//! `<target>/tmp/corpus-fonts/<family>-<profile>/`, where `tests/ci/check_fonts.py` checks the
//! files. Every glyph of every OTF draws the prepared outline exactly, every TTF draws it within
//! the tolerance of its quadratic curves, and every WOFF2 draws what its TTF draws.
//!
//! Needs `cargo xtask corpus fetch`; run it with
//! `cargo test -p tf-build --profile bench -- --ignored --nocapture`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use kurbo::{Affine, BezPath, ParamCurve, ParamCurveExtrema, PathEl, PathSeg, Point, Rect};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, GlyphId, MetadataProvider};
use tf_boolean::{Checked, Linesweeper};
use tf_build::{Build, CancelFlag, ExportProfile, ExportRequest};
use tf_compile::{Compiler, Ttfautohint, Woff2};
use tf_io::{FolderSink, load_designspace, load_ufo};
use tf_model::{Contour, Font, LibValue, PointKind};
use tf_ops::{ComponentPolicy, decompose};
use tf_ports::{CompileRequest, FontCompiler, PortError, Woff2Codec};

/// The most that the bounds of a TrueType outline may differ from the cubic ones, in units of
/// 1/1000 em: fontc's conversion may move a curve by 1, and rounding adds up to 0.5.
const TTF_TOLERANCE: f64 = 1.5;

/// The segments of each contour.
type Drawing = Vec<Vec<PathSeg>>;

/// Compiles and packs with the real tools, and checks what they draw.
#[derive(Default)]
struct Watched(Compiler);

impl FontCompiler for Watched {
    fn compile_ttf(&self, font: &Font, request: &CompileRequest) -> Result<Vec<u8>, PortError> {
        let bytes = self.0.compile_ttf(font, request)?;
        let flat = decompose(font, ComponentPolicy::DecomposeAll).unwrap().font;
        let (expected, found) = (outlines(&flat), drawings(&bytes));
        let upem = FontRef::new(&bytes).unwrap();
        let upem = upem.metrics(Size::unscaled(), LocationRef::default());
        let tolerance = TTF_TOLERANCE * f64::from(upem.units_per_em) / 1000.0;
        compare(&expected, &found, |expected, found| {
            let sides = bounds(expected).into_iter().zip(bounds(found));
            expected.len() == found.len()
                && sides.into_iter().all(|(a, b)| (a - b).abs() <= tolerance)
        });
        Ok(bytes)
    }

    fn compile_otf(&self, font: &Font, request: &CompileRequest) -> Result<Vec<u8>, PortError> {
        let bytes = self.0.compile_otf(font, request)?;
        compare(&outlines(font), &drawings(&bytes), |a, b| a == b);
        Ok(bytes)
    }

    fn version(&self) -> String {
        self.0.version()
    }
}

impl Woff2Codec for Watched {
    fn encode(&self, sfnt: &[u8]) -> Result<Vec<u8>, PortError> {
        let bytes = Woff2.encode(sfnt)?;
        let unpacked = woofwoof::decompress(&bytes).unwrap();
        assert!(drawings(&unpacked) == drawings(sfnt), "the WOFF2 differs");
        Ok(bytes)
    }
}

/// Every glyph is in both, and `same` accepts its two outlines.
fn compare(
    expected: &HashMap<String, Drawing>,
    found: &HashMap<String, Drawing>,
    same: impl Fn(&Drawing, &Drawing) -> bool,
) {
    for (name, path) in expected {
        let drawn = found
            .get(name)
            .unwrap_or_else(|| panic!("{name} is missing"));
        assert!(
            same(path, drawn),
            "{name}: expected {path:?}, drawn {drawn:?}"
        );
    }
    // The compiler adds `.notdef` to a font without one.
    let added = found.keys().filter(|name| !expected.contains_key(*name));
    assert!(added.clone().all(|name| name == ".notdef"), "{added:?}");
}

/// Left, bottom, right and top; all 0 for a glyph that draws nothing.
fn bounds(drawing: &Drawing) -> [f64; 4] {
    let boxes = drawing.iter().flatten().map(|s| s.bounding_box());
    let Rect { x0, y0, x1, y1 } = boxes.reduce(|a, b| a.union(b)).unwrap_or_default();
    [x0, y0, x1, y1]
}

/// The outline of each exported glyph of `font`, which has no components, by the glyph's name in
/// a font file.
fn outlines(font: &Font) -> HashMap<String, Drawing> {
    let lib = &font.source(font.default_source()).unwrap().lib;
    let renamed = match lib.get("public.postscriptNames") {
        Some(LibValue::Dict(names)) => Some(names),
        _ => None,
    };
    let left_out = match lib.get("public.skipExportGlyphs") {
        Some(LibValue::Array(names)) => &names[..],
        _ => &[],
    };
    let glyphs = font.glyphs().iter().filter_map(|(_, glyph)| {
        let layer = glyph.layers.get(&font.default_layer())?;
        let name = glyph.name.as_str();
        if left_out.contains(&LibValue::String(name.into())) {
            return None;
        }
        let name = match renamed.and_then(|names| names.get(name)) {
            Some(LibValue::String(new)) => new,
            _ => name,
        };
        let drawn: BezPath = layer.contours.iter().flat_map(path).collect();
        Some((name.to_owned(), contours(&drawn)))
    });
    glyphs.collect()
}

/// A closed cubic contour as a path that starts at its first point on the curve.
fn path(contour: &Contour) -> BezPath {
    let points = &contour.points;
    let on_curve = |p: &tf_model::Point| p.kind != PointKind::OffCurve;
    // A contour with no more than a point draws nothing.
    let Some(start) = points
        .iter()
        .position(on_curve)
        .filter(|_| points.len() > 1)
    else {
        return BezPath::new();
    };
    let at = |p: &tf_model::Point| Point::new(p.x, p.y);
    let mut path = BezPath::new();
    path.move_to(at(&points[start]));
    let mut handles = Vec::new();
    for point in points.iter().cycle().skip(start + 1).take(points.len()) {
        if !on_curve(point) {
            handles.push(at(point));
            continue;
        }
        match handles[..] {
            [] => path.line_to(at(point)),
            [a, b] => path.curve_to(a, b, at(point)),
            _ => panic!("the corpus has cubic curves only"),
        }
        handles.clear();
    }
    path.close_path();
    path
}

/// The contours of `path` as their segments. Lines of no length and the point where a contour
/// starts do not change what it draws: the first are left out, and each contour starts at its
/// lowest left corner.
fn contours(path: &BezPath) -> Drawing {
    let parts = path
        .elements()
        .chunk_by(|_, next| !matches!(next, PathEl::MoveTo(_)));
    let drawn = |segment: &PathSeg| !matches!(segment, PathSeg::Line(l) if l.p0 == l.p1);
    let segments = |part: &[PathEl]| {
        BezPath::from_vec(part.to_vec())
            .segments()
            .filter(drawn)
            .collect()
    };
    let mut contours: Drawing = parts.map(segments).collect();
    contours.retain(|contour| !contour.is_empty());
    for contour in &mut contours {
        let key = |s: &PathSeg| [s.start(), s.end()].map(|p| (p.x, p.y));
        let first = (0..contour.len())
            .min_by(|&a, &b| key(&contour[a]).partial_cmp(&key(&contour[b])).unwrap())
            .unwrap();
        contour.rotate_left(first);
    }
    contours
}

struct Pen(BezPath);

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((x, y));
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.0.quad_to((a, b), (x, y));
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.0.curve_to((a, b), (c, d), (x, y));
    }
    fn close(&mut self) {
        self.0.close_path();
    }
}

/// What each glyph of a font file draws, by name; a variable font at its default location.
fn drawings(bytes: &[u8]) -> HashMap<String, Drawing> {
    let font = FontRef::new(bytes).unwrap();
    let (names, glyphs) = (font.glyph_names(), font.outline_glyphs());
    let count = font.metrics(Size::unscaled(), LocationRef::default());
    let all = (0..count.glyph_count).map(|id| {
        let id = GlyphId::new(id);
        let mut pen = Pen(BezPath::new());
        let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
        glyphs.get(id).unwrap().draw(settings, &mut pen).unwrap();
        (names.get(id).unwrap().to_string(), contours(&pen.0))
    });
    all.collect()
}

/// One source of the corpus and what to build from it.
struct Family {
    /// The folder of its fonts starts with this.
    name: &'static str,
    /// Below the corpus cache.
    sources: &'static [&'static str],
    shared_features: Option<&'static str>,
    /// With the number of files of each source.
    profiles: &'static [(ExportProfile, usize)],
}

const FAMILIES: [Family; 3] = [
    Family {
        name: "inria-sans",
        sources: &[
            "inria-sans/InriaSans-Regular.ufo",
            "inria-sans/InriaSans-Italic.ufo",
            "inria-sans/InriaSans-Light.ufo",
            "inria-sans/InriaSans-LightItalic.ufo",
            "inria-sans/InriaSans-Bold.ufo",
            "inria-sans/InriaSans-BoldItalic.ufo",
        ],
        shared_features: None,
        profiles: &[(ExportProfile::Desktop, 2), (ExportProfile::Web, 1)],
    },
    // Not as a variable font: fontc cannot merge the feature code of its masters.
    Family {
        name: "source-sans",
        sources: &["source-sans-upright/Upright/SourceSans3VF-Upright.designspace"],
        shared_features: Some("source-sans-upright"),
        profiles: &[(ExportProfile::Desktop, 14), (ExportProfile::Web, 7)],
    },
    Family {
        name: "exo-2-italic",
        sources: &["exo-2/Exo2-Italic.designspace"],
        shared_features: None,
        profiles: &[(ExportProfile::Variable, 2), (ExportProfile::Desktop, 18)],
    },
];

fn load(path: &Path) -> Font {
    match path.extension().is_some_and(|e| e == "ufo") {
        true => load_ufo(path).unwrap().0,
        false => load_designspace(path).unwrap().0,
    }
}

#[test]
#[ignore = "needs the corpus: cargo xtask corpus fetch"]
fn the_corpus_builds_and_draws_its_prepared_outlines() {
    let cache = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/corpus/.cache");
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("corpus-fonts");
    // Files of an older run must not be checked again.
    if out.exists() {
        std::fs::remove_dir_all(&out).unwrap();
    }
    println!("{}", out.display());
    for family in &FAMILIES {
        for (source, &(profile, files)) in family
            .sources
            .iter()
            .flat_map(|source| family.profiles.iter().map(move |profile| (source, profile)))
        {
            let source = cache.join(source);
            let folder = format!("{}-{profile:?}", family.name).to_lowercase();
            let start = Instant::now();
            let tools = Watched::default();
            let build = Build {
                engine: &Checked(Linesweeper),
                compiler: &tools,
                hinter: &Ttfautohint::new("not used"),
                woff2: &tools,
                sink: &FolderSink::new(out.join(&folder)),
                clock: &|| start.elapsed(),
            };
            let request = ExportRequest {
                compile: CompileRequest {
                    source: Some(source.clone()),
                    shared_features: family.shared_features.map(|f| cache.join(f)),
                    master: None,
                },
                // The styles of one family share a folder, and so the name of the report.
                overwrite: true,
                ..ExportRequest::new(profile)
            };
            let plan = request.plan(&load(&source)).validate().unwrap();
            let report = build
                .run(plan, &CancelFlag::default(), &mut |_| {})
                .unwrap_or_else(|error| panic!("{}: {error}", source.display()));
            assert_eq!(report.outputs.len(), files, "{}", source.display());
            for output in &report.outputs {
                println!("{folder:22} {:42} {:>8} bytes", output.name, output.size);
            }
        }
    }
}

/// The comparison itself, so that it cannot pass everything.
#[test]
fn a_moved_or_missing_outline_is_found() {
    let square = BezPath::from_svg("M0 0L9 0L9 9Z").unwrap();
    let glyph = |name: &str, path: &BezPath| HashMap::from([(name.to_owned(), contours(path))]);
    let turned = BezPath::from_svg("M9 9L0 0L9 0L9 9Z").unwrap();
    let moved = Affine::translate((1.0, 0.0)) * square.clone();
    let differs = |found: HashMap<String, Drawing>| {
        let expected = glyph("a", &square);
        std::panic::catch_unwind(|| compare(&expected, &found, |a, b| a == b)).is_err()
    };

    assert!(!differs(glyph("a", &turned)));
    assert!(differs(glyph("a", &moved)));
    assert!(differs(glyph("a", &BezPath::new())));
    assert!(differs(glyph("b", &square)));
}
