//! Fixture tests for UFO load and save: the G1 checks on `min.ufo` and on a rich UFO built
//! in a temp dir, glyph file names (G10), refused input (G3, limits, paths, `Uid`), the
//! folder swap recovery and saving without a session.

// A test binary: helpers outside `#[test]` functions unwrap too (clippy.toml covers tests only).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use common::rich::{PNG, assert_code, lib, plist_dict, write_rich_ufo};
use common::{TempDir, check_g1, copy_dir, link_dir, min_ufo, write_edited};
use tf_io::{UfoSession, load_ufo, save_ufo};
use tf_model::GlyphLayer;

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
    save_ufo(&font, &mut session, &output, false).unwrap();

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
    save_ufo(&font, &mut session, &output, false).unwrap();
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
    save_ufo(&font, &mut session, &output, false).unwrap();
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
    save_ufo(&font, &mut UfoSession::default(), &output, false).unwrap();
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
fn a_ufo_norad_cannot_parse_is_malformed() {
    let scratch = TempDir::new("malformed");
    for (file, from, to) in [
        ("glyphs/A_.glif", "<outline>", "<outline><bogus"),
        ("fontinfo.plist", "<dict>", "<dict><key>unitsPerEm</key>"),
        (
            "metainfo.plist",
            "<integer>3</integer>",
            "<integer>99</integer>",
        ),
    ] {
        let input = scratch.join(&format!("in-{}.ufo", file.len() + to.len()));
        copy_dir(&min_ufo(), &input);
        let path = input.join(file);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{file}");
        std::fs::write(&path, text.replacen(from, to, 1)).unwrap();
        assert_code(load_ufo(&input), "E_UFO_MALFORMED", "in-");
    }
}

#[test]
fn files_a_layer_folder_does_not_list_are_dropped_and_reported() {
    let scratch = TempDir::new("unlisted");
    let input = scratch.join("in.ufo");
    copy_dir(&min_ufo(), &input);
    std::fs::write(input.join("glyphs/stray.glif"), b"not listed").unwrap();
    std::fs::create_dir(input.join("glyphs/sub")).unwrap();
    std::fs::write(input.join("glyphs/sub/x.txt"), b"x").unwrap();
    let (font, mut session) = load_ufo(&input).unwrap();
    assert_eq!(
        session.unlisted_files(),
        ["glyphs/stray.glif", "glyphs/sub"]
    );
    // After a save the session describes the written folder, which has none.
    save_ufo(&font, &mut session, &scratch.join("out.ufo"), false).unwrap();
    assert!(session.unlisted_files().is_empty());
    let work = scratch.join("work");
    std::fs::create_dir(&work).unwrap();
    let report = check_g1(&input, &work);
    for path in ["glyphs/stray.glif", "glyphs/sub"] {
        let line = format!("{path}: in a layer folder but not in contents.plist, dropped");
        assert!(report.losses.contains(&line), "{:?}", report.losses);
    }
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
    for folder in [
        "../glyphs",
        "..",
        "\\\\tf-io-test.invalid\\share",
        "//tf-io-test.invalid/share",
        "\\\\?\\UNC\\tf-io-test.invalid\\share",
        "C:\\glyphs",
        "C:glyphs",
        "glyphs:stream",
        "CON",
        "",
    ] {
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
    if !common::link_file(&outside, &glif) {
        eprintln!("skipped: creating file symlinks needs a privilege on this machine");
        return;
    }
    assert_code(load_ufo(&input), "E_PATH_OUTSIDE_PROJECT", "A_.glif");
}

#[test]
fn a_binary_plist_is_refused() {
    let scratch = TempDir::new("binary-plist");
    let input = scratch.join("in.ufo");
    copy_dir(&min_ufo(), &input);
    let lib = plist::Value::Dictionary(plist_dict(&[(
        "com.example.flag",
        plist::Value::Boolean(true),
    )]));
    lib.to_file_binary(input.join("lib.plist")).unwrap();
    assert_code(load_ufo(&input), "E_UFO_MALFORMED", "lib.plist");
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
fn an_old_folder_next_to_a_complete_target_is_kept_and_blocks_the_next_save() {
    let scratch = TempDir::new("stale-old");
    let target = scratch.join("font.ufo");
    copy_dir(&min_ufo(), &target);
    copy_dir(&min_ufo(), &scratch.join("font.ufo.tf-old"));
    let (font, mut session) = load_ufo(&target).unwrap();
    assert!(scratch.join("font.ufo.tf-old/metainfo.plist").exists());
    let font = common::needs_full_save(&font);
    assert_code(
        save_ufo(&font, &mut session, &target, false),
        "E_SAVE_FAILED",
        "move it away",
    );
}

#[test]
fn saving_over_an_existing_ufo_replaces_it() {
    let scratch = TempDir::new("overwrite");
    let target = scratch.join("font.ufo");
    copy_dir(&min_ufo(), &target);
    std::fs::write(target.join("glyphs/stray.glif"), b"not listed").unwrap();
    let (font, mut session) = load_ufo(&target).unwrap();
    let font = common::needs_full_save(&font);
    save_ufo(&font, &mut session, &target, false).unwrap();
    assert!(!target.join("glyphs/stray.glif").exists());
    assert_eq!(std::fs::read_dir(scratch.path()).unwrap().count(), 1);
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
        save_ufo(&font, &mut session, &target, false),
        "E_SAVE_FAILED",
        "not a UFO",
    );
    assert_eq!(
        std::fs::read(target.join("letter.txt")).unwrap(),
        b"keep me"
    );
    assert_eq!(std::fs::read_dir(scratch.path()).unwrap().count(), 1);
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
            save_ufo(&font, &mut UfoSession::default(), &target, false),
            "E_INVALID_FIELD",
            key,
        );
        assert!(!scratch.join("escape.txt").exists());
        assert!(!target.exists());
    }
}

