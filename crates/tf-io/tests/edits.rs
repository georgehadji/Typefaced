//! Tests from the Step 9 review: model edits survive a save and a fixpoint, layer add, rename,
//! swap and remove; kept files never overwrite norad's output; Windows name aliases,
//! duplicate references and links at the UFO folder or its swap siblings are refused or
//! left alone.

// A test binary: helpers outside `#[test]` functions unwrap too (clippy.toml covers tests only).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::rich::{PNG, assert_code, write_rich_ufo};
use common::{TempDir, copy_dir, differing, files, link_dir, min_ufo};
use tf_io::{UfoSession, load_ufo, save_ufo};
use tf_model::{
    Anchor, Contour, Font, GlyphLayer, Identifier, LayerId, LibDict, LibValue, Name, Point,
    PointKind, Source, SourceLayer, keys,
};

fn name(text: &str) -> Name {
    Name::new(text).unwrap()
}

fn lib() -> Option<Arc<LibDict>> {
    let mut lib = LibDict::new();
    lib.insert("com.example.k".into(), LibValue::Boolean(true));
    Some(Arc::new(lib))
}

fn edit_source(font: &mut Font, edit: impl FnOnce(&mut Source)) {
    let id = font.default_source();
    let mut source = (**font.source(id).unwrap()).clone();
    edit(&mut source);
    font.replace_source(id, Arc::new(source)).unwrap();
}

fn edit_glyph(font: &mut Font, glyph: &str, edit: impl FnOnce(&mut tf_model::Glyph)) {
    let id = font.glyphs().id_of(glyph).unwrap();
    let mut data = (**font.glyph(id).unwrap()).clone();
    edit(&mut data);
    font.replace_glyph(id, Arc::new(data)).unwrap();
}

/// `layercontents.plist` of a saved UFO as `(layer name, folder)` pairs.
fn layer_folders(ufo: &Path) -> Vec<(String, String)> {
    let value = plist::Value::from_file(ufo.join("layercontents.plist")).unwrap();
    value
        .into_array()
        .unwrap()
        .into_iter()
        .map(|pair| {
            let pair = pair.into_array().unwrap();
            let text = |v: &plist::Value| v.as_string().unwrap().to_owned();
            (text(&pair[0]), text(&pair[1]))
        })
        .collect()
}

/// Saves `font`, then loads and saves the output again: the bytes must not change (no minted
/// identifiers, no reordering).
fn save_twice(font: &Font, session: &mut UfoSession, scratch: &TempDir) -> PathBuf {
    let first = scratch.join("first.ufo");
    save_ufo(font, session, &first, false).unwrap();
    let (again, mut session2) = load_ufo(&first).unwrap();
    assert_eq!(&again, font, "the saved UFO loads back as the edited model");
    let second = scratch.join("second.ufo");
    save_ufo(&again, &mut session2, &second, false).unwrap();
    let diff = differing(&files(&first), &files(&second));
    assert!(diff.is_empty(), "not a fixpoint after edits: {diff:?}");
    first
}

#[test]
fn edits_to_every_part_of_a_source_save_and_reach_a_fixpoint() {
    let scratch = TempDir::new("edits");
    let input = scratch.join("rich.ufo");
    write_rich_ufo(&input);
    let (mut font, mut session) = load_ufo(&input).unwrap();
    edit_source(&mut font, |source| {
        Arc::make_mut(&mut source.font_info)
            .fields
            .insert(keys::FAMILY_NAME.into(), LibValue::String("Edited".into()));
        Arc::make_mut(&mut source.lib).insert("com.example.new".into(), LibValue::Integer(7));
        source.kerning.insert((name("A"), name("B")), -42.0);
        source
            .groups
            .insert(name("public.kern1.B"), vec![name("B")]);
        source.features = Arc::from("# edited\n");
        Arc::make_mut(&mut source.data).insert("new.txt".into(), Arc::from(&b"new"[..]));
        Arc::make_mut(&mut source.images).insert("second.png".into(), Arc::from(PNG));
    });
    let background = LayerId(1);
    edit_glyph(&mut font, "A", |glyph| {
        let layer = Arc::make_mut(glyph.layers.get_mut(&background).unwrap());
        let mut point = Point::new(5.0, 5.0, PointKind::Line);
        point.identifier = Some(Identifier::new("np").unwrap());
        point.lib = lib();
        layer.contours.push(Contour {
            points: vec![point, Point::new(9.0, 9.0, PointKind::Line)],
            identifier: Some(Identifier::new("nc").unwrap()),
            lib: lib(),
        });
        layer.anchors.push(Anchor {
            x: 1.0,
            y: 1.0,
            name: Some(name("new")),
            color: None,
            identifier: Some(Identifier::new("na").unwrap()),
            lib: lib(),
        });
    });
    // A glyph only in the background layer.
    let mut only = tf_model::Glyph::new(name("onlyBackground"));
    only.layers
        .insert(background, Arc::new(GlyphLayer::default()));
    font.insert_glyph(Arc::new(only)).unwrap();

    let saved = save_twice(&font, &mut session, &scratch);
    let fontinfo = std::fs::read_to_string(saved.join("fontinfo.plist")).unwrap();
    assert!(fontinfo.contains("<string>Edited</string>"), "{fontinfo}");
    assert!(saved.join("data/new.txt").exists());
    assert!(saved.join("images/second.png").exists());
    assert!(!saved.join("glyphs/onlyB_ackground.glif").exists());
    assert!(
        saved
            .join("glyphs.public.background/onlyB_ackground.glif")
            .exists()
    );
}

