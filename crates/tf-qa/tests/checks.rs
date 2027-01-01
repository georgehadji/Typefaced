//! One font that passes and one that fails for every check, and what each profile runs.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use tf_commands::command::Command;
use tf_commands::query::{ExportProfile, Finding, Severity};
use tf_model::{
    Anchor, Axis, AxisMappingEntry, AxisMappings, Component, Contour, Designspace, Dimension, Font,
    Glyph, GlyphLayer, Instance, LayerId, LibDict, LibValue, Master, Name, Point, PointKind, Rule,
    Source, SourceId, SourceLayer, Substitution, Transform,
};
use tf_qa::{CHECKS, run};

use ExportProfile::{Desktop, Variable, Web};
use Severity::{Blocking, Info, Warning};

const PROFILES: [ExportProfile; 3] = [Desktop, Web, Variable];

fn name(s: &str) -> Name {
    Name::new(s).unwrap()
}

/// A closed triangle.
fn triangle() -> GlyphLayer {
    let points = [(0.0, 0.0), (500.0, 0.0), (250.0, 700.0)];
    GlyphLayer {
        width: 500.0,
        contours: vec![contour(&points, PointKind::Line)],
        ..GlyphLayer::default()
    }
}

/// A contour whose first point has the kind `first`; the others are lines.
fn contour(points: &[(f64, f64)], first: PointKind) -> Contour {
    let kind = |i| if i == 0 { first } else { PointKind::Line };
    let points = points.iter().enumerate();
    Contour::new(
        points
            .map(|(i, &(x, y))| Point::new(x, y, kind(i)))
            .collect(),
    )
}

fn mapped(c: char, layer: GlyphLayer) -> GlyphLayer {
    GlyphLayer {
        codepoints: [c].into(),
        ..layer
    }
}

fn component(base: &str) -> Component {
    Component {
        base: name(base),
        transform: Transform {
            x_scale: 1.0,
            xy_scale: 0.0,
            yx_scale: 0.0,
            y_scale: 1.0,
            x_offset: 0.0,
            y_offset: 0.0,
        },
        identifier: None,
        lib: None,
    }
}

fn composite(base: &str) -> GlyphLayer {
    GlyphLayer {
        width: 500.0,
        components: vec![component(base)],
        ..GlyphLayer::default()
    }
}

fn source(index: u32) -> Source {
    let mut source = Source::new(SourceLayer::new(LayerId(index), name("public.default")));
    for (key, value) in [("unitsPerEm", 1000), ("ascender", 800), ("descender", -200)] {
        set_info(&mut source, key, LibValue::Integer(value));
    }
    source
}

fn set_info(source: &mut Source, key: &str, value: LibValue) {
    Arc::make_mut(&mut source.font_info)
        .fields
        .insert(key.into(), value);
}

/// A font with this many masters on one axis and the glyphs `.notdef`, `space` and `A`, which
/// passes every check. One master means no designspace.
fn clean(masters: u32) -> Font {
    let mut font = Font::new(SourceId(0), source(0)).unwrap();
    for i in 1..masters {
        font.add_source(SourceId(i), source(i)).unwrap();
    }
    if masters > 1 {
        let master = |i: u32| Master {
            name: None,
            familyname: None,
            stylename: Some(format!("M{i}")),
            filename: format!("{i}.ufo"),
            source: SourceId(i),
            layer: None,
            localised_family_names: Vec::new(),
            location: at(f64::from(i) * 100.0),
        };
        font.set_designspace(Some(Designspace {
            axes: vec![Axis {
                name: "Weight".into(),
                tag: "wght".into(),
                minimum: Some(0.0),
                maximum: Some(100.0),
                ..Axis::default()
            }],
            masters: (0..masters).map(master).collect(),
            ..Designspace::default()
        }))
        .unwrap();
    }
    set(&mut font, ".notdef", |_| Some(triangle()));
    set(&mut font, "space", |_| {
        Some(mapped(' ', GlyphLayer::default()))
    });
    set(&mut font, "A", |_| Some(mapped('A', triangle())));
    font
}

fn at(weight: f64) -> Vec<Dimension> {
    vec![Dimension {
        name: "Weight".into(),
        xvalue: Some(weight),
        ..Dimension::default()
    }]
}

