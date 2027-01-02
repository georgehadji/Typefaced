//! The pipeline with a compiler, hinter, WOFF2 codec and output sink that only record what they
//! get: the files of each profile, the report, the order of the stages, problems, and
//! cancelling.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kurbo::BezPath;
use tf_boolean::{Checked, Linesweeper};
use tf_build::{
    Build, BuildError, BuildReport, CancelFlag, ExportProfile, ExportRequest, Progress,
    REPORT_FILE, Stage,
};
use tf_commands::query::Severity;
use tf_commands::{CommandError, ErrorCode};
use tf_geometry::{BooleanEngine, BooleanError};
use tf_interp::InterpError;
use tf_model::{
    Axis, Component, Contour, Designspace, Dimension, Font, Glyph, GlyphLayer, Instance, LayerId,
    LibValue, Master, Name, Point, PointKind, Source, SourceId, SourceLayer, Transform,
};
use tf_ports::{
    CompileRequest, FontCompiler, HintOptions, Hinter, OutputSink, PortError, Woff2Codec,
};

use ExportProfile::{Desktop, Variable, Web};

const ENGINE: Checked<Linesweeper> = Checked(Linesweeper);

// --- the fakes ---

/// A font given to the compiler.
struct Compiled {
    call: String,
    font: Font,
    request: CompileRequest,
}

/// Every port in one. Its "fonts" are texts such as `woff2(hinted(ttf(Test Bold)))`.
#[derive(Default)]
struct Tools {
    compiled: Mutex<Vec<Compiled>>,
    calls: Mutex<Vec<String>>,
    /// Names and contents, in the order of the writes.
    files: Mutex<Vec<(String, String)>>,
    /// The file that is there already.
    exists: Option<&'static str>,
    /// How often the clock was read: every look takes a second.
    ticks: AtomicU64,
    /// The call that fails, or the file.
    fails: Option<&'static str>,
}

impl Tools {
    fn make(&self, tool: &str, what: &str) -> Result<Vec<u8>, PortError> {
        let made = format!("{tool}({what})");
        self.calls.lock().unwrap().push(made.clone());
        match self.fails == Some(tool) {
            true => Err(PortError::new("E_COMPILE_FAILED", format!("no {made}"))),
            false => Ok(made.into_bytes()),
        }
    }

    fn compile(
        &self,
        kind: &str,
        font: &Font,
        from: &CompileRequest,
    ) -> Result<Vec<u8>, PortError> {
        let info = &font.source(font.default_source()).unwrap().font_info;
        let call = format!("{kind}({})", info.style_name().unwrap());
        self.compiled.lock().unwrap().push(Compiled {
            call,
            font: font.clone(),
            request: from.clone(),
        });
        self.make(kind, info.style_name().unwrap())
    }

    fn files(&self) -> Vec<(String, String)> {
        self.files.lock().unwrap().clone()
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    /// The font that `call` compiled.
    fn font(&self, call: &str) -> Font {
        let compiled = self.compiled.lock().unwrap();
        compiled
            .iter()
            .find(|c| c.call == call)
            .unwrap()
            .font
            .clone()
    }
}

impl FontCompiler for Tools {
    fn compile_ttf(&self, font: &Font, from: &CompileRequest) -> Result<Vec<u8>, PortError> {
        self.compile("ttf", font, from)
    }

    fn compile_otf(&self, font: &Font, from: &CompileRequest) -> Result<Vec<u8>, PortError> {
        self.compile("otf", font, from)
    }

    fn version(&self) -> String {
        "fake".into()
    }
}

impl Hinter for Tools {
    fn hint_ttf(&self, ttf: &[u8], _: &HintOptions) -> Result<Vec<u8>, PortError> {
        self.make("hinted", std::str::from_utf8(ttf).unwrap())
    }