#[test]
fn layers_can_be_added_renamed_swapped_and_removed() {
    let scratch = TempDir::new("layers");
    let input = scratch.join("rich.ufo");
    write_rich_ufo(&input);
    let (mut font, mut session) = load_ufo(&input).unwrap();
    // Rename the background and add two layers.
    edit_source(&mut font, |source| {
        source.layers[1].name = name("sketch");
        source.layers.push(SourceLayer::new(LayerId(7), name("x")));
        source.layers.push(SourceLayer::new(LayerId(8), name("y")));
    });
    let first = scratch.join("one.ufo");
    save_ufo(&font, &mut session, &first, false).unwrap();
    assert_eq!(
        layer_folders(&first),
        [
            ("public.default".to_owned(), "glyphs".to_owned()),
            ("sketch".to_owned(), "glyphs.sketch".to_owned()),
            ("x".to_owned(), "glyphs.x".to_owned()),
            ("y".to_owned(), "glyphs.y".to_owned()),
        ]
    );
    assert!(first.join("glyphs.sketch/A_.glif").exists());

    // Swap two names, then remove the renamed background (after its glyph leaves it).
    edit_source(&mut font, |source| {
        source.layers[2].name = name("y");
        source.layers[3].name = name("x");
    });
    let second = scratch.join("two.ufo");
    save_ufo(&font, &mut session, &second, false).unwrap();
    let names: Vec<String> = layer_folders(&second).into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["public.default", "sketch", "y", "x"]);
    let (reloaded, _) = load_ufo(&second).unwrap();
    assert_eq!(
        reloaded
            .source(reloaded.default_source())
            .unwrap()
            .layers
            .len(),
        4
    );

    edit_glyph(&mut font, "A", |glyph| {
        glyph.layers.remove(&LayerId(1));
    });
    edit_source(&mut font, |source| {
        source.layers.remove(1);
    });
    let third = scratch.join("three.ufo");
    save_ufo(&font, &mut session, &third, false).unwrap();
    let names: Vec<String> = layer_folders(&third).into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["public.default", "y", "x"]);
    assert!(!third.join("glyphs.sketch").exists());
}

#[test]
fn a_new_font_saves_its_default_layer_under_its_own_name() {
    let scratch = TempDir::new("new-font");
    let mut font = Font::new(
        tf_model::SourceId(0),
        Source::new(SourceLayer::new(LayerId(0), name("foreground"))),
    )
    .unwrap();
    let mut a = tf_model::Glyph::new(name("a"));
    a.layers.insert(LayerId(0), Arc::new(GlyphLayer::default()));
    font.insert_glyph(Arc::new(a)).unwrap();
    let saved = save_twice(&font, &mut UfoSession::default(), &scratch);
    assert_eq!(
        layer_folders(&saved),
        [("foreground".to_owned(), "glyphs".to_owned())]
    );
}