/// A number that is not finite is refused wherever a UFO can hold one (`#` stands for it).
#[test]
fn numbers_that_are_not_finite_are_refused() {
    let scratch = TempDir::new("not-finite");
    let lib = "<lib><dict><key>a</key><array><real>#</real></array></dict></lib><outline>";
    let edits = [
        ("glyphs/A_.glif", "x=\"140\"", "x=\"#\""),
        ("glyphs/A_.glif", "y=\"160\"", "y=\"#\""),
        ("glyphs/A_.glif", "width=\"600\"", "width=\"#\""),
        (
            "glyphs/A_.glif",
            "width=\"600\"",
            "width=\"600\" height=\"#\"",
        ),
        (
            "glyphs/A_.glif",
            "<outline>",
            "<anchor name=\"top\" x=\"1\" y=\"#\"/><outline>",
        ),
        (
            "glyphs/A_.glif",
            "<outline>",
            "<guideline x=\"#\"/><outline>",
        ),
        (
            "glyphs/A_.glif",
            "<outline>",
            "<guideline x=\"1\" y=\"#\" angle=\"45\"/><outline>",
        ),
        ("glyphs/A_.glif", "<outline>", lib),
        ("glyphs/A_acute.glif", "xOffset=\"120\"", "xOffset=\"#\""),
        ("glyphs/A_acute.glif", "xOffset=\"120\"", "xScale=\"#\""),
        ("fontinfo.plist", "<integer>750</integer>", "<real>#</real>"),
        (
            "fontinfo.plist",
            "<integer>1000</integer>",
            "<real>#</real>",
        ),
    ];
    for (i, (file, from, to)) in edits.into_iter().enumerate() {
        for (j, value) in ["nan", "inf"].into_iter().enumerate() {
            let input = scratch.join(&format!("in-{i}-{j}.ufo"));
            write_edited(&input, file, from, &to.replace('#', value));
            let finite = "must be a finite number";
            assert_code(load_ufo(&input), "E_INVALID_FIELD", finite);
        }
    }
    for value in ["nan", "inf"] {
        let input = scratch.join(&format!("kerning-{value}.ufo"));
        copy_dir(&min_ufo(), &input);
        let pair = format!("<key>A</key><dict><key>O</key><real>{value}</real></dict>");
        let text = format!("<plist version=\"1.0\"><dict>{pair}</dict></plist>");
        std::fs::write(input.join("kerning.plist"), &text).unwrap();
        assert_code(
            load_ufo(&input),
            "E_INVALID_FIELD",
            "the kerning of A and O",
        );
        let input = scratch.join(&format!("lib-{value}.ufo"));
        copy_dir(&min_ufo(), &input);
        std::fs::write(input.join("lib.plist"), &text).unwrap();
        assert_code(load_ufo(&input), "E_INVALID_FIELD", "a number in the lib");
    }
}