/// Adds or replaces a glyph: its layer in each master.
fn set(font: &mut Font, glyph: &str, layer: impl Fn(u32) -> Option<GlyphLayer>) {
    let mut new = Glyph::new(name(glyph));
    for (SourceId(i), _) in font.sources() {
        if let Some(layer) = layer(i) {
            new.layers.insert(LayerId(i), Arc::new(layer));
        }
    }
    match font.glyphs().id_of(glyph) {
        Some(id) => {
            font.replace_glyph(id, Arc::new(new)).unwrap();
        }
        None => {
            font.insert_glyph(Arc::new(new)).unwrap();
        }
    }
}

fn remove(font: &mut Font, glyph: &str) {
    let id = font.glyphs().id_of(glyph).unwrap();
    font.remove_glyph(id).unwrap();
}

fn edit_source(font: &mut Font, index: u32, edit: impl FnOnce(&mut Source)) {
    let mut source = (**font.source(SourceId(index)).unwrap()).clone();
    edit(&mut source);
    font.replace_source(SourceId(index), Arc::new(source))
        .unwrap();
}

fn edit_designspace(font: &mut Font, edit: impl FnOnce(&mut Designspace)) {
    let mut designspace = (**font.designspace().unwrap()).clone();
    edit(&mut designspace);
    font.set_designspace(Some(designspace)).unwrap();
}

fn instance(weight: f64) -> Instance {
    Instance {
        stylename: Some("Medium".into()),
        location: at(weight),
        ..Instance::default()
    }
}

/// What one check finds.
fn found(font: &Font, profile: ExportProfile, check: &str) -> Vec<Finding> {
    assert!(CHECKS.iter().any(|c| c.id == check), "{check}");
    let findings = run(font, profile).into_iter();
    findings.filter(|f| f.check == check).collect()
}

/// The only finding of a check: severity, glyph name and message.
#[track_caller]
fn one(font: &Font, profile: ExportProfile, check: &str) -> (Severity, String, Finding) {
    let mut findings = found(font, profile, check);
    assert_eq!(findings.len(), 1, "{findings:#?}");
    let finding = findings.remove(0);
    let glyph = finding.glyph.map(|id| {
        let glyph = font.glyph(tf_model::GlyphId(id.0)).unwrap();
        glyph.name.to_string()
    });
    (finding.severity, glyph.unwrap_or_default(), finding)
}

#[track_caller]
fn says(finding: &Finding, text: &str) {
    assert!(finding.message.contains(text), "{}", finding.message);
}

#[test]
fn a_clean_font_has_no_findings() {
    assert_eq!(run(&clean(1), Desktop), []);
    assert_eq!(run(&clean(1), Web), []);
    for profile in PROFILES {
        assert_eq!(run(&clean(2), profile), [], "{profile:?}");
    }
    let mut font = clean(2);
    edit_designspace(&mut font, |d| d.instances = vec![instance(50.0)]);
    assert_eq!(run(&font, Desktop), []);
}

#[test]
fn check_ids_are_unique_and_only_the_feature_check_is_for_variable_fonts_alone() {
    let mut ids: Vec<&str> = CHECKS.iter().map(|c| c.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), CHECKS.len());
    for check in CHECKS {
        let all = PROFILES.iter().all(|p| check.profiles.contains(p));
        assert_eq!(all, check.id != "features", "{}", check.id);
        assert!(check.profiles.contains(&Variable), "{}", check.id);
    }
}

#[test]
fn findings_that_stop_the_export_come_first() {
    let mut font = clean(1);
    remove(&mut font, ".notdef");
    remove(&mut font, "space");
    set(&mut font, "B", |_| Some(composite("nowhere")));
    let severities: Vec<Severity> = run(&font, Desktop).iter().map(|f| f.severity).collect();
    assert_eq!(severities, [Blocking, Warning, Info]);
}

#[test]
fn a_missing_notdef_is_worth_knowing() {
    let mut font = clean(1);
    remove(&mut font, ".notdef");
    let (severity, _, finding) = one(&font, Desktop, "notdef");
    assert_eq!((severity, finding.fix), (Info, None));
}

#[test]
fn a_missing_space_has_a_fix() {
    let mut font = clean(1);
    remove(&mut font, "space");
    let (severity, _, finding) = one(&font, Desktop, "space");
    assert_eq!(severity, Warning);
    let Some(Command::GlyphCreate(create)) = finding.fix else {
        panic!("{:?}", finding.fix);
    };
    assert_eq!((&*create.name, create.width), ("space", 250.0));
    assert_eq!(create.codepoints, [0x20]);
}