    fn version(&self) -> String {
        "fake".into()
    }
}

impl Woff2Codec for Tools {
    fn encode(&self, sfnt: &[u8]) -> Result<Vec<u8>, PortError> {
        self.make("woff2", std::str::from_utf8(sfnt).unwrap())
    }
}

impl OutputSink for Tools {
    fn check(&self, name: &str, overwrite: bool) -> Result<(), PortError> {
        match self.exists == Some(name) && !overwrite {
            true => Err(PortError::new("E_TARGET_EXISTS", format!("{name} exists"))),
            false => Ok(()),
        }
    }

    fn write(&self, name: &str, bytes: &[u8], overwrite: bool) -> Result<(), PortError> {
        self.check(name, overwrite)?;
        if self.fails == Some(name) {
            return Err(PortError::new("E_SAVE_FAILED", format!("no {name}")));
        }
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        self.files.lock().unwrap().push((name.into(), text));
        Ok(())
    }
}

/// The real engine, which calls `before` with the number of the call, from 1. An error is
/// returned in place of the result.
struct Engine<F> {
    calls: AtomicUsize,
    before: F,
}

fn engine<F>(before: F) -> Engine<F> {
    Engine {
        calls: AtomicUsize::new(0),
        before,
    }
}

impl<F: Fn(usize) -> Result<(), BooleanError> + Send + Sync> BooleanEngine for Engine<F> {
    fn remove_overlap(&self, path: &BezPath) -> Result<BezPath, BooleanError> {
        (self.before)(self.calls.fetch_add(1, Ordering::SeqCst) + 1)?;
        ENGINE.remove_overlap(path)
    }

    fn union(&self, a: &BezPath, b: &BezPath) -> Result<BezPath, BooleanError> {
        ENGINE.union(a, b)
    }

    fn intersection(&self, a: &BezPath, b: &BezPath) -> Result<BezPath, BooleanError> {
        ENGINE.intersection(a, b)
    }