#[test]
fn a_kept_folder_never_overwrites_a_layer_folder_norad_writes() {
    let scratch = TempDir::new("collision");
    let input = scratch.join("in.ufo");
    copy_dir(&min_ufo(), &input);
    // A layer folder `layercontents.plist` does not list: kept as an unknown folder.
    copy_dir(
        &min_ufo().join("glyphs"),
        &input.join("glyphs.public.background"),
    );
    let (mut font, mut session) = load_ufo(&input).unwrap();
    edit_source(&mut font, |source| {
        source
            .layers
            .push(SourceLayer::new(LayerId(3), name("public.background")));
    });
    let target = scratch.join("out.ufo");
    assert_code(
        save_ufo(&font, &mut session, &target, false),
        "E_SAVE_FAILED",
        "cannot keep the unknown file",
    );
    assert!(!target.exists());
}

#[test]
fn a_top_level_name_that_differs_from_norads_only_in_case_is_refused() {
    let scratch = TempDir::new("case-top");
    let input = scratch.join("in.ufo");
    copy_dir(&min_ufo(), &input);
    std::fs::rename(input.join("fontinfo.plist"), input.join("FontInfo.plist")).unwrap();
    assert_code(load_ufo(&input), "E_INVALID_FIELD", "only in case");
}

#[test]
fn a_glif_name_must_match_its_file_exactly_and_once() {
    let scratch = TempDir::new("alias");
    for (from, to) in [
        ("<string>A_.glif</string>", "<string>a_.glif</string>"),
        ("<string>A_.glif</string>", "<string>A_.glif.</string>"),
        ("<string>A_acute.glif</string>", "<string>A_.glif</string>"),
    ] {
        let input = scratch.join(&format!("in-{}.ufo", to.len() + from.len()));
        copy_dir(&min_ufo(), &input);
        let contents = input.join("glyphs/contents.plist");
        let text = std::fs::read_to_string(&contents).unwrap();
        std::fs::write(&contents, text.replace(from, to)).unwrap();
        let error = load_ufo(&input).unwrap_err();
        assert!(
            ["E_INVALID_FIELD", "E_PATH_OUTSIDE_PROJECT"].contains(&error.code()),
            "{to}: {error}"
        );
    }
}

#[test]
fn a_non_png_file_in_images_is_refused_naming_it() {
    let scratch = TempDir::new("image");
    let input = scratch.join("in.ufo");
    copy_dir(&min_ufo(), &input);
    std::fs::create_dir(input.join("images")).unwrap();
    std::fs::write(input.join("images/Thumbs.db"), b"not a png").unwrap();
    assert_code(load_ufo(&input), "E_INVALID_FIELD", "images/Thumbs.db");
}

#[test]
fn a_ufo_folder_that_is_a_link_is_refused() {
    let scratch = TempDir::new("root-link");
    let real = scratch.join("real.ufo");
    copy_dir(&min_ufo(), &real);
    let link = scratch.join("link.ufo");
    if !link_dir(&real, &link) {
        eprintln!("skipped: this OS refused to create a directory link");
        return;
    }
    assert_code(load_ufo(&link), "E_PATH_OUTSIDE_PROJECT", "is a link");
    let (font, mut session) = load_ufo(&real).unwrap();
    assert_code(
        save_ufo(&font, &mut session, &link, false),
        "E_SAVE_FAILED",
        "is a link",
    );
    assert!(real.join("metainfo.plist").exists());
}

#[test]
fn swap_siblings_that_are_links_are_never_followed() {
    let scratch = TempDir::new("sibling-link");
    let outside = scratch.join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("keep.txt"), b"keep").unwrap();
    let target = scratch.join("font.ufo");
    copy_dir(&min_ufo(), &target);
    if !link_dir(&outside, &scratch.join("font.ufo.tf-tmp")) {
        eprintln!("skipped: this OS refused to create a directory link");
        return;
    }
    // Neither a load nor a full save uses a name someone could have prepared.
    let (font, mut session) = load_ufo(&target).unwrap();
    save_ufo(
        &common::needs_full_save(&font),
        &mut session,
        &target,
        false,
    )
    .unwrap();
    assert_eq!(std::fs::read(outside.join("keep.txt")).unwrap(), b"keep");
    // A full save refuses rather than move the original to a link.
    assert!(link_dir(&outside, &scratch.join("font.ufo.tf-old")));
    assert_code(
        save_ufo(&font, &mut session, &target, false),
        "E_SAVE_FAILED",
        "is a link",
    );
    assert_eq!(std::fs::read(outside.join("keep.txt")).unwrap(), b"keep");
}