#[test]
fn a_space_without_its_code_point_gets_it_back() {
    let mut font = clean(1);
    set(&mut font, "space", |_| {
        Some(mapped('\u{a0}', GlyphLayer::default()))
    });
    let (_, glyph, finding) = one(&font, Desktop, "space");
    assert_eq!(glyph, "space");
    let Some(Command::GlyphSetCodepoints(set)) = finding.fix else {
        panic!("{:?}", finding.fix);
    };
    assert_eq!(set.codepoints, [0xa0, 0x20]);
}

#[test]
fn two_glyphs_with_one_code_point_stop_the_export_once_for_all_masters() {
    let mut font = clean(2);
    set(&mut font, "B", |_| {
        Some(GlyphLayer {
            codepoints: ['B', 'A'].into_iter().collect(),
            ..triangle()
        })
    });
    for profile in PROFILES {
        let (severity, glyph, finding) = one(&font, profile, "codepoints");
        assert_eq!((severity, &*glyph), (Blocking, "B"));
        says(&finding, "U+0041");
        let Some(Command::GlyphSetCodepoints(set)) = finding.fix else {
            panic!("{:?}", finding.fix);
        };
        assert_eq!(set.codepoints, [0x42]);
    }
}

#[test]
fn an_open_contour_stops_only_an_otf() {
    let mut font = clean(2);
    set(&mut font, "A", |_| {
        let points = [(0.0, 0.0), (500.0, 0.0), (250.0, 700.0)];
        Some(GlyphLayer {
            contours: vec![contour(&points, PointKind::Move)],
            ..mapped('A', triangle())
        })
    });
    for (profile, expected) in [(Desktop, Blocking), (Web, Warning), (Variable, Warning)] {
        let findings = found(&font, profile, "contours");
        assert_eq!(findings.len(), 2, "one per master: {findings:#?}");
        assert!(findings.iter().all(|f| f.severity == expected));
        says(&findings[1], "in the master \"M1\"");
    }
}

#[test]
fn a_contour_without_on_curve_points_stops_only_an_otf() {
    let mut font = clean(1);
    set(&mut font, "A", |_| {
        let points = [(0.0, 0.0), (500.0, 0.0), (250.0, 700.0)];
        let points = points.map(|(x, y)| Point::new(x, y, PointKind::OffCurve));
        Some(GlyphLayer {
            contours: vec![Contour::new(points.to_vec())],
            ..mapped('A', triangle())
        })
    });
    let (severity, glyph, _) = one(&font, Desktop, "contours");
    assert_eq!((severity, &*glyph), (Blocking, "A"));
    assert_eq!(found(&font, Web, "contours"), []);
}

#[test]
fn component_problems_stop_the_export() {
    let mut font = clean(1);
    set(&mut font, "B", |_| Some(composite("nowhere")));
    let (severity, glyph, finding) = one(&font, Web, "components");
    assert_eq!((severity, &*glyph), (Blocking, "B"));
    says(&finding, "\"nowhere\"");

    set(&mut font, "B", |_| Some(composite("B")));
    says(&one(&font, Web, "components").2, "(B → B)");
}

#[test]
fn a_missing_base_glyph_in_a_background_layer_is_a_warning() {
    let mut font = clean(1);
    edit_source(&mut font, 0, |source| {
        let layer = SourceLayer::new(LayerId(9), name("background"));
        source.layers.push(layer);
    });
    let id = font.glyphs().id_of("A").unwrap();
    let mut glyph = (**font.glyph(id).unwrap()).clone();
    glyph
        .layers
        .insert(LayerId(9), Arc::new(composite("nowhere")));
    font.replace_glyph(id, Arc::new(glyph)).unwrap();
    let (severity, glyph, finding) = one(&font, Desktop, "components");
    assert_eq!((severity, &*glyph), (Warning, "A"));
    says(&finding, "in the layer \"background\"");
}