    fn difference(&self, a: &BezPath, b: &BezPath) -> Result<BezPath, BooleanError> {
        ENGINE.difference(a, b)
    }
}

// --- the fonts ---

fn name(s: &str) -> Name {
    Name::new(s).unwrap()
}

fn square(x: f64, size: f64) -> Contour {
    let corners = [(x, 0.0), (x + size, 0.0), (x + size, size), (x, size)];
    Contour::new(
        corners
            .map(|(x, y)| Point::new(x, y, PointKind::Line))
            .to_vec(),
    )
}

fn component(base: &str, x_offset: f64) -> Component {
    Component {
        base: name(base),
        transform: Transform {
            x_scale: 1.0,
            xy_scale: 0.0,
            yx_scale: 0.0,
            y_scale: 1.0,
            x_offset,
            y_offset: 0.0,
        },
        identifier: None,
        lib: None,
    }
}

fn drawn(contours: Vec<Contour>, components: Vec<Component>) -> GlyphLayer {
    GlyphLayer {
        width: 600.0,
        contours,
        components,
        ..GlyphLayer::default()
    }
}

fn coded(c: char, layer: GlyphLayer) -> GlyphLayer {
    GlyphLayer {
        codepoints: [c].into(),
        ..layer
    }
}

fn source(index: u32, style: &str) -> Source {
    let mut source = Source::new(SourceLayer::new(LayerId(index), name("public.default")));
    let fields = &mut Arc::make_mut(&mut source.font_info).fields;
    for (key, value) in [("unitsPerEm", 1000), ("ascender", 800), ("descender", -200)] {
        fields.insert(key.into(), LibValue::Integer(value));
    }
    fields.insert("familyName".into(), LibValue::String("Test".into()));
    fields.insert("styleName".into(), LibValue::String(style.into()));
    source
}

/// Fills the layers `0..layers`. `A` is two squares that overlap, off the grid; `Aacute` is `A`
/// and a mark beside it.
fn add_glyphs(font: &mut Font, layers: u32) {
    let overlapping = || drawn(vec![square(0.0, 300.2), square(100.0, 400.2)], vec![]);
    let glyphs = [
        (".notdef", drawn(vec![square(0.0, 500.0)], vec![])),
        ("space", coded(' ', drawn(vec![], vec![]))),
        ("A", coded('A', overlapping())),
        ("acute", drawn(vec![square(0.0, 50.0)], vec![])),
        (
            "Aacute",
            coded(
                'Á',
                drawn(vec![], vec![component("A", 0.0), component("acute", 540.0)]),
            ),
        ),
    ];
    for (glyph_name, layer) in glyphs {
        let mut glyph = Glyph::new(name(glyph_name));
        for id in 0..layers {
            glyph.layers.insert(LayerId(id), Arc::new(layer.clone()));
        }
        font.insert_glyph(Arc::new(glyph)).unwrap();
    }
}

fn single() -> Font {
    let mut font = Font::new(SourceId(0), source(0, "Regular")).unwrap();
    add_glyphs(&mut font, 1);
    font
}

fn at(weight: f64) -> Vec<Dimension> {
    vec![Dimension {
        name: "Weight".into(),
        xvalue: Some(weight),
        ..Dimension::default()
    }]
}

fn master(source: u32, layer: Option<LayerId>, weight: f64) -> Master {
    Master {
        name: None,
        familyname: None,
        stylename: None,
        filename: format!("masters/{source}.ufo"),
        source: SourceId(source),
        layer,
        localised_family_names: Vec::new(),
        location: at(weight),
    }
}

/// The masters Light and Bold, and one at 50 in a layer of Light that holds only `A`.
fn family(instances: &[(&str, f64)]) -> Font {
    let mut light = source(0, "Light");
    light
        .layers
        .push(SourceLayer::new(LayerId(9), name("medium")));
    let mut font = Font::new(SourceId(0), light).unwrap();
    font.add_source(SourceId(1), source(1, "Bold")).unwrap();
    add_glyphs(&mut font, 2);
    let id = font.glyphs().id_of("A").unwrap();
    let mut a = (**font.glyph(id).unwrap()).clone();
    let drawing = Arc::clone(&a.layers[&LayerId(0)]);
    a.layers.insert(LayerId(9), drawing);
    font.replace_glyph(id, Arc::new(a)).unwrap();
    let instance = |(style, weight): &(&str, f64)| Instance {
        familyname: Some("Test".into()),
        stylename: Some((*style).into()),
        location: at(*weight),
        ..Instance::default()
    };
    font.set_designspace(Some(Designspace {
        axes: vec![Axis {
            name: "Weight".into(),
            tag: "wght".into(),
            minimum: Some(0.0),
            maximum: Some(100.0),
            ..Axis::default()
        }],
        masters: vec![
            master(0, Some(LayerId(0)), 0.0),
            master(0, Some(LayerId(9)), 50.0),
            master(1, None, 100.0),
        ],
        instances: instances.iter().map(instance).collect(),
        ..Designspace::default()
    }))
    .unwrap();
    font
}

// --- runs ---

fn run(tools: &Tools, font: &Font, request: ExportRequest) -> Result<BuildReport, BuildError> {
    run_with(
        tools,
        &ENGINE,
        font,
        request,
        &CancelFlag::default(),
        &mut |_| {},
    )
}

fn run_with<E: BooleanEngine>(
    tools: &Tools,
    engine: &E,
    font: &Font,
    request: ExportRequest,
    cancel: &CancelFlag,
    progress: &mut dyn FnMut(Progress),
) -> Result<BuildReport, BuildError> {
    let build = Build {
        engine,
        compiler: tools,
        hinter: tools,
        woff2: tools,
        sink: tools,
        clock: &|| Duration::from_secs(tools.ticks.fetch_add(1, Ordering::SeqCst)),
    };
    build.run(request.plan(font).validate()?, cancel, progress)
}

/// Name and contents of every font file.
fn outputs(font: &Font, request: ExportRequest) -> Vec<(String, String)> {
    let tools = Tools::default();
    run(&tools, font, request).unwrap();
    let mut files = tools.files();
    assert_eq!(files.pop().unwrap().0, REPORT_FILE);
    files
}

fn list(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    let owned = |&(name, text): &(&str, &str)| (name.into(), text.into());
    expected.iter().map(owned).collect()
}

fn hinted(profile: ExportProfile) -> ExportRequest {
    ExportRequest {
        hint: Some(HintOptions::default()),
        ..ExportRequest::new(profile)
    }
}

fn layer(font: &Font, glyph: &str) -> GlyphLayer {
    let id = font.glyphs().id_of(glyph).unwrap();
    (*font.glyph(id).unwrap().layers[&font.default_layer()]).clone()
}

// --- the outputs of each profile ---

#[test]
fn one_source_gives_a_ttf_and_an_otf_or_a_woff2() {
    assert_eq!(
        outputs(&single(), ExportRequest::new(Desktop)),
        list(&[
            ("Test-Regular.ttf", "ttf(Regular)"),
            ("Test-Regular.otf", "otf(Regular)"),
        ])
    );
    assert_eq!(
        outputs(&single(), ExportRequest::new(Web)),
        list(&[("Test-Regular.woff2", "woff2(ttf(Regular))")])
    );
}

#[test]
fn a_designspace_gives_its_instances() {
    let font = family(&[("Thin", 0.0), ("Medium", 50.0)]);
    assert_eq!(
        outputs(&font, ExportRequest::new(Desktop)),
        list(&[
            ("Test-Thin.ttf", "ttf(Thin)"),
            ("Test-Thin.otf", "otf(Thin)"),
            ("Test-Medium.ttf", "ttf(Medium)"),
            ("Test-Medium.otf", "otf(Medium)"),
        ])
    );
}

#[test]
fn a_designspace_without_instances_gives_its_masters_but_no_layer_master() {
    assert_eq!(
        outputs(&family(&[]), ExportRequest::new(Web)),
        list(&[
            ("Test-Light.woff2", "woff2(ttf(Light))"),
            ("Test-Bold.woff2", "woff2(ttf(Bold))"),
        ])
    );
}

#[test]
fn a_designspace_gives_one_variable_font_with_its_outlines_as_they_are() {
    let font = family(&[("Medium", 50.0)]);
    let tools = Tools::default();

    let built = run(&tools, &font, ExportRequest::new(Variable)).unwrap();

    let names: Vec<_> = built.outputs.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, ["Test[wght].ttf", "Test[wght].woff2"]);
    assert_eq!(tools.calls(), ["ttf(Light)", "woff2(ttf(Light))"]);
    assert_eq!(tools.font("ttf(Light)"), font);
}

