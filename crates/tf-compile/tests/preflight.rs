//! The checks before a compile: a source that fontc 3.0.0 would crash on, or compile to
//! another font than it describes, is refused with every problem listed. Each case runs for
//! TTF and, for a single UFO, for OTF.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use skrifa::raw::TableProvider;
use skrifa::raw::tables::gpos::{PairPos, PositionSubtables};
use skrifa::raw::tables::layout::DeviceOrVariationIndex;
use skrifa::raw::types::F2Dot14;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use tf_compile::{
    CompileError, CompileOptions, Finding, compile_to_otf, compile_to_otf_with, compile_to_ttf,
    compile_to_ttf_with,
};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

const PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0">"#;
const METRICS: &str = "<key>unitsPerEm</key><integer>1000</integer>\
    <key>ascender</key><integer>800</integer><key>descender</key><integer>-200</integer>";

/// An empty folder for one test.
fn folder(name: &str) -> Res<PathBuf> {
    let path = std::env::temp_dir().join(format!("tf-preflight-{}-{name}", std::process::id()));
    if path.exists() {
        std::fs::remove_dir_all(&path)?;
    }
    std::fs::create_dir_all(&path)?;
    Ok(path)
}

/// A UFO as it is written to disk.
struct Ufo {
    /// Name, attributes of `<advance>`, and the content of `<outline>`.
    glyphs: Vec<(String, String, String)>,
    info: String,
    kerning: Option<String>,
    features: Option<String>,
}