#[test]
fn numbers_that_do_not_fit_stop_the_export() {
    let mut font = clean(1);
    edit_source(&mut font, 0, |source| {
        set_info(source, "unitsPerEm", LibValue::Integer(20_000));
        set_info(
            source,
            "openTypeOS2Panose",
            LibValue::Array(vec![LibValue::Integer(300)]),
        );
        let record = LibDict::from([("rangeMaxPPEM".to_owned(), LibValue::Integer(70_000))]);
        set_info(
            source,
            "openTypeGaspRangeRecords",
            LibValue::Array(vec![LibValue::Dict(record)]),
        );
        source.kerning.insert((name("A"), name("A")), 40_000.0);
    });
    set(&mut font, "A", |_| {
        let layer = mapped('A', triangle());
        Some(GlyphLayer {
            width: 70_000.0,
            anchors: vec![Anchor {
                x: 0.0,
                y: 40_000.0,
                name: Some(name("top")),
                color: None,
                identifier: None,
                lib: None,
            }],
            ..layer
        })
    });
    let findings = found(&font, Desktop, "numbers");
    assert!(findings.iter().all(|f| f.severity == Blocking));
    for text in [
        "unitsPerEm is 20000",
        "openTypeOS2Panose is 300",
        "openTypeGaspRangeRecords is 70000",
        "the kerning of \"A\" and \"A\" is 40000",
        "glyph \"A\": the advance width is 70000",
        "glyph \"A\": it has the anchor \"top\"",
    ] {
        assert!(
            findings.iter().any(|f| f.message.contains(text)),
            "{text}: {findings:#?}"
        );
    }
    assert_eq!(findings.len(), 6, "{findings:#?}");
}

#[test]
fn a_glyph_outside_the_windows_metrics_is_cut_off() {
    let mut font = clean(1);
    edit_source(&mut font, 0, |source| {
        set_info(source, "openTypeOS2WinAscent", LibValue::Integer(650));
        set_info(source, "openTypeOS2WinDescent", LibValue::Integer(0));
    });
    let (severity, _, finding) = one(&font, Desktop, "clipping");
    assert_eq!(severity, Warning);
    says(&finding, "reaches 700 units above");
    let Some(Command::FontSetInfo(info)) = finding.fix else {
        panic!("{:?}", finding.fix);
    };
    assert_eq!(info.fields[0].key, "openTypeOS2WinAscent");

    // The limits that a font gets when the source has none, with components written out.
    let mut font = clean(1);
    set(&mut font, "low", |_| {
        let mut layer = composite("A");
        layer.components[0].transform.y_offset = -300.5;
        Some(layer)
    });
    let (_, glyph, finding) = one(&font, Desktop, "clipping");
    assert_eq!(glyph, "low");
    says(&finding, "reaches 300.5 units below");
    says(&finding, "Set openTypeOS2WinDescent to 301");
}

#[test]
fn a_name_that_windows_keeps_cannot_be_a_file() {
    let mut font = clean(1);
    set(&mut font, "com0", |_| Some(triangle()));
    set(&mut font, "con", |_| Some(triangle()));
    let (severity, glyph, _) = one(&font, Web, "fileNames");
    assert_eq!((severity, &*glyph), (Blocking, "com0"), "norad escapes con");
}

#[test]
fn a_name_that_fonts_cannot_have_is_a_warning() {
    let mut font = clean(1);
    set(&mut font, "a-cy", |_| Some(triangle()));
    let (severity, glyph, finding) = one(&font, Web, "glyphNames");
    assert_eq!((severity, &*glyph), (Warning, "a-cy"));
    let Some(Command::GlyphRename(rename)) = finding.fix else {
        panic!("{:?}", finding.fix);
    };
    assert_eq!(rename.name, "acy");

    // No rename to a name that is taken.
    set(&mut font, "acy", |_| Some(triangle()));
    assert_eq!(one(&font, Web, "glyphNames").2.fix, None);
    for bad in ["1a", &"a".repeat(64)] {
        let mut font = clean(1);
        set(&mut font, bad, |_| Some(triangle()));
        assert_eq!(one(&font, Web, "glyphNames").0, Warning, "{bad}");
    }
}

fn production_names(font: &mut Font, names: &[(&str, &str)]) {
    let names = names.iter();
    let names = names.map(|(k, v)| ((*k).to_owned(), LibValue::String((*v).to_owned())));
    let names = LibValue::Dict(names.collect());
    edit_source(font, 0, |source| {
        Arc::make_mut(&mut source.lib).insert("public.postscriptNames".into(), names);
    });
}

#[test]
fn production_names_replace_the_glyph_names() {
    let mut font = clean(1);
    set(&mut font, "a-cy", |_| Some(triangle()));
    production_names(&mut font, &[("a-cy", "uni0430")]);
    assert_eq!(found(&font, Desktop, "glyphNames"), []);

    production_names(&mut font, &[("a-cy", "uni 0430")]);
    let finding = one(&font, Desktop, "glyphNames").2;
    says(&finding, "\"uni 0430\"");
    assert_eq!(finding.fix, None, "a rename would not help");
}