#[test]
fn hinting_is_for_static_ttfs() {
    assert_eq!(
        outputs(&single(), hinted(Desktop)),
        list(&[
            ("Test-Regular.ttf", "hinted(ttf(Regular))"),
            ("Test-Regular.otf", "otf(Regular)"),
        ])
    );
    assert_eq!(
        outputs(&single(), hinted(Web)),
        list(&[("Test-Regular.woff2", "woff2(hinted(ttf(Regular)))")])
    );
    let error = run(&Tools::default(), &family(&[]), hinted(Variable)).unwrap_err();
    assert_eq!(error, BuildError::HintedVariable);
    assert_eq!(CommandError::from(error).code, ErrorCode::InvalidField);
}

// --- file names ---

fn with_info(mut font: Font, fields: &[(&str, &str)]) -> Font {
    let id = font.default_source();
    let mut source = (**font.source(id).unwrap()).clone();
    let info = Arc::make_mut(&mut source.font_info);
    for (key, value) in fields {
        info.fields
            .insert((*key).into(), LibValue::String((*value).into()));
    }
    font.replace_source(id, Arc::new(source)).unwrap();
    font
}

/// The name of the first file of `font`, whose font info has `fields` too.
fn file_name(font: Font, fields: &[(&str, &str)], profile: ExportProfile) -> String {
    let font = with_info(font, fields);
    outputs(&font, ExportRequest::new(profile)).remove(0).0
}

