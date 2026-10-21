//! The rich test UFO, built with norad: every glif element, object libs on every object
//! type, two layers, font guidelines, kerning with an empty first side, groups, features,
//! data and images, plus an unknown top-level file and folder.

use std::path::Path;

use norad::{
    AffineTransform, Anchor, Codepoints, Color, Component, Contour, ContourPoint, Glyph, Guideline,
    Identifier, Image, Line, Name, PointType,
};

pub fn plist_dict(pairs: &[(&str, plist::Value)]) -> plist::Dictionary {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect()
}

pub fn lib(key: &str) -> plist::Dictionary {
    plist_dict(&[(key, plist::Value::String("value".into()))])
}

pub fn id(text: &str) -> Option<Identifier> {
    Some(Identifier::new(text).unwrap())
}

pub fn name(text: &str) -> Name {
    Name::new(text).unwrap()
}

/// A glyph that uses every glif element, with object libs on every object type.
pub fn rich_glyph(glyph_name: &str, base: &str) -> Glyph {
    let mut glyph = Glyph::new(glyph_name);
    glyph.width = 600.0;
    glyph.height = 700.5;
    glyph.codepoints = Codepoints::new(['A', 'a']);
    glyph.note = Some("a note\nover two lines".into());
    let mut point = ContourPoint::new(
        0.0,
        0.0,
        PointType::Line,
        false,
        Some(name("start")),
        id("p1"),
    );
    point.replace_lib(lib("com.example.point"));
    let mut contour = Contour::new(
        vec![
            point,
            ContourPoint::new(0.0, 100.0, PointType::OffCurve, false, None, None),
            ContourPoint::new(100.0, 100.0, PointType::OffCurve, false, None, None),
            ContourPoint::new(100.0, 0.0, PointType::Curve, true, None, None),
            ContourPoint::new(50.0, -10.0, PointType::QCurve, false, None, None),
        ],
        id("c1"),
    );
    contour.replace_lib(lib("com.example.contour"));
    let open = Contour::new(
        vec![
            ContourPoint::new(0.0, 0.0, PointType::Move, false, None, None),
            ContourPoint::new(10.0, 10.0, PointType::Line, false, None, None),
        ],
        None,
    );
    glyph.contours = vec![contour, open];
    let mut component = Component::new(
        name(base),
        AffineTransform {
            x_scale: 0.5,
            xy_scale: 0.1,
            yx_scale: -0.1,
            y_scale: 2.0,
            x_offset: 10.0,
            y_offset: -20.25,
        },
        id("k1"),
    );
    component.replace_lib(lib("com.example.component"));
    glyph.components = vec![component];
    let red = Color::new(1.0, 0.0, 0.0, 0.5).unwrap();
    let mut anchor = Anchor::new(300.0, 700.0, Some(name("top")), Some(red), id("a1"));
    anchor.replace_lib(lib("com.example.anchor"));
    glyph.anchors = vec![anchor, Anchor::new(1.0, 2.0, None, None, None)];
    let mut guide = Guideline::new(
        Line::Angle {
            x: 1.0,
            y: 2.0,
            degrees: 45.0,
        },
        Some(name("diagonal")),
        Some(red),
        id("g1"),
    );
    guide.replace_lib(lib("com.example.guideline"));
    glyph.guidelines = vec![
        guide,
        Guideline::new(Line::Vertical(10.0), None, None, None),
    ];
    glyph.image = Some(Image::new("bg.png".into(), Some(red), AffineTransform::default()).unwrap());
    glyph.lib = plist_dict(&[
        ("com.example.z", plist::Value::Boolean(true)),
        ("com.example.a", plist::Value::Real(0.25)),
    ]);
    glyph
}

pub const PNG: &[u8] = &[137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 0];

/// Writes a UFO that exercises every part of the mapping, plus an unknown top-level file
/// and folder (kept by the save).
pub fn write_rich_ufo(path: &Path) {
    let mut font = norad::Font::new();
    font.font_info.family_name = Some("Rich".into());
    font.font_info.style_name = Some("Bold Italic".into());
    font.font_info.units_per_em = Some(1000u32.into());
    font.font_info.ascender = Some(750.0);
    font.font_info.descender = Some(-250.5);
    font.font_info.italic_angle = Some(-12.0);
    font.font_info.open_type_os2_panose = None;
    font.font_info.postscript_blue_values = Some(vec![-10.0, 0.0, 500.0, 510.0]);
    font.font_info.open_type_os2_selection = Some(vec![7, 8]);
    let mut guide = Guideline::new(Line::Horizontal(500.0), Some(name("x")), None, id("fg1"));
    guide.replace_lib(lib("com.example.fontGuide"));
    font.font_info.guidelines = Some(vec![
        guide,
        Guideline::new(Line::Vertical(0.0), None, None, None),
    ]);
    let date = plist::Date::from_xml_format("2024-01-31T12:00:00Z").unwrap();
    font.lib = plist_dict(&[
        (
            "public.glyphOrder",
            plist::Value::Array(vec!["A".into(), "B".into()]),
        ),
        ("com.example.int", plist::Value::Integer((-5i64).into())),
        ("com.example.big", plist::Value::Integer(u64::MAX.into())),
        ("com.example.date", plist::Value::Date(date)),
        ("com.example.data", plist::Value::Data(vec![0, 1, 2])),
        (
            "com.example.nested",
            plist::Value::Dictionary(lib("com.example.inner")),
        ),
    ]);
    font.groups.insert(name("public.kern1.A"), vec![name("A")]);
    font.groups.insert(name("public.kern2.B"), vec![name("B")]);
    font.kerning.insert(
        name("public.kern1.A"),
        [(name("public.kern2.B"), -10.0), (name("B"), 5.5)]
            .into_iter()
            .collect(),
    );
    // A first side with no pairs: the model has no home for it (G10 restores it).
    font.kerning.insert(name("B"), Default::default());
    font.features = "feature kern {\n    pos A B -10;\n} kern;\n".into();
    font.data
        .insert("com.example/sub/notes.txt".into(), b"notes".to_vec())
        .unwrap();
    font.images.insert("bg.png".into(), PNG.to_vec()).unwrap();
    font.default_layer_mut().insert_glyph(rich_glyph("A", "B"));
    font.default_layer_mut().insert_glyph(Glyph::new("B"));
    let background = font.layers.new_layer("public.background").unwrap();
    background.color = Some(Color::new(0.5, 0.5, 0.5, 1.0).unwrap());
    background.lib = lib("com.example.layer");
    background.insert_glyph(rich_glyph("A", "B"));
    font.save(path).unwrap();
    std::fs::write(path.join("README.txt"), b"not a UFO file").unwrap();
    std::fs::create_dir(path.join("notes")).unwrap();
    std::fs::write(path.join("notes/todo.txt"), b"todo").unwrap();
}

pub fn assert_code(result: Result<impl std::fmt::Debug, tf_io::IoError>, code: &str, needle: &str) {
    let error = result.expect_err("expected an error");
    assert_eq!(error.code(), code, "{error}");
    assert!(
        error.to_string().contains(needle),
        "{error} lacks {needle:?}"
    );
}