#[test]
fn two_glyphs_with_one_production_name_stop_only_an_otf() {
    let mut font = clean(1);
    set(&mut font, "B", |_| Some(triangle()));
    production_names(&mut font, &[("B", "A")]);
    for (profile, expected) in [(Desktop, Blocking), (Web, Warning)] {
        let (severity, glyph, finding) = one(&font, profile, "glyphNames");
        assert_eq!((severity, &*glyph), (expected, "B"));
        says(&finding, "the glyph \"A\" gets the same name");
    }
}

#[test]
fn a_character_that_xml_cannot_hold_is_a_warning() {
    let mut font = clean(1);
    edit_source(&mut font, 0, |source| {
        let text = LibValue::String("a\u{1}b".into());
        set_info(source, "copyright", text);
    });
    let (severity, _, finding) = one(&font, Desktop, "characters");
    assert_eq!(severity, Warning);
    says(&finding, "U+0001");
}

#[test]
fn a_variable_font_needs_a_designspace() {
    let (severity, _, finding) = one(&clean(1), Variable, "designspace");
    assert_eq!(severity, Blocking);
    says(&finding, "needs a designspace");
}

/// What fontc ignores or panics on (G3) stops a variable font and instances, not masters
/// built one by one.
#[test]
fn a_designspace_that_cannot_interpolate_stops_what_interpolates() {
    type Edit = fn(&mut Designspace);
    let cases: [(Edit, &str); 4] = [
        (|d| d.axes[0].values = Some(vec![0.0, 100.0]), "discrete"),
        (
            |d| {
                d.axis_mappings = Some(AxisMappings {
                    mappings: vec![AxisMappingEntry::default()],
                    ..AxisMappings::default()
                });
            },
            "avar2",
        ),
        (|d| d.masters[1].location = at(0.0), "same location"),
        (
            |d| {
                d.rules.rules.push(Rule {
                    condition_sets: vec![tf_model::ConditionSet::default()],
                    substitutions: vec![Substitution {
                        name: name("A"),
                        with: name("nowhere"),
                    }],
                    ..Rule::default()
                });
            },
            "\"nowhere\"",
        ),
    ];
    for (edit, text) in cases {
        let mut font = clean(2);
        edit_designspace(&mut font, edit);
        let (severity, _, finding) = one(&font, Variable, "designspace");
        assert_eq!(severity, Blocking);
        says(&finding, text);
        assert_eq!(found(&font, Desktop, "designspace"), [], "{text}");

        edit_designspace(&mut font, |d| d.instances = vec![instance(50.0)]);
        assert_eq!(one(&font, Desktop, "designspace").0, Blocking, "{text}");
    }
}

#[test]
fn an_instance_outside_the_axes_stops_static_fonts() {
    let mut font = clean(2);
    edit_designspace(&mut font, |d| {
        d.instances = vec![instance(50.0), instance(900.0)];
    });
    let (severity, _, finding) = one(&font, Web, "designspace");
    assert_eq!(severity, Blocking);
    says(&finding, "the instance \"Medium\" cannot be made");
    assert_eq!(found(&font, Variable, "designspace"), []);
}

#[test]
fn masters_that_do_not_match_stop_what_interpolates() {
    let mut font = clean(2);
    set(&mut font, "A", |i| {
        let mut layer = mapped('A', triangle());
        if i == 1 {
            layer.contours.push(layer.contours[0].clone());
        }
        Some(layer)
    });
    let (severity, glyph, finding) = one(&font, Variable, "compatibility");
    assert_eq!((severity, &*glyph), (Blocking, "A"));
    says(&finding, "in the master \"M1\"");
    assert_eq!(one(&font, Desktop, "compatibility").0, Warning);

    edit_designspace(&mut font, |d| d.instances = vec![instance(50.0)]);
    assert_eq!(one(&font, Desktop, "compatibility").0, Blocking);
}

#[test]
fn other_anchors_in_a_master_never_stop_an_export() {
    let mut font = clean(2);
    set(&mut font, "A", |i| {
        let mut layer = mapped('A', triangle());
        if i == 1 {
            layer.anchors.push(Anchor {
                x: 0.0,
                y: 0.0,
                name: Some(name("top")),
                color: None,
                identifier: None,
                lib: None,
            });
        }
        Some(layer)
    });
    assert_eq!(one(&font, Variable, "compatibility").0, Warning);
}