#[test]
fn a_static_file_has_the_postscript_name_and_a_variable_one_its_family_and_axes() {
    let set = [("postscriptFontName", "TestPS-Rg")];
    assert_eq!(file_name(single(), &set, Web), "TestPS-Rg.woff2");
    let typographic = [
        ("openTypeNamePreferredFamilyName", "Big Test"),
        ("openTypeNamePreferredSubfamilyName", "Semi Bold"),
    ];
    assert_eq!(
        file_name(single(), &typographic, Web),
        "BigTest-SemiBold.woff2"
    );
    let unsafe_name = [("postscriptFontName", "../Te|st:é?-Rg")];
    assert_eq!(file_name(single(), &unsafe_name, Web), "..Test-Rg.woff2");
    let italic = [("styleName", "Light Italic")];
    assert_eq!(
        file_name(family(&[]), &italic, Variable),
        "Test-Italic[wght].ttf"
    );
}

#[test]
fn a_style_without_a_usable_name_stops_the_build() {
    for (font, key, profile) in [
        (single(), "postscriptFontName", Web),
        (family(&[]), "familyName", Variable),
    ] {
        let tools = Tools::default();
        let font = with_info(font, &[(key, "é")]);
        let error = run(&tools, &font, ExportRequest::new(profile)).unwrap_err();
        assert!(error.to_string().contains("PostScript name"), "{error}");
        assert!(tools.calls().is_empty());
    }
}

#[test]
fn two_styles_with_one_file_name_stop_the_build_before_any_compile() {
    let tools = Tools::default();
    let font = family(&[("Semi Bold", 50.0), ("SemiBOLD", 60.0)]);

    let error = run(&tools, &font, ExportRequest::new(Web)).unwrap_err();

    let message = error.to_string();
    assert!(message.contains("Semi Bold"), "{message}");
    assert!(message.contains("SemiBOLD"), "{message}");
    assert!(tools.calls().is_empty());
    let error = CommandError::from(error);
    assert_eq!(error.code, ErrorCode::PreflightFailed);
    assert_eq!(error.message.lines().count(), 2, "{error}");
}

// --- the report and the files ---

#[test]
fn the_report_is_written_last_and_has_every_field() {
    let tools = Tools::default();
    let mut font = single();
    font.remove_glyph(font.glyphs().id_of(".notdef").unwrap())
        .unwrap();
    let request = ExportRequest {
        revision: 7,
        compile: CompileRequest {
            shared_features: Some("C:/private/shared".into()),
            ..CompileRequest::default()
        },
        ..hinted(Web)
    };

    run(&tools, &font, request).unwrap();

    let (name, text) = tools.files().pop().unwrap();
    assert_eq!(name, "build-report.json");
    assert!(!text.contains("private"), "{text}");
    let mut report: serde_json::Value = serde_json::from_str(&text).unwrap();
    let findings = report["findings"].take();
    assert_eq!(findings[0]["check"], "notdef");
    assert_eq!(
        report,
        serde_json::json!({
            "revision": 7,
            "profile": "web",
            "hinting": { "tool": "fake", "rangeMin": 8, "rangeMax": 50, "limit": 200 },
            "sharedFeatures": true,
            "compiler": "fake",
            "findings": null,
            "outputs": [{
                "name": "Test-Regular.woff2",
                "style": "Test Regular",
                "size": 27,
                "sha256": "959466e7a8079b5039df932dcbeb7b4b95e44e41e8703c5ee0a1058125ca0513",
            }],
            "timings": [
                { "stage": "instance", "milliseconds": 1000 },
                { "stage": "prepare", "milliseconds": 1000 },
                { "stage": "compile", "milliseconds": 1000 },
                { "stage": "hint", "milliseconds": 1000 },
                { "stage": "pack", "milliseconds": 1000 },
                { "stage": "write", "milliseconds": 1000 },
            ],
        })
    );
}