impl Ufo {
    /// A font with one triangle, `A`.
    fn new() -> Self {
        Self {
            glyphs: vec![("A".into(), r#"width="600""#.into(), triangle(500.0))],
            info: METRICS.into(),
            kerning: None,
            features: None,
        }
    }

    fn glyph(mut self, name: &str, outline: impl Into<String>) -> Self {
        self.glyphs.retain(|(other, ..)| other != name);
        self.glyphs
            .push((name.into(), r#"width="600""#.into(), outline.into()));
        self
    }

    fn advance(mut self, attributes: &str) -> Self {
        for (_, advance, _) in &mut self.glyphs {
            *advance = attributes.into();
        }
        self
    }

    fn info(mut self, key: &str, value: &str) -> Self {
        self.info = format!("{}<key>{key}</key>{value}", self.info);
        self
    }

    fn kerning(mut self, value: &str) -> Self {
        self.kerning = Some(format!(
            "<dict><key>A</key><dict><key>A</key><real>{value}</real></dict></dict>"
        ));
        self
    }

    fn features(mut self, text: &str) -> Self {
        self.features = Some(text.into());
        self
    }

    fn write(&self, path: &Path) -> Res<PathBuf> {
        let glyphs = path.join("glyphs");
        std::fs::create_dir_all(&glyphs)?;
        let plist = |name: &str, body: &str| {
            std::fs::write(path.join(name), format!("{PLIST}{body}</plist>"))
        };
        plist(
            "metainfo.plist",
            "<dict><key>creator</key><string>test</string><key>formatVersion</key>\
             <integer>3</integer></dict>",
        )?;
        plist(
            "layercontents.plist",
            "<array><array><string>public.default</string><string>glyphs</string></array></array>",
        )?;
        plist("fontinfo.plist", &format!("<dict>{}</dict>", self.info))?;
        if let Some(kerning) = &self.kerning {
            plist("kerning.plist", kerning)?;
        }
        if let Some(features) = &self.features {
            std::fs::write(path.join("features.fea"), features)?;
        }
        let mut contents = String::new();
        for (index, (name, advance, outline)) in self.glyphs.iter().enumerate() {
            contents.push_str(&format!("<key>{name}</key><string>g{index}.glif</string>"));
            let unicode = if name == "A" {
                r#"<unicode hex="0041"/>"#
            } else {
                ""
            };
            std::fs::write(
                glyphs.join(format!("g{index}.glif")),
                format!(
                    r#"<?xml version="1.0" encoding="UTF-8"?><glyph name="{name}" format="2"><advance {advance}/>{unicode}<outline>{outline}</outline></glyph>"#
                ),
            )?;
        }
        plist("glyphs/contents.plist", &format!("<dict>{contents}</dict>"))?;
        Ok(path.to_path_buf())
    }

    /// Writes the UFO as the only font of a new folder and returns what the checks found.
    fn findings(&self, name: &str) -> Res<Vec<Finding>> {
        refused(&self.write(&folder(name)?.join("font.ufo"))?)
    }
}

fn triangle(size: f64) -> String {
    contour(&[(0.0, 0.0), (size, 0.0), (size, size)])
}

fn contour(points: &[(f64, f64)]) -> String {
    let points: String = points
        .iter()
        .map(|(x, y)| format!(r#"<point x="{x}" y="{y}" type="line"/>"#))
        .collect();
    format!("<contour>{points}</contour>")
}

fn component(base: &str, attributes: &str) -> String {
    format!(r#"<component base="{base}" {attributes}/>"#)
}

fn preflight(result: Result<Vec<u8>, CompileError>) -> Res<Vec<Finding>> {
    match result {
        Err(CompileError::Preflight(findings)) => Ok(findings),
        Err(other) => Err(format!("expected findings, got the error {other}").into()),
        Ok(bytes) => Err(format!("expected findings, got a font of {} bytes", bytes.len()).into()),
    }
}

/// The findings for a source, which must be the same for both formats.
fn refused(source: &Path) -> Res<Vec<Finding>> {
    let findings = preflight(compile_to_ttf(source))?;
    if source.extension().is_some_and(|ext| ext == "ufo") {
        assert_eq!(preflight(compile_to_otf(source))?, findings);
    }
    Ok(findings)
}

/// Checks that there is one finding, for the glyph, whose problem holds `text`.
#[track_caller]
fn assert_one(findings: &[Finding], glyph: Option<&str>, text: &str) {
    let [finding] = findings else {
        panic!("expected one finding, got {findings:#?}");
    };
    assert_eq!(finding.glyph.as_deref(), glyph, "{finding}");
    assert!(finding.problem.contains(text), "{finding}");
    assert!(!finding.fix.is_empty());
}

// Components

#[test]
fn a_glyph_that_uses_itself_is_refused() -> Res<()> {
    let findings = Ufo::new()
        .glyph("A", component("A", ""))
        .findings("self-reference")?;

    assert_one(&findings, Some("A"), "A → A");
    Ok(())
}

#[test]
fn two_glyphs_that_use_each_other_are_refused() -> Res<()> {
    let findings = Ufo::new()
        .glyph("one", component("two", ""))
        .glyph("two", component("one", ""))
        .glyph("A", component("one", ""))
        .findings("two-glyph-loop")?;

    assert_eq!(findings.len(), 1, "{findings:#?}");
    let problem = &findings[0].problem;
    assert!(
        problem.contains("one → two → one") || problem.contains("two → one → two"),
        "{problem}"
    );
    Ok(())
}

#[test]
fn a_chain_of_6000_components_is_refused() -> Res<()> {
    let mut ufo = Ufo::new();
    ufo.glyphs.extend((0..6000).map(|i| {
        let outline = match i {
            0 => triangle(100.0),
            _ => component(&format!("c{}", i - 1), ""),
        };
        (format!("c{i}"), String::new(), outline)
    }));

    let findings = ufo.findings("chain")?;

    // c64 nests 64 deep, which is allowed.
    assert_one(&findings, Some("c65"), "more than 64 deep");
    Ok(())
}

#[test]
fn components_that_double_24_times_are_refused_at_once() -> Res<()> {
    let mut ufo = Ufo::new().glyph("b0", triangle(100.0));
    for i in 1..=24 {
        let base = format!("b{}", i - 1);
        let twice = component(&base, "") + &component(&base, r#"xOffset="1""#);
        ufo = ufo.glyph(&format!("b{i}"), twice);
    }
    let path = ufo.write(&folder("doubling")?.join("font.ufo"))?;

    let started = Instant::now();
    let findings = preflight(compile_to_ttf(&path))?;
    let elapsed = started.elapsed();

    // 3 points double to 2^n × 3, and every component counts one more: b18 is the first one
    // over a million.
    assert_one(&findings, Some("b18"), "more than 1000000 points");
    assert!(elapsed < Duration::from_secs(1), "took {elapsed:?}");
    Ok(())
}

#[test]
fn a_component_without_a_base_glyph_is_refused() -> Res<()> {
    let findings = Ufo::new()
        .glyph("A", component("nope", "") + &component("nope", ""))
        .findings("missing-base")?;

    assert_one(
        &findings,
        Some("A"),
        "\"nope\", but the font has no such glyph",
    );
    Ok(())
}

// Numbers

#[test]
fn numbers_at_the_limits_compile_to_their_own_values() -> Res<()> {
    let low = [(-32768.0, -32768.0), (-1.0, -32768.0), (-1.0, -1.0)];
    let high = [(0.0, 0.0), (32767.0, 0.0), (32767.0, 32767.0)];
    let path = Ufo::new()
        .glyph("B", contour(&high))
        .glyph("A", contour(&low))
        .advance(r#"width="65535""#)
        .kerning("-32768")
        .info("openTypeOS2WinAscent", "<integer>65535</integer>")
        .write(&folder("limits")?.join("font.ufo"))?;

    let ttf = compile_to_ttf(&path)?;

    let font = FontRef::new(&ttf)?;
    let bounds = |name: &str| -> Res<[i16; 4]> {
        let names = font.glyph_names();
        let (gid, _) = names
            .iter()
            .find(|(_, n)| n.as_str() == name)
            .ok_or("no glyph")?;
        let glyph = font.loca(None)?.get_glyf(gid, &font.glyf()?)?;
        let glyph = glyph.ok_or("an empty glyph")?;
        Ok([glyph.x_min(), glyph.y_min(), glyph.x_max(), glyph.y_max()])
    };
    assert_eq!(bounds("A")?, [-32768, -32768, -1, -1]);
    assert_eq!(bounds("B")?, [0, 0, 32767, 32767]);
    assert_eq!(font.hmtx()?.advance(GlyphId::new(1)), Some(65535));
    assert_eq!(font.os2()?.us_win_ascent(), 65535);
    Ok(())
}

#[test]
fn a_number_a_font_cannot_hold_is_refused() -> Res<()> {
    let cases = [
        (
            "coordinate",
            "40000",
            "it has 2 points too far out, the first at (40000, 0)",
        ),
        ("huge coordinate", "1e300", "the first at (1e300, 0)"),
        ("nan coordinate", "nan", "the first at (NaN, 0)"),
    ];
    for (name, value, text) in cases {
        let outline = triangle(0.5).replace("0.5", value);
        let findings = Ufo::new().glyph("A", outline).findings(name)?;
        assert_one(&findings, Some("A"), text);
    }
    for (name, width, text) in [
        ("negative width", "-50", "the advance width is -50"),
        (
            "wide",
            "70000",
            "the advance width is 70000, but a font can only hold 0 to 65535",
        ),
        (
            "nan width",
            "nan",
            "the advance width is NaN, but it must be a finite number",
        ),
    ] {
        let advance = format!(r#"width="{width}""#);
        let findings = Ufo::new().advance(&advance).findings(name)?;
        assert_one(&findings, Some("A"), text);
    }
    for (name, kerning) in [("kerning", "40000"), ("nan kerning", "nan")] {
        let findings = Ufo::new().kerning(kerning).findings(name)?;
        assert_one(&findings, None, "the kerning of \"A\" and \"A\" is");
    }
    Ok(())
}

#[test]
fn a_font_wide_number_a_font_cannot_hold_is_refused() -> Res<()> {
    let integer = |value: &str| format!("<integer>{value}</integer>");
    let list = |value: &str| format!("<array><integer>{value}</integer></array>");
    let mut panose = integer("2").repeat(9);
    panose.push_str(&integer("300"));
    let cases = [
        ("xHeight", integer("40000")),
        ("capHeight", integer("-40000")),
        ("italicAngle", "<real>1e10</real>".into()),
        ("openTypeHheaAscender", integer("40000")),
        ("openTypeHheaLineGap", integer("40000")),
        ("openTypeOS2TypoDescender", integer("-40000")),
        ("openTypeOS2WinAscent", integer("70000")),
        ("openTypeOS2StrikeoutSize", integer("40000")),
        ("postscriptUnderlinePosition", integer("-40000")),
        ("openTypeOS2WeightClass", integer("70000")),
        ("openTypeHeadLowestRecPPEM", integer("70000")),
        ("versionMajor", integer("40000")),
        ("openTypeOS2Panose", format!("<array>{panose}</array>")),
        ("openTypeOS2Type", list("20")),
        ("openTypeOS2UnicodeRanges", list("130")),
        (
            "openTypeGaspRangeRecords",
            format!(
                "<array><dict><key>rangeMaxPPEM</key>{}<key>rangeGaspBehavior</key>{}</dict></array>",
                integer("70000"),
                list("0")
            ),
        ),
    ];
    for (key, value) in cases {
        let findings = Ufo::new().info(key, &value).findings(key)?;
        assert_one(&findings, None, key);
    }
    for em_size in ["0", "15", "70000"] {
        let mut ufo = Ufo::new();
        ufo.info = ufo.info.replace("1000", em_size);
        let findings = ufo.findings("em-size")?;
        assert_one(&findings, None, "unitsPerEm is");
    }
    Ok(())
}

#[test]
fn heights_count_only_in_a_font_with_vertical_metrics() -> Res<()> {
    let advance = r#"width="600" height="70000""#;
    let horizontal = Ufo::new()
        .advance(advance)
        .write(&folder("horizontal")?.join("font.ufo"))?;
    compile_to_ttf(&horizontal)?;

    let vertical = Ufo::new()
        .advance(advance)
        .info("openTypeVheaVertTypoAscender", "<integer>500</integer>")
        .info("openTypeVheaVertTypoDescender", "<integer>-500</integer>")
        .info("openTypeVheaVertTypoLineGap", "<integer>0</integer>");
    assert_one(
        &vertical.findings("vertical")?,
        Some("A"),
        "the advance height is 70000",
    );
    Ok(())
}

#[test]
fn an_outline_too_wide_for_one_step_between_points_is_refused() -> Res<()> {
    // Every point fits, but not the step from the first to the second.
    let wide = contour(&[(-20000.0, 0.0), (20000.0, 0.0), (20000.0, 100.0)]);
    let findings = Ufo::new()
        .glyph("A", wide)
        .glyph("B", component("A", ""))
        .findings("span")?;

    assert_one(
        &findings,
        Some("A"),
        "its outline is 40000 wide and 100 high",
    );
    Ok(())
}

#[test]
fn a_component_that_lands_too_far_out_is_refused() -> Res<()> {
    let scaled = Ufo::new().glyph("B", component("A", r#"xScale="100""#));
    assert_one(
        &scaled.findings("scaled")?,
        Some("B"),
        "with its components it reaches from (0, 0) to (50000, 500)",
    );

    let moved = Ufo::new().glyph("B", component("A", r#"xOffset="32500""#));
    assert_one(&moved.findings("moved")?, Some("B"), "to (33000, 500)");

    let far = Ufo::new().glyph("B", component("A", r#"xOffset="40000""#));
    assert_one(
        &far.findings("far")?,
        Some("B"),
        "the component \"A\" at (40000, 0)",
    );

    let nan = Ufo::new().glyph("B", component("A", r#"xScale="nan""#));
    assert_one(&nan.findings("nan-scale")?, Some("B"), "not finite");
    Ok(())
}

#[test]
fn five_problems_are_five_findings() -> Res<()> {
    let findings = Ufo::new()
        .glyph("A", triangle(40000.0))
        // Uses a glyph that is reported already, which is no problem of its own.
        .glyph("Agrave", component("A", ""))
        .glyph("B", component("B", ""))
        .glyph("C", component("nope", ""))
        .kerning("50000")
        .features("include(/nowhere/at-all.fea);")
        .findings("five")?;

    assert_eq!(findings.len(), 5, "{findings:#?}");
    let text = CompileError::Preflight(findings).to_string();
    assert!(text.starts_with("the font has 5 problems"), "{text}");
    Ok(())
}

// Designspaces

/// Writes a light and a bold master, and a layer of the light one at weight 500 whose only
/// glyph has this outline. Returns the designspace.
fn designspace(dir: &Path, light: &Ufo, bold: &Ufo, layer: (&str, &str)) -> Res<PathBuf> {
    let light = light.write(&dir.join("light.ufo"))?;
    bold.write(&dir.join("bold.ufo"))?;
    std::fs::create_dir(light.join("glyphs.medium"))?;
    std::fs::write(
        light.join("layercontents.plist"),
        format!(
            "{PLIST}<array><array><string>public.default</string><string>glyphs</string></array>\
             <array><string>medium</string><string>glyphs.medium</string></array></array></plist>"
        ),
    )?;
    let (name, outline) = layer;
    std::fs::write(
        light.join("glyphs.medium/contents.plist"),
        format!("{PLIST}<dict><key>{name}</key><string>g.glif</string></dict></plist>"),
    )?;
    std::fs::write(
        light.join("glyphs.medium/g.glif"),
        format!(
            r#"<glyph name="{name}" format="2"><advance width="600"/><outline>{outline}</outline></glyph>"#
        ),
    )?;
    let source = |file: &str, layer: &str, weight: u32| {
        format!(
            r#"<source filename="{file}" {layer}><location><dimension name="Weight" xvalue="{weight}"/></location></source>"#
        )
    };
    let path = dir.join("font.designspace");
    std::fs::write(
        &path,
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><designspace format="4.1"><axes><axis tag="wght" name="Weight" minimum="100" maximum="900" default="100"><map input="100" output="20"/><map input="900" output="200"/></axis></axes><sources>{}{}{}</sources></designspace>"#,
            source("bold.ufo", "", 200),
            source("light.ufo", "", 20),
            source("light.ufo", r#"layer="medium""#, 90),
        ),
    )?;
    Ok(path)
}

#[test]
fn a_designspace_without_problems_compiles() -> Res<()> {
    let ufo = || Ufo::new().glyph("B", component("A", ""));
    // The bold master has a glyph the light one lacks: fontc leaves it out of the font, so
    // what is wrong with it does not matter. The layer leaves out the base of its component,
    // which fontc then interpolates.
    let bold = ufo().glyph("extra", component("nope", ""));
    let layer = ("B", component("A", r#"xOffset="5""#));
    let dir = folder("designspace")?;

    let path = designspace(&dir, &ufo(), &bold, (layer.0, &layer.1))?;

    let ttf = compile_to_ttf(&path)?;
    assert!(FontRef::new(&ttf)?.fvar().is_ok());
    Ok(())
}

#[test]
fn a_problem_in_any_master_is_found_and_names_the_master() -> Res<()> {
    let dir = folder("masters")?;
    let light = Ufo::new().glyph("B", component("nope", ""));
    let bold = Ufo::new()
        .glyph("B", triangle(40000.0))
        .info("openTypeOS2WinAscent", "<integer>70000</integer>");
    let layer = component("gone", "");

    let path = designspace(&dir, &light, &bold, ("A", &layer))?;
    let findings = refused(&path)?;

    let found: Vec<(&str, &str)> = findings
        .iter()
        .map(|f| {
            let file = f.source.file_name().and_then(|n| n.to_str());
            (file.unwrap_or_default(), f.problem.as_str())
        })
        .collect();
    let has = |file: &str, text: &str| found.iter().any(|(f, p)| *f == file && p.contains(text));
    assert_eq!(found.len(), 4, "{findings:#?}");
    assert!(has("light.ufo", "\"nope\", but the default master"));
    assert!(has(
        "light.ufo",
        "in the layer \"medium\", it uses the component \"gone\""
    ));
    assert!(has("bold.ufo", "2 points too far out"));
    assert!(has("bold.ufo", "openTypeOS2WinAscent is 70000"));
    Ok(())
}

#[test]
fn a_loop_that_two_masters_close_together_is_refused() -> Res<()> {
    let dir = folder("master-loop")?;
    let light = Ufo::new()
        .glyph("B", component("C", ""))
        .glyph("C", triangle(100.0));
    let bold = Ufo::new()
        .glyph("B", triangle(100.0))
        .glyph("C", component("B", ""));

    let path = designspace(&dir, &light, &bold, ("A", &triangle(100.0)))?;

    let findings = refused(&path)?;
    assert_eq!(findings.len(), 1, "{findings:#?}");
    assert!(
        findings[0]
            .problem
            .contains("lead back to the glyph itself")
    );
    Ok(())
}

#[test]
fn masters_whose_feature_code_cannot_be_merged_are_left_to_fontc() -> Res<()> {
    let light = Ufo::new().features(FEATURE);
    let bold = Ufo::new().features("# none\n");
    let dir = folder("different-features")?;
    let path = designspace(&dir, &light, &bold, ("A", &triangle(100.0)))?;

    let Err(error) = compile_to_ttf(&path) else {
        return Err("the font compiled".into());
    };

    assert!(matches!(error, CompileError::Fontc(_)), "{error}");
    assert!(format!("{error:?}").contains("FeaMergeError"), "{error:?}");
    Ok(())
}

#[test]
fn a_kerning_rule_with_two_values_in_two_masters_varies() -> Res<()> {
    let kern = |value: i32| {
        Ufo::new().features(&format!(
            "languagesystem DFLT dflt;\nfeature kern {{ pos A A {value}; }} kern;\n"
        ))
    };
    let dir = folder("kern-features")?;
    let path = designspace(&dir, &kern(-10), &kern(-90), ("A", &triangle(100.0)))?;

    let ttf = compile_to_ttf(&path)?;

    let font = FontRef::new(&ttf)?;
    let lookups = font.gpos()?.lookup_list()?;
    let PositionSubtables::Pair(pairs) = lookups.lookups().get(0)?.subtables()? else {
        return Err("no pair positioning".into());
    };
    let PairPos::Format1(pairs) = pairs.get(0)? else {
        return Err("not a list of glyph pairs".into());
    };
    let set = pairs.pair_sets().get(0)?;
    let value = set.pair_value_records().get(0)?;
    let value = value.value_record1();
    let device = value.x_advance_device().ok_or("the value is fixed")??;
    let DeviceOrVariationIndex::VariationIndex(index) = device else {
        return Err("not a variation".into());
    };
    let store = font.gdef()?.item_var_store().ok_or("no variations")??;
    let bold = store.compute_delta(index.into(), &[F2Dot14::from_f32(1.0)]);
    assert_eq!(value.x_advance(), Some(-10));
    assert_eq!(bold.map(|delta| delta.to_f64()), Some(-80.0));
    Ok(())
}

#[test]
fn a_master_that_cannot_be_read_is_a_finding() -> Res<()> {
    let dir = folder("unreadable")?;
    let path = designspace(&dir, &Ufo::new(), &Ufo::new(), ("A", &triangle(100.0)))?;
    std::fs::write(dir.join("bold.ufo/glyphs/g0.glif"), "<glyph")?;

    let findings = refused(&path)?;

    assert_one(&findings, None, "it cannot be read");
    assert!(findings[0].source.ends_with("bold.ufo"));
    Ok(())
}

// Includes

const FEATURE: &str = "feature liga { sub A by A; } liga;";

#[test]
fn an_include_from_the_project_folder_compiles() -> Res<()> {
    let dir = folder("inside")?;
    std::fs::create_dir(dir.join("features"))?;
    std::fs::write(dir.join("features/a.fea"), "include(b.fea);")?;
    std::fs::write(dir.join("features/b.fea"), FEATURE)?;
    let ufo = Ufo::new().features("include(features/a.fea);");

    // Relative to the folder of the UFO, and to the including file (`b.fea`).
    let path = ufo.write(&dir.join("font.ufo"))?;

    let ttf = compile_to_ttf(&path)?;
    assert!(FontRef::new(&ttf)?.gsub().is_ok());
    compile_to_otf(&path)?;
    Ok(())
}

#[test]
fn an_include_from_outside_is_refused_and_its_text_is_not_shown() -> Res<()> {
    let dir = folder("outside")?;
    let secret = dir.join("secret.txt");
    std::fs::write(&secret, "the first line is private\n")?;
    let absolute = secret.to_string_lossy().into_owned();
    // Whether a file is there is not told either: the disk is not asked.
    let gone = dir.join("gone.txt").to_string_lossy().into_owned();
    // `../` is written as a path from the UFO's folder, `../../` from the UFO.
    for written in [
        &*absolute,
        &*gone,
        "../secret.txt",
        "../../secret.txt",
        "../gone.txt",
        "../../gone.txt",
    ] {
        let path = Ufo::new()
            .features(&format!("feature liga {{ include({written}); }} liga;"))
            .write(&dir.join("project/font.ufo"))?;

        let findings = refused(&path)?;

        assert_one(&findings, None, "a file outside the folder");
        assert!(findings[0].source.ends_with("features.fea"));
        let text = CompileError::Preflight(findings).to_string();
        assert!(!text.contains("private"), "{text}");
    }
    Ok(())
}

#[test]
fn an_absolute_include_works_when_the_source_has_a_relative_path() -> Res<()> {
    // Tests run in the folder of the crate.
    let dir = tempfile::tempdir_in("tests")?;
    let dir = Path::new("tests").join(dir.path().file_name().ok_or("no name")?);
    std::fs::write(dir.join("a.fea"), FEATURE)?;
    let file = std::path::absolute(dir.join("a.fea"))?;
    let path = Ufo::new()
        .features(&format!("include({});", file.display()))
        .write(&dir.join("font.ufo"))?;
    compile_to_ttf(&path)?;
    Ok(())
}

#[test]
fn a_path_above_the_root_of_the_disk_is_refused() -> Res<()> {
    let dir = folder("above")?;
    std::fs::write(dir.join("a.fea"), FEATURE)?;
    let up = "../".repeat(40);
    let inside = dir.join("a.fea").canonicalize()?;
    let name = inside.strip_prefix(Path::new("/")).unwrap_or(&inside);
    let path = Ufo::new()
        .features(&format!("include({up}{});", name.display()))
        .write(&dir.join("font.ufo"))?;

    // `/..` is `/`, so the file exists on Unix; fea-rs panics on such a path.
    assert_eq!(refused(&path)?.len(), 1);
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_link_that_leaves_the_project_is_refused() -> Res<()> {
    let dir = folder("links")?;
    let project = dir.join("project");
    std::fs::create_dir(&project)?;
    std::fs::write(dir.join("secret.txt"), "private")?;
    std::fs::write(project.join("real.fea"), FEATURE)?;
    std::os::unix::fs::symlink(dir.join("secret.txt"), project.join("out.fea"))?;
    std::os::unix::fs::symlink(&dir, project.join("up"))?;
    std::os::unix::fs::symlink(project.join("real.fea"), project.join("in.fea"))?;
    let write = |text: &str| Ufo::new().features(text).write(&project.join("font.ufo"));

    for text in ["include(out.fea);", "include(up/secret.txt);"] {
        assert_one(&refused(&write(text)?)?, None, "a file outside the folder");
    }
    // A link to a file of the project is fine.
    compile_to_ttf(&write("include(in.fea);")?)?;

    // The feature file of the UFO itself can be a link too.
    let path = write("")?;
    std::fs::remove_file(path.join("features.fea"))?;
    std::os::unix::fs::symlink(dir.join("secret.txt"), path.join("features.fea"))?;
    assert_one(&refused(&path)?, None, "a file outside the folder");
    Ok(())
}

#[test]
fn a_shared_folder_the_caller_names_is_allowed() -> Res<()> {
    let dir = folder("shared")?;
    let shared = dir.join("shared");
    std::fs::create_dir(&shared)?;
    std::fs::write(shared.join("family.fea"), FEATURE)?;
    std::fs::write(dir.join("secret.txt"), "private")?;
    let write = |text: &str| {
        Ufo::new()
            .features(text)
            .write(&dir.join("upright/font.ufo"))
    };
    let options = CompileOptions {
        shared_features: Some(shared),
    };

    let path = write("include(../shared/family.fea);")?;
    assert_one(
        &refused(&path)?,
        None,
        "\"../shared/family.fea\", a file outside",
    );
    let ttf = compile_to_ttf_with(&path, &options)?;
    assert!(FontRef::new(&ttf)?.gsub().is_ok());
    compile_to_otf_with(&path, &options)?;

    // It allows that folder, not the rest of the disk.
    let path = write("include(../secret.txt);")?;
    let findings = preflight(compile_to_ttf_with(&path, &options))?;
    assert_one(&findings, None, "outside the folder");

    let options = CompileOptions {
        shared_features: Some(dir.join("nowhere")),
    };
    let findings = preflight(compile_to_ttf_with(&write("")?, &options))?;
    assert_one(&findings, None, "cannot be opened");
    Ok(())
}

#[test]
fn an_include_that_leads_nowhere_is_refused() -> Res<()> {
    let dir = folder("nowhere")?;
    std::fs::create_dir(dir.join("a-folder"))?;
    std::fs::write(dir.join("latin1.fea"), b"# caf\xe9\n")?;
    for (written, text) in [
        ("gone.fea", "which cannot be found"),
        ("a-folder", "which is not a file"),
        ("latin1.fea", "it cannot be read"),
    ] {
        let path = Ufo::new()
            .features(&format!("include({written});"))
            .write(&dir.join("font.ufo"))?;
        assert_one(&refused(&path)?, None, text);
    }
    Ok(())
}

#[test]
fn includes_that_loop_or_multiply_are_refused() -> Res<()> {
    let dir = folder("include-loop")?;
    std::fs::write(dir.join("a.fea"), "include(b.fea);")?;
    std::fs::write(dir.join("b.fea"), "include(a.fea);")?;
    let path = Ufo::new()
        .features("include(a.fea);")
        .write(&dir.join("font.ufo"))?;
    assert_one(&refused(&path)?, None, "it includes itself");

    let dir = folder("include-doubling")?;
    std::fs::write(dir.join("0.fea"), "# sixteen bytes\n")?;
    for i in 1..=40 {
        let twice = format!("include({}.fea);", i - 1).repeat(2);
        std::fs::write(dir.join(format!("{i}.fea")), twice)?;
    }
    let path = Ufo::new()
        .features("include(40.fea);")
        .write(&dir.join("font.ufo"))?;
    assert_one(&refused(&path)?, None, "larger than 16777216 bytes");
    Ok(())
}
