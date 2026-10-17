//! Fixture tests for UFO load and save: the G1 checks on `min.ufo` and on a rich UFO built
//! in a temp dir, glyph file names (G10), refused input (G3, limits, paths, `Uid`), the
//! folder swap recovery and saving without a session.

// A test binary: helpers outside `#[test]` functions unwrap too (clippy.toml covers tests only).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::Path;
use std::sync::Arc;

use common::{TempDir, check_g1, copy_dir, min_ufo};
use norad::{
    AffineTransform, Anchor, Codepoints, Color, Component, Contour, ContourPoint, Glyph, Guideline,
    Identifier, Image, Line, Name, PointType,
};
use tf_io::{UfoSession, load_ufo, save_ufo};
use tf_model::GlyphLayer;

fn plist_dict(pairs: &[(&str, plist::Value)]) -> plist::Dictionary {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect()
}

fn lib(key: &str) -> plist::Dictionary {
    plist_dict(&[(key, plist::Value::String("value".into()))])
}

fn id(text: &str) -> Option<Identifier> {
    Some(Identifier::new(text).unwrap())
}

fn name(text: &str) -> Name {
    Name::new(text).unwrap()
}

/// A glyph that uses every glif element, with object libs on every object type.
fn rich_glyph(glyph_name: &str, base: &str) -> Glyph {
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

const PNG: &[u8] = &[137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 0];

/// Writes a UFO that exercises every part of the mapping, plus an unknown top-level file
/// and folder (kept by the save).
fn write_rich_ufo(path: &Path) {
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

fn assert_code(result: Result<impl std::fmt::Debug, tf_io::IoError>, code: &str, needle: &str) {
    let error = result.expect_err("expected an error");
    assert_eq!(error.code(), code, "{error}");
    assert!(
        error.to_string().contains(needle),
        "{error} lacks {needle:?}"
    );
}

#[test]
fn min_ufo_passes_g1() {
    let scratch = TempDir::new("g1-min");
    let report = check_g1(&min_ufo(), scratch.path());
    assert_eq!(report.baseline_save_failed, None);
    assert!(report.kept_extra_files.is_empty());
    // norad accepts comments outside `<glyph>` and drops them; the fixture has some.
    assert_eq!(
        report.losses,
        [
            "glyphs/A_.glif: XML comments 2 -> 0",
            "glyphs/A_acute.glif: XML comments 1 -> 0",
            "glyphs/O_.glif: XML comments 2 -> 0",
            "glyphs/_notdef.glif: XML comments 2 -> 0",
            "glyphs/acute.glif: XML comments 1 -> 0",
            "metainfo.plist: creator Some(\"com.typefaced.fixtures\") -> Some(\"org.linebender.norad\")",
        ]
    );
}

#[test]
fn a_rich_ufo_passes_g1_and_keeps_unknown_files() {
    let scratch = TempDir::new("g1-rich");
    let input = scratch.join("rich.ufo");
    write_rich_ufo(&input);
    let report = check_g1(&input, scratch.path());
    assert_eq!(report.baseline_save_failed, None);
    assert_eq!(report.kept_extra_files, ["README.txt", "notes/todo.txt"]);
    assert!(report.losses.is_empty(), "{:?}", report.losses);
    // The empty first side came back from the shadow font.
    let kerning = std::fs::read_to_string(scratch.join("tf-first.ufo/kerning.plist")).unwrap();
    assert!(kerning.contains("<key>B</key>\n\t<dict/>"), "{kerning}");
}

#[test]
fn the_model_holds_what_the_rich_ufo_holds() {
    let scratch = TempDir::new("rich-model");
    let input = scratch.join("rich.ufo");
    write_rich_ufo(&input);
    let (font, _) = load_ufo(&input).unwrap();
    let source = font.source(font.default_source()).unwrap();
    assert_eq!(source.font_info.family_name(), Some("Rich"));
    assert_eq!(source.font_info.units_per_em(), Some(1000.0));
    assert_eq!(source.font_info.guidelines.as_ref().unwrap().len(), 2);
    assert_eq!(source.layers.len(), 2);
    assert_eq!(source.layers[1].name.as_str(), "public.background");
    assert_eq!(source.kerning.len(), 2);
    assert_eq!(
        source.data.keys().collect::<Vec<_>>(),
        ["com.example/sub/notes.txt"]
    );
    let a = font.glyph(font.glyphs().id_of("A").unwrap()).unwrap();
    assert_eq!(a.layers.len(), 2);
    let layer = &a.layers[&font.default_layer()];
    assert_eq!(layer.codepoints.as_slice(), ['A', 'a']);
    assert_eq!(layer.contours[0].points[0].lib.as_ref().unwrap().len(), 1);
    assert_eq!(layer.image.as_ref().unwrap().file_name, "bg.png");
}

#[test]
fn existing_glyphs_keep_their_file_names_and_new_ones_get_norads() {
    let scratch = TempDir::new("g10");
    let input = scratch.join("in.ufo");
    copy_dir(&min_ufo(), &input);
    let contents = input.join("glyphs/contents.plist");
    let text = std::fs::read_to_string(&contents).unwrap();
    std::fs::write(&contents, text.replace("A_.glif", "custom-a.glif")).unwrap();
    std::fs::rename(
        input.join("glyphs/A_.glif"),
        input.join("glyphs/custom-a.glif"),
    )
    .unwrap();

    let (mut font, mut session) = load_ufo(&input).unwrap();
    let acute = font.glyphs().id_of("acute").unwrap();
    font.remove_glyph(acute).unwrap();
    let mut b = tf_model::Glyph::new(tf_model::Name::new("B").unwrap());
    b.layers.insert(
        font.default_layer(),
        Arc::new(GlyphLayer {
            width: 500.0,
            ..GlyphLayer::default()
        }),
    );
    font.insert_glyph(Arc::new(b)).unwrap();
    let output = scratch.join("out.ufo");
    save_ufo(&font, &mut session, &output).unwrap();

    let saved = std::fs::read_to_string(output.join("glyphs/contents.plist")).unwrap();
    assert!(saved.contains("<string>custom-a.glif</string>"), "{saved}");
    assert!(
        saved.contains("<key>B</key>\n\t<string>B_.glif</string>"),
        "{saved}"
    );
    assert!(!saved.contains("<string>acute.glif</string>"), "{saved}");
    assert!(output.join("glyphs/custom-a.glif").exists());
    assert!(!output.join("glyphs/acute.glif").exists());
    // The session follows the save: a second save keeps the same names.
    save_ufo(&font, &mut session, &output).unwrap();
    assert!(output.join("glyphs/custom-a.glif").exists());
}

#[test]
fn a_model_edit_reaches_the_saved_glif() {
    let scratch = TempDir::new("edit");
    let (mut font, mut session) = load_ufo(&min_ufo()).unwrap();
    let id = font.glyphs().id_of("A").unwrap();
    let mut glyph = (**font.glyph(id).unwrap()).clone();
    let layer = Arc::make_mut(glyph.layers.get_mut(&font.default_layer()).unwrap());
    layer.width = 777.0;
    font.replace_glyph(id, Arc::new(glyph)).unwrap();
    let output = scratch.join("out.ufo");
    save_ufo(&font, &mut session, &output).unwrap();
    let glif = std::fs::read_to_string(output.join("glyphs/A_.glif")).unwrap();
    assert!(glif.contains("<advance width=\"777\"/>"), "{glif}");
}

#[test]
fn saving_without_a_session_gives_the_same_model_back() {
    let scratch = TempDir::new("no-session");
    let input = scratch.join("rich.ufo");
    write_rich_ufo(&input);
    let (font, _) = load_ufo(&input).unwrap();
    let output = scratch.join("new.ufo");
    save_ufo(&font, &mut UfoSession::default(), &output).unwrap();
    let (again, _) = load_ufo(&output).unwrap();
    assert_eq!(again, font);
}

#[test]
fn a_comment_inside_a_glyph_is_refused_naming_the_file() {
    let scratch = TempDir::new("g3");
    let input = scratch.join("in.ufo");
    copy_dir(&min_ufo(), &input);
    let glif = input.join("glyphs/A_.glif");
    let text = std::fs::read_to_string(&glif).unwrap();
    std::fs::write(
        &glif,
        text.replace("<outline>", "<outline>\n    <!-- a comment -->"),
    )
    .unwrap();
    assert_code(load_ufo(&input), "E_UFO_UNSUPPORTED_XML", "A_.glif");
}

#[test]
fn a_file_over_the_size_limit_is_refused_before_parsing() {
    let scratch = TempDir::new("limit");
    let input = scratch.join("in.ufo");
    copy_dir(&min_ufo(), &input);
    let big = std::fs::File::create(input.join("glyphs/A_.glif")).unwrap();
    big.set_len(tf_io::MAX_FILE_BYTES + 1).unwrap();
    assert_code(load_ufo(&input), "E_LIMIT_EXCEEDED", "A_.glif");
}

/// Writes `min.ufo` with the file name of glyph `A` replaced by `file`.
fn with_glyph_file(scratch: &TempDir, file: &str) -> std::path::PathBuf {
    let input = scratch.join(&format!("in-{}.ufo", scratch_index(file)));
    copy_dir(&min_ufo(), &input);
    let contents = input.join("glyphs/contents.plist");
    let text = std::fs::read_to_string(&contents).unwrap();
    let escaped = file.replace('&', "&amp;");
    std::fs::write(
        &contents,
        text.replace(
            "<string>A_.glif</string>",
            &format!("<string>{escaped}</string>"),
        ),
    )
    .unwrap();
    input
}

fn scratch_index(file: &str) -> String {
    file.bytes().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn every_path_escape_in_contents_plist_is_refused() {
    let scratch = TempDir::new("escape");
    for file in [
        "C:\\Windows\\win.ini",
        "/etc/passwd",
        "\\\\tf-io-test.invalid\\share\\A_.glif",
        "//tf-io-test.invalid/share/A_.glif",
        "\\\\?\\UNC\\tf-io-test.invalid\\share\\A_.glif",
        "\\\\.\\pipe\\x",
        "C:A_.glif",
        "\\A_.glif",
        "../A_.glif",
        "..",
        "sub/A_.glif",
        "sub\\A_.glif",
        "A_.glif:stream",
        "CON",
        "nul.glif",
        "",
    ] {
        let input = with_glyph_file(&scratch, file);
        assert_code(load_ufo(&input), "E_PATH_OUTSIDE_PROJECT", "contents.plist");
    }
}

#[test]
fn a_path_escape_in_layercontents_plist_is_refused() {
    let scratch = TempDir::new("escape-layer");
    for folder in ["../glyphs", "\\\\tf-io-test.invalid\\share", "C:\\glyphs"] {
        let input = scratch.join(&format!("in-{}.ufo", scratch_index(folder)));
        copy_dir(&min_ufo(), &input);
        let path = input.join("layercontents.plist");
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(
            &path,
            text.replace(
                "<string>glyphs</string>",
                &format!("<string>{folder}</string>"),
            ),
        )
        .unwrap();
        assert_code(
            load_ufo(&input),
            "E_PATH_OUTSIDE_PROJECT",
            "layercontents.plist",
        );
    }
}

/// Creates a directory link (a junction on Windows, a symlink elsewhere); `false` when the
/// OS does not allow it here.
fn link_dir(target: &Path, link: &Path) -> bool {
    #[cfg(windows)]
    {
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .is_ok_and(|out| out.status.success())
    }
    #[cfg(not(windows))]
    {
        std::os::unix::fs::symlink(target, link).is_ok()
    }
}

#[test]
fn a_link_inside_the_ufo_is_refused() {
    let scratch = TempDir::new("link");
    let outside = scratch.join("outside");
    copy_dir(&min_ufo().join("glyphs"), &outside);
    let input = scratch.join("in.ufo");
    copy_dir(&min_ufo(), &input);
    std::fs::remove_dir_all(input.join("glyphs")).unwrap();
    if !link_dir(&outside, &input.join("glyphs")) {
        eprintln!("skipped: this OS refused to create a directory link");
        return;
    }
    assert_code(load_ufo(&input), "E_PATH_OUTSIDE_PROJECT", "glyphs");
}

#[test]
fn a_file_symlink_inside_the_ufo_is_refused() {
    let scratch = TempDir::new("file-link");
    let input = scratch.join("in.ufo");
    copy_dir(&min_ufo(), &input);
    let glif = input.join("glyphs/A_.glif");
    let outside = scratch.join("A_.glif");
    std::fs::rename(&glif, &outside).unwrap();
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(&outside, &glif).is_ok();
    #[cfg(not(windows))]
    let made = std::os::unix::fs::symlink(&outside, &glif).is_ok();
    if !made {
        eprintln!("skipped: creating file symlinks needs a privilege on this machine");
        return;
    }
    assert_code(load_ufo(&input), "E_PATH_OUTSIDE_PROJECT", "A_.glif");
}

#[test]
fn a_binary_plist_uid_is_refused() {
    let scratch = TempDir::new("uid");
    let input = scratch.join("in.ufo");
    copy_dir(&min_ufo(), &input);
    let lib = plist::Value::Dictionary(plist_dict(&[(
        "com.example.uid",
        plist::Value::Uid(plist::Uid::new(7)),
    )]));
    lib.to_file_binary(input.join("lib.plist")).unwrap();
    assert_code(load_ufo(&input), "E_INVALID_FIELD", "com.example.uid");
}

#[test]
fn object_libs_left_in_lib_plist_without_fontinfo_are_dropped_and_reported() {
    let scratch = TempDir::new("objlibs");
    let input = scratch.join("in.ufo");
    copy_dir(&min_ufo(), &input);
    std::fs::remove_file(input.join("fontinfo.plist")).unwrap();
    let lib = plist::Value::Dictionary(plist_dict(&[
        ("com.example.keep", plist::Value::Boolean(true)),
        (
            "public.objectLibs",
            plist::Value::Dictionary(plist_dict(&[(
                "orphan",
                plist::Value::Dictionary(lib("x")),
            )])),
        ),
    ]));
    lib.to_file_xml(input.join("lib.plist")).unwrap();
    let (font, _) = load_ufo(&input).unwrap();
    let source = font.source(font.default_source()).unwrap();
    assert!(source.lib.contains_key("com.example.keep"));
    assert!(!source.lib.contains_key("public.objectLibs"));

    let g1 = scratch.join("g1");
    std::fs::create_dir(&g1).unwrap();
    let report = check_g1(&input, &g1);
    assert!(report.baseline_save_failed.is_some());
    assert!(
        report
            .losses
            .contains(&"lib.plist: key dropped: public.objectLibs".to_owned()),
        "{:?}",
        report.losses
    );
}

#[test]
fn an_interrupted_swap_is_recovered_on_load() {
    let scratch = TempDir::new("recover");
    let target = scratch.join("font.ufo");
    copy_dir(&min_ufo(), &scratch.join("font.ufo.tf-old"));
    std::fs::create_dir(scratch.join("font.ufo.tf-tmp")).unwrap();
    std::fs::write(scratch.join("font.ufo.tf-tmp/partial"), b"x").unwrap();
    let (font, _) = load_ufo(&target).unwrap();
    assert!(font.glyphs().id_of("A").is_some());
    assert!(target.join("metainfo.plist").exists());
    assert!(!scratch.join("font.ufo.tf-old").exists());
    assert!(!scratch.join("font.ufo.tf-tmp").exists());
}

#[test]
fn a_stale_old_folder_next_to_a_complete_target_is_removed_on_load() {
    let scratch = TempDir::new("stale-old");
    let target = scratch.join("font.ufo");
    copy_dir(&min_ufo(), &target);
    copy_dir(&min_ufo(), &scratch.join("font.ufo.tf-old"));
    load_ufo(&target).unwrap();
    assert!(!scratch.join("font.ufo.tf-old").exists());
}

#[test]
fn saving_over_an_existing_ufo_replaces_it() {
    let scratch = TempDir::new("overwrite");
    let target = scratch.join("font.ufo");
    copy_dir(&min_ufo(), &target);
    std::fs::write(target.join("glyphs/stray.glif"), b"not listed").unwrap();
    let (font, mut session) = load_ufo(&target).unwrap();
    save_ufo(&font, &mut session, &target).unwrap();
    assert!(!target.join("glyphs/stray.glif").exists());
    assert!(!scratch.join("font.ufo.tf-old").exists());
    assert!(!scratch.join("font.ufo.tf-tmp").exists());
    load_ufo(&target).unwrap();
}

#[test]
fn a_missing_ufo_fails_with_an_io_code() {
    let scratch = TempDir::new("missing");
    assert_code(
        load_ufo(&scratch.join("nothing.ufo")),
        "E_IO",
        "nothing.ufo",
    );
}

#[test]
fn saving_over_a_folder_that_is_not_a_ufo_is_refused() {
    let scratch = TempDir::new("not-a-ufo");
    let target = scratch.join("Documents");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("letter.txt"), b"keep me").unwrap();
    let (font, mut session) = load_ufo(&min_ufo()).unwrap();
    assert_code(
        save_ufo(&font, &mut session, &target),
        "E_SAVE_FAILED",
        "not a UFO",
    );
    assert_eq!(
        std::fs::read(target.join("letter.txt")).unwrap(),
        b"keep me"
    );
    assert!(!scratch.join("Documents.tf-tmp").exists());
}

/// `min.ufo` with one extra `data/` or `images/` entry.
fn with_store_entry(data: bool, key: &str) -> tf_model::Font {
    let (mut font, _) = load_ufo(&min_ufo()).unwrap();
    let id = font.default_source();
    let mut source = (**font.source(id).unwrap()).clone();
    let store = if data {
        &mut source.data
    } else {
        &mut source.images
    };
    Arc::make_mut(store).insert(key.into(), Arc::from(PNG));
    font.replace_source(id, Arc::new(source)).unwrap();
    font
}

#[test]
fn a_store_path_that_leaves_its_folder_is_refused_on_save() {
    let scratch = TempDir::new("store-escape");
    for (data, key) in [
        (true, "../escape.txt"),
        (true, "a/../../x"),
        (false, ".."),
        (false, "C:x.png"),
    ] {
        let font = with_store_entry(data, key);
        let target = scratch.join("out.ufo");
        assert_code(
            save_ufo(&font, &mut UfoSession::default(), &target),
            "E_INVALID_FIELD",
            key,
        );
        assert!(!scratch.join("escape.txt").exists());
        assert!(!target.exists());
    }
}