#[test]
fn a_file_that_exists_stops_the_build_before_any_compile_unless_it_may_be_replaced() {
    for file in ["Test-Regular.otf", REPORT_FILE] {
        let tools = Tools {
            exists: Some(file),
            ..Tools::default()
        };
        let error = run(&tools, &single(), ExportRequest::new(Desktop)).unwrap_err();
        assert_eq!(CommandError::from(error).code, ErrorCode::TargetExists);
        assert!(tools.calls().is_empty() && tools.files().is_empty());

        let request = ExportRequest {
            overwrite: true,
            ..ExportRequest::new(Desktop)
        };
        run(&tools, &single(), request).unwrap();
        assert_eq!(tools.files().len(), 3);
    }
}

#[test]
fn a_failed_write_leaves_no_report() {
    let tools = Tools {
        fails: Some("Test-Regular.otf"),
        ..Tools::default()
    };
    let error = run(&tools, &single(), ExportRequest::new(Desktop)).unwrap_err();
    assert_eq!(CommandError::from(error).code, ErrorCode::SaveFailed);
    assert_eq!(tools.files(), list(&[("Test-Regular.ttf", "ttf(Regular)")]));
}

// --- what the compiler gets ---

#[test]
fn static_outlines_are_merged_and_rounded_and_only_the_otf_loses_its_components() {
    let mut font = single();
    let id = font.glyphs().id_of("acute").unwrap();
    let mut acute = (**font.glyph(id).unwrap()).clone();
    let mut clockwise = square(0.0, 50.0);
    clockwise.points.reverse();
    let drawing = drawn(vec![clockwise], vec![]);
    acute.layers.insert(LayerId(0), Arc::new(drawing));
    font.replace_glyph(id, Arc::new(acute)).unwrap();
    let tools = Tools::default();
    run(&tools, &font, ExportRequest::new(Desktop)).unwrap();

    for font in ["ttf(Regular)", "otf(Regular)"].map(|call| tools.font(call)) {
        let a = layer(&font, "A");
        assert_eq!(a.contours.len(), 1);
        let whole = |p: &Point| p.x.fract() == 0.0 && p.y.fract() == 0.0;
        assert!(a.contours[0].points.iter().all(whole), "{a:?}");
        // Counter-clockwise: the corner after (0, 0) is on the right.
        let points = &layer(&font, "acute").contours[0].points;
        let origin = points.iter().position(|p| (p.x, p.y) == (0.0, 0.0));
        let next = &points[(origin.unwrap() + 1) % points.len()];
        assert_eq!((next.x, next.y), (50.0, 0.0));
    }
    let composite = layer(&tools.font("ttf(Regular)"), "Aacute");
    assert_eq!(
        (composite.contours.len(), composite.components.len()),
        (0, 2)
    );
    let composite = layer(&tools.font("otf(Regular)"), "Aacute");
    assert_eq!(
        (composite.contours.len(), composite.components.len()),
        (2, 0)
    );
}

#[test]
fn the_compiler_learns_where_the_data_of_each_style_comes_from() {
    let request = ExportRequest {
        compile: CompileRequest {
            source: Some("Test.designspace".into()),
            shared_features: Some("shared".into()),
            master: None,
        },
        ..ExportRequest::new(Web)
    };
    let masters = |font: &Font, request: ExportRequest| -> Vec<Option<String>> {
        let tools = Tools::default();
        run(&tools, font, request.clone()).unwrap();
        let compiled = tools.compiled.into_inner().unwrap().into_iter();
        let from = compiled.map(|c| c.request);
        from.map(|from| {
            assert_eq!(from.source, request.compile.source);
            assert_eq!(from.shared_features, request.compile.shared_features);
            from.master
        })
        .collect()
    };
    let file = |i: u32| Some(format!("masters/{i}.ufo"));

    assert_eq!(masters(&family(&[]), request.clone()), [file(0), file(1)]);
    // An instance has the feature code of the default master.
    let instance = family(&[("Medium", 50.0)]);
    assert_eq!(masters(&instance, request.clone()), [file(0)]);
    assert_eq!(masters(&single(), request.clone()), [None]);
    let variable = ExportRequest {
        profile: Variable,
        ..request
    };
    assert_eq!(masters(&family(&[]), variable), [None]);
}