#[test]
fn a_sparse_master_is_checked_too() {
    let mut font = clean(2);
    edit_source(&mut font, 0, |source| {
        let layer = SourceLayer::new(LayerId(9), name("{50}"));
        source.layers.push(layer);
    });
    edit_designspace(&mut font, |d| {
        let mut sparse = d.masters[0].clone();
        sparse.stylename = None;
        sparse.layer = Some(LayerId(9));
        sparse.location = at(50.0);
        d.masters.push(sparse);
    });
    assert_eq!(run(&font, Variable), []);

    let id = font.glyphs().id_of("A").unwrap();
    let mut glyph = (**font.glyph(id).unwrap()).clone();
    let wide = GlyphLayer {
        width: 70_000.0,
        ..triangle()
    };
    glyph.layers.insert(LayerId(9), Arc::new(wide));
    font.replace_glyph(id, Arc::new(glyph)).unwrap();
    says(
        &one(&font, Variable, "numbers").2,
        "in the master \"0.ufo\"",
    );
}

fn with_features(first: &str, second: &str) -> Font {
    let mut font = clean(2);
    edit_source(&mut font, 0, |source| source.features = first.into());
    edit_source(&mut font, 1, |source| source.features = second.into());
    font
}

/// Every case was tried with fontc 3.0.0, which merges the code of all masters.
#[test]
fn feature_code_that_fontc_merges_is_not_stopped() {
    let sub = "feature ss01 { sub A by B; } ss01;";
    let kern = "feature kern { pos A A 1; } kern;";
    for (first, other) in [
        (kern, ""),
        (kern, "feature kern { pos A A 9; pos A B 2; } kern; # x"),
        (kern, "@X=[A]; feature kern { pos @X A <0 0 9 0>; } kern;"),
        (kern, "feature kern { lookupflag 0; pos A A 1; } kern;"),
        (
            kern,
            "feature kern { pos A A 1; subtable; pos B B 1; } kern;",
        ),
        (
            sub,
            "languagesystem DFLT dflt;\nfeature ss01 {sub  A by\n B;}ss01;",
        ),
        (sub, "feature ss01 { substitute A by B; sub A by B; } ss01;"),
        (
            sub,
            "feature ss01 { script DFLT; language dflt; sub A by B; } ss01;",
        ),
        (sub, "@x=[A]; feature ss01 { sub @x by B; } ss01;"),
        (sub, "feature ss01 { sub [A] by B; } ss01;"),
        (
            sub,
            "feature ss01 { sub A by B; } ss01; table name { nameid 9 \"}; # \"; } name;",
        ),
        (
            "feature liga { sub A by B; sub B by A; } liga;",
            "feature liga { sub B by A; sub A by B; } liga;",
        ),
        // Cannot be told from here: the file is not read.
        (sub, "include(other.fea);"),
    ] {
        for (first, other) in [(first, other), (other, first)] {
            let font = with_features(first, other);
            assert_eq!(found(&font, Variable, "features"), [], "{first} {other}");
        }
    }
}

/// As above: fontc refuses each of these.
#[test]
fn feature_code_that_fontc_cannot_merge_stops_a_variable_font() {
    let sub = "feature ss01 { sub A by B; } ss01;";
    let kern = "feature kern { pos A A 1; } kern;";
    let aalt = "feature aalt { feature ss01; feature ss02; } aalt;";
    for (first, other) in [
        (sub, "# nothing"),
        (sub, "feature ss01 { sub B by A; } ss01;"),
        (
            sub,
            "languagesystem latn dflt; feature ss01 { sub A by B; } ss01;",
        ),
        (sub, "feature ss01 { lookup a { sub A by B; } a; } ss01;"),
        (
            sub,
            "feature ss01 { featureNames { name \"a;\"; }; sub A by B; } ss01;",
        ),
        (kern, "languagesystem DFLT dflt;"),
        (
            kern,
            "feature kern { lookupflag RightToLeft; pos A A 1; } kern;",
        ),
        (aalt, "feature aalt { feature ss02; feature ss01; } aalt;"),
        (aalt, "feature aalt { feature ss01; } aalt;"),
    ] {
        for (first, other) in [(first, other), (other, first)] {
            let font = with_features(first, other);
            let (severity, _, finding) = one(&font, Variable, "features");
            assert_eq!(severity, Blocking, "{other}");
            says(&finding, "in the master \"M1\"");
            assert_eq!(found(&font, Desktop, "features"), []);
        }
    }
}