// --- problems ---

#[test]
fn a_blocking_finding_stops_the_build_with_all_findings() {
    let mut font = single();
    // An open contour blocks; without `.notdef` there is a warning.
    let mut open = square(0.0, 100.0);
    open.points[0].kind = PointKind::Move;
    let id = font.glyphs().id_of("acute").unwrap();
    let mut acute = (**font.glyph(id).unwrap()).clone();
    let drawing = drawn(vec![open], vec![]);
    acute.layers.insert(LayerId(0), Arc::new(drawing));
    font.replace_glyph(id, Arc::new(acute)).unwrap();
    font.remove_glyph(font.glyphs().id_of(".notdef").unwrap())
        .unwrap();
    let tools = Tools::default();

    let error = run(&tools, &font, ExportRequest::new(Desktop)).unwrap_err();

    let BuildError::Preflight(findings) = &error else {
        panic!("{error}");
    };
    let checks: Vec<_> = findings.iter().map(|f| f.check.as_str()).collect();
    assert!(checks.contains(&"contours"), "{checks:?}");
    assert!(checks.contains(&"notdef"), "{checks:?}");
    assert!(error.to_string().contains("acute"), "{error}");
    assert!(tools.calls().is_empty());
    assert_eq!(CommandError::from(error).code, ErrorCode::PreflightFailed);
}

#[test]
fn a_warning_comes_back_with_the_fonts() {
    let mut font = single();
    font.remove_glyph(font.glyphs().id_of(".notdef").unwrap())
        .unwrap();

    let built = run(&Tools::default(), &font, ExportRequest::new(Web)).unwrap();

    assert_eq!(built.outputs.len(), 1);
    assert!(built.findings.iter().any(|f| f.check == "notdef"));
}

#[test]
fn an_outline_that_the_engine_refuses_names_the_glyph_in_every_style_before_any_compile() {
    let tools = Tools::default();
    let engine = engine(|_| Err(BooleanError::Unreliable));
    let font = family(&[]);

    let error = run_with(
        &tools,
        &engine,
        &font,
        ExportRequest::new(Desktop),
        &CancelFlag::default(),
        &mut |_| {},
    )
    .unwrap_err();

    let BuildError::Preflight(findings) = error else {
        panic!("{error}");
    };
    let blocking: Vec<_> = findings
        .iter()
        .filter(|f| f.severity == Severity::Blocking)
        .collect();
    // One per style: an operation stops at its first glyph.
    assert_eq!(blocking.len(), 2);
    for (finding, style) in blocking.iter().zip(["Test Light", "Test Bold"]) {
        let notdef = font.glyphs().id_of(".notdef").unwrap();
        assert_eq!(finding.glyph.unwrap().0, notdef.0);
        assert!(finding.message.contains(style), "{}", finding.message);
    }
    assert!(tools.calls().is_empty());
}

#[test]
fn an_error_of_a_tool_keeps_its_code() {
    for tool in ["ttf", "otf", "hinted", "woff2"] {
        let tools = Tools {
            fails: Some(tool),
            ..Tools::default()
        };
        let profile = if tool == "woff2" { Web } else { Desktop };
        let error = run(&tools, &single(), hinted(profile)).unwrap_err();
        let error = CommandError::from(error);
        assert_eq!(error.code, ErrorCode::CompileFailed);
        assert!(error.message.starts_with(&format!("no {tool}(")), "{error}");
    }
}

#[test]
fn a_style_that_cannot_be_made_has_its_own_code() {
    let code = |error: InterpError| CommandError::from(BuildError::from(error)).code;
    let axis = || "Weight".to_owned();
    assert_eq!(
        code(InterpError::OutOfRange { axis: axis() }),
        ErrorCode::LocationOutOfRange
    );
    assert_eq!(
        code(InterpError::DiscreteAxis { axis: axis() }),
        ErrorCode::PreflightFailed
    );

    let mut font = family(&[("Medium", 50.0)]);
    let id = font.glyphs().id_of("A").unwrap();
    let mut a = (**font.glyph(id).unwrap()).clone();
    a.layers.insert(
        LayerId(1),
        Arc::new(drawn(vec![square(0.0, 300.0)], vec![])),
    );
    font.replace_glyph(id, Arc::new(a)).unwrap();
    let medium = &font.designspace().unwrap().instances[0];
    let error = tf_interp::instance(&font, medium).unwrap_err();
    assert_eq!(code(error), ErrorCode::IncompatibleMasters);
}

// --- progress and cancelling ---

#[test]
fn every_stage_is_announced() {
    let mut heard = Vec::new();
    run_with(
        &Tools::default(),
        &ENGINE,
        &family(&[]),
        hinted(Web),
        &CancelFlag::default(),
        &mut |p| heard.push((p.stage, p.done, p.total)),
    )
    .unwrap();

    let stages = |stages: &[Stage]| -> Vec<(Stage, u32, u32)> {
        let style = |done| stages.iter().map(move |stage| (*stage, done, 2));
        (0..2).flat_map(style).collect()
    };
    let expected = [
        stages(&[Stage::Instance, Stage::Prepare]),
        stages(&[Stage::Compile, Stage::Hint, Stage::Pack]),
        vec![(Stage::Write, 0, 2)],
    ];
    assert_eq!(heard, expected.concat());
}

#[test]
fn a_build_can_be_cancelled_before_every_stage() {
    for (stage, calls) in [
        (Stage::Instance, 0),
        (Stage::Prepare, 0),
        (Stage::Compile, 0),
        (Stage::Hint, 1),
        (Stage::Pack, 2),
        (Stage::Write, 3),
    ] {
        let (tools, cancel) = (Tools::default(), CancelFlag::default());
        let clone = cancel.clone();
        let error = run_with(&tools, &ENGINE, &single(), hinted(Web), &cancel, &mut |p| {
            if p.stage == stage {
                clone.cancel();
            }
        })
        .unwrap_err();
        assert_eq!(error, BuildError::Cancelled, "{stage:?}");
        assert_eq!(tools.calls().len(), calls, "{stage:?}");
        assert!(tools.files().is_empty(), "{stage:?}");
        assert_eq!(CommandError::from(error).code, ErrorCode::ExportCancelled);
    }
}

#[test]
fn a_build_can_be_cancelled_between_two_glyphs() {
    const GLYPHS: usize = 2000;
    let mut font = single();
    for i in 0..GLYPHS {
        let mut glyph = Glyph::new(name(&format!("g{i}")));
        let drawing = drawn(vec![square(0.0, 100.0)], vec![]);
        glyph.layers.insert(LayerId(0), Arc::new(drawing));
        font.insert_glyph(Arc::new(glyph)).unwrap();
    }
    let (tools, cancel) = (Tools::default(), CancelFlag::default());
    let engine = engine(|call| {
        if call == 3 {
            cancel.cancel();
        }
        Ok(())
    });

    let request = ExportRequest::new(Desktop);
    let result = run_with(&tools, &engine, &font, request, &cancel, &mut |_| {});

    assert_eq!(result.unwrap_err(), BuildError::Cancelled);
    // Glyphs run in parallel: each thread may finish the one it has.
    let cleaned = engine.calls.load(Ordering::SeqCst);
    assert!(cleaned < GLYPHS / 2, "{cleaned} glyphs after the cancel");
    assert!(tools.calls().is_empty());
}
