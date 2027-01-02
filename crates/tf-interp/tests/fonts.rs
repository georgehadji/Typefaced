//! Whole instances as static fonts: kerning, font info, names and designspace rules.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use tf_interp::{InterpError, instance};
use tf_model::{
    AxisMapping, Condition, ConditionSet, Dimension, Font, GlyphLayer, Instance, LayerId, LibValue,
    LocationLabel, Name, Rule, Source, SourceId, SourceLayer, Substitution, keys,
};

mod common;
use common::{at, edit_designspace, font, glyph, name};

fn edit_source(font: &mut Font, id: u32, edit: impl FnOnce(&mut Source)) {
    let mut source = (**font.source(SourceId(id)).unwrap()).clone();
    edit(&mut source);
    font.replace_source(SourceId(id), Arc::new(source)).unwrap();
}

fn place(values: &[f64]) -> Instance {
    Instance {
        location: at(values),
        ..Instance::default()
    }
}

fn only_source(font: &Font) -> &Source {
    assert_eq!(font.sources().count(), 1);
    font.source(font.default_source()).unwrap()
}

fn kern(source: &mut Source, pairs: &[(&str, &str, f64)]) {
    for (left, right, value) in pairs {
        source.kerning.insert((name(left), name(right)), *value);
    }
}

fn group(source: &mut Source, group: &str, glyphs: &[&str]) {
    let glyphs = glyphs.iter().map(|g| name(g)).collect();
    source.groups.insert(name(group), glyphs);
}

#[test]
fn an_instance_is_a_static_font_with_the_default_masters_data() {
    let mut font = font(
        &[&[100.0], &[0.0]],
        &[
            ("only bold", vec![Some(glyph(1.0)), None]),
            ("A", vec![Some(glyph(100.0)), Some(glyph(0.0))]),
        ],
    );
    edit_source(&mut font, 0, |bold| bold.features = "# bold".into());
    edit_source(&mut font, 1, |regular| {
        regular.features = "# regular".into();
        let background = SourceLayer::new(LayerId(7), name("background"));
        regular.layers.push(background);
    });
    let skip = LibValue::Array(vec![LibValue::String("A".into())]);
    edit_designspace(&mut font, |d| {
        d.lib.insert("public.skipExportGlyphs".into(), skip.clone());
    });
    let made = instance(&font, &place(&[25.0])).unwrap();
    assert!(made.designspace().is_none());
    let source = only_source(&made);
    assert_eq!(&*source.features, "# regular");
    assert_eq!(source.layers.len(), 1);
    assert_eq!(source.lib["public.skipExportGlyphs"], skip);
    let glyphs: Vec<_> = made.glyphs().iter().collect();
    assert_eq!(glyphs.len(), 1);
    assert_eq!(glyphs[0].1.name.as_str(), "A");
    assert_eq!(*glyphs[0].1.layers[&made.default_layer()], glyph(25.0));
}

#[test]
fn a_master_is_a_static_font_with_its_own_data_and_glyphs() {
    let mut font = font(
        &[&[0.0], &[100.0]],
        &[
            ("only regular", vec![Some(glyph(1.0)), None]),
            ("A", vec![Some(glyph(0.0)), Some(glyph(100.0))]),
        ],
    );
    edit_source(&mut font, 1, |bold| {
        bold.features = "# bold".into();
        let background = SourceLayer::new(LayerId(7), name("background"));
        bold.layers.push(background);
    });
    let skip = LibValue::Array(vec![LibValue::String("A".into())]);
    edit_designspace(&mut font, |d| {
        d.lib.insert("public.skipExportGlyphs".into(), skip.clone());
    });
    let made = tf_interp::master(&font, SourceId(1)).unwrap();
    assert!(made.designspace().is_none());
    let source = only_source(&made);
    assert_eq!(&*source.features, "# bold");
    assert_eq!(source.layers.len(), 1);
    assert_eq!(source.lib["public.skipExportGlyphs"], skip);
    let glyphs: Vec<_> = made.glyphs().iter().collect();
    assert_eq!(glyphs.len(), 1);
    assert_eq!(*glyphs[0].1.layers[&made.default_layer()], glyph(100.0));

    assert!(tf_interp::master(&font, SourceId(9)).is_err());
}

#[test]
fn kerning_interpolates_over_every_pair_of_every_master() {
    let mut font = font(&[&[0.0], &[100.0]], &[]);
    edit_source(&mut font, 0, |regular| {
        group(regular, "public.kern1.A", &["A", "Aacute"]);
        group(regular, "public.kern2.V", &["V", "W"]);
        kern(
            regular,
            &[
                ("public.kern1.A", "public.kern2.V", -40.0),
                ("A", "public.kern2.V", -60.0),
                ("public.kern1.A", "W", -20.0),
                ("x", "y", 8.0),
            ],
        );
    });
    edit_source(&mut font, 1, |bold| {
        kern(
            bold,
            &[
                ("public.kern1.A", "public.kern2.V", -80.0),
                ("A", "V", -100.0),
                ("Aacute", "W", 0.0),
                ("Aacute", "V", 0.0),
                ("only", "bold", 10.0),
            ],
        );
    });
    let made = instance(&font, &place(&[50.0])).unwrap();
    let found: Vec<(&str, &str, f64)> = only_source(&made)
        .kerning
        .iter()
        .map(|((left, right), value)| (&**left, &**right, *value))
        .collect();
    assert_eq!(
        found,
        [
            // The regular has A with the group of V: (-60 - 100) / 2.
            ("A", "V", -80.0),
            // The bold has only the two groups: (-60 - 80) / 2.
            ("A", "public.kern2.V", -70.0),
            // The regular has the two groups, and the group of Aacute with W.
            ("Aacute", "V", -20.0),
            ("Aacute", "W", -10.0),
            // A pair that a master does not kern at all counts as 0 there.
            ("only", "bold", 5.0),
            ("public.kern1.A", "W", -50.0),
            ("public.kern1.A", "public.kern2.V", -60.0),
            ("x", "y", 4.0),
        ]
    );
}

#[test]
fn a_sparse_layer_has_no_kerning_or_font_info_of_its_own() {
    let mut font = font(&[&[0.0], &[100.0]], &[]);
    edit_source(&mut font, 0, |regular| {
        let middle = SourceLayer::new(LayerId(9), name("middle"));
        regular.layers.push(middle);
    });
    for (id, value) in [(0, 0.0), (1, 100.0)] {
        edit_source(&mut font, id, |source| {
            kern(source, &[("A", "V", value)]);
            let info = Arc::make_mut(&mut source.font_info);
            info.fields
                .insert(keys::X_HEIGHT.into(), LibValue::Real(value));
        });
    }
    edit_designspace(&mut font, |d| {
        let mut middle = d.masters[0].clone();
        middle.layer = Some(LayerId(9));
        middle.location = at(&[50.0]);
        d.masters.push(middle);
    });
    let made = instance(&font, &place(&[50.0])).unwrap();
    let source = only_source(&made);
    assert_eq!(source.kerning[&(name("A"), name("V"))], 50.0);
    assert_eq!(source.font_info.x_height(), Some(50.0));
}

#[test]
fn metrics_interpolate_and_names_come_from_the_instance() {
    let mut font = font(&[&[0.0], &[100.0]], &[]);
    let text = |s: &str| LibValue::String(s.into());
    edit_source(&mut font, 0, |regular| {
        let fields = &mut Arc::make_mut(&mut regular.font_info).fields;
        for (key, value) in [
            (keys::FAMILY_NAME, text("Test")),
            (keys::STYLE_NAME, text("Regular")),
            ("postscriptFontName", text("Test-Regular")),
            ("openTypeNamePreferredSubfamilyName", text("Regular")),
            ("copyright", text("Someone")),
            (keys::ASCENDER, LibValue::Integer(700)),
            (keys::DESCENDER, LibValue::Integer(-201)),
            (keys::CAP_HEIGHT, LibValue::Integer(650)),
            (keys::ITALIC_ANGLE, LibValue::Real(-10.0)),
            ("versionMajor", LibValue::Integer(1)),
        ] {
            fields.insert(key.into(), value);
        }
    });
    edit_source(&mut font, 1, |bold| {
        let fields = &mut Arc::make_mut(&mut bold.font_info).fields;
        for (key, value) in [
            (keys::ASCENDER, LibValue::Integer(721)),
            (keys::DESCENDER, LibValue::Integer(-240)),
            (keys::X_HEIGHT, LibValue::Integer(500)),
            (keys::ITALIC_ANGLE, LibValue::Real(-11.0)),
            ("versionMajor", LibValue::Integer(9)),
        ] {
            fields.insert(key.into(), value);
        }
    });
    let wanted = Instance {
        stylename: Some("Semi Bold".into()),
        stylemapfamilyname: Some("Test Semi Bold".into()),
        stylemapstylename: Some("Regular".into()),
        ..place(&[50.0])
    };
    let made = instance(&font, &wanted).unwrap();
    let fields = &only_source(&made).font_info.fields;
    let expected = [
        (keys::FAMILY_NAME, text("Test")),
        (keys::STYLE_NAME, text("Semi Bold")),
        ("copyright", text("Someone")),
        // 710.5 and -220.5: halves go up.
        (keys::ASCENDER, LibValue::Integer(711)),
        (keys::DESCENDER, LibValue::Integer(-220)),
        // Only the regular has it.
        (keys::CAP_HEIGHT, LibValue::Integer(650)),
        (keys::ITALIC_ANGLE, LibValue::Real(-10.5)),
        ("versionMajor", LibValue::Integer(1)),
        ("styleMapFamilyName", text("Test Semi Bold")),
        ("styleMapStyleName", text("regular")),
    ];
    for (key, value) in &expected {
        assert_eq!(fields.get(*key), Some(value), "{key}");
    }
    assert_eq!(fields.len(), expected.len(), "{fields:?}");
}

#[test]
fn weight_width_and_slant_axes_set_their_fields() {
    let mut font = font(&[&[0.0, 0.0]], &[]);
    edit_designspace(&mut font, |d| {
        let map = [(200.0, -100.0), (400.0, 0.0), (900.0, 100.0)];
        let map = map.map(|(input, output)| AxisMapping { input, output });
        d.axes[0].tag = "wght".into();
        d.axes[0].map = Some(map.to_vec());
        (d.axes[0].minimum, d.axes[0].default) = (Some(200.0), 400.0);
        d.axes[0].maximum = Some(900.0);
        d.axes[1].tag = "wdth".into();
        (d.axes[1].minimum, d.axes[1].default) = (Some(50.0), 100.0);
        d.axes[1].maximum = Some(200.0);
        d.masters[0].location = at(&[0.0, 100.0]);
    });
    let class = |font: &Font, values: &[f64]| {
        let made = instance(font, &place(values)).unwrap();
        let info = &only_source(&made).font_info;
        let class = |key| info.number(key).unwrap();
        (
            class("openTypeOS2WeightClass"),
            class("openTypeOS2WidthClass"),
        )
    };
    // Design 60 is user 400 + 0.6 * 500.
    assert_eq!(class(&font, &[60.0, 100.0]), (700.0, 5.0));
    assert_eq!(class(&font, &[-100.0, 75.0]), (200.0, 3.0));

    edit_designspace(&mut font, |d| {
        d.axes[1].tag = "slnt".into();
        (d.axes[1].minimum, d.axes[1].default) = (Some(-12.0), 0.0);
        d.axes[1].maximum = Some(0.0);
        d.masters[0].location = at(&[0.0]);
    });
    let made = instance(&font, &place(&[0.0, -6.0])).unwrap();
    assert_eq!(only_source(&made).font_info.italic_angle(), Some(-6.0));
}

#[test]
fn a_location_label_gives_the_location() {
    let mut font = font(
        &[&[0.0], &[100.0]],
        &[("A", vec![Some(glyph(0.0)), Some(glyph(100.0))])],
    );
    edit_designspace(&mut font, |d| {
        d.location_labels = vec![LocationLabel {
            name: "Medium".into(),
            location: vec![Dimension {
                name: "Weight".into(),
                uservalue: Some(20.0),
                ..Dimension::default()
            }],
            ..LocationLabel::default()
        }];
    });
    let labelled = |label: &str| Instance {
        location_label: Some(label.into()),
        ..Instance::default()
    };
    let made = instance(&font, &labelled("Medium")).unwrap();
    assert_eq!(layer(&made, "A").width, 20.0);
    assert_eq!(
        instance(&font, &labelled("Heavy")),
        Err(InterpError::UnknownLabel {
            label: "Heavy".into()
        })
    );
}

fn layer<'a>(font: &'a Font, glyph: &str) -> &'a GlyphLayer {
    let id = font.glyphs().id_of(glyph).unwrap();
    &font.glyph(id).unwrap().layers[&font.default_layer()]
}

fn rule(from: Option<f64>, to: Option<f64>, substitutions: &[(&str, &str)]) -> Rule {
    let sub = |(name, with): &(&str, &str)| Substitution {
        name: common::name(name),
        with: common::name(with),
    };
    Rule {
        name: None,
        condition_sets: vec![ConditionSet {
            conditions: vec![Condition {
                name: "Weight".into(),
                minimum: from,
                maximum: to,
            }],
        }],
        substitutions: substitutions.iter().map(sub).collect(),
    }
}

/// Glyphs `a`, `b`, `c` of widths 1, 2, 3, a composite of `a`, and two rules: from 50 up `a`
/// becomes `b`, and from 80 up `b` becomes `c`.
fn font_with_rules() -> Font {
    let drawing = |width: f64, base: &str, codepoint: Option<char>| {
        let mut layer = glyph(0.0);
        layer.width = width;
        layer.codepoints.extend(codepoint);
        layer.components[0].base = name(base);
        Some(layer)
    };
    let mut font = font(
        &[&[0.0]],
        &[
            ("a", vec![drawing(1.0, "base", Some('a'))]),
            ("b", vec![drawing(2.0, "base", None)]),
            ("c", vec![drawing(3.0, "base", None)]),
            ("aacute", vec![drawing(4.0, "a", None)]),
        ],
    );
    edit_source(&mut font, 0, |source| {
        group(source, "public.kern1.a", &["a", "aacute"]);
        kern(source, &[("a", "x", 1.0), ("x", "b", 2.0)]);
    });
    edit_designspace(&mut font, |d| {
        d.rules.rules = vec![
            rule(Some(50.0), None, &[("a", "b"), ("missing", "b")]),
            rule(Some(80.0), Some(100.0), &[("b", "c")]),
        ];
    });
    font
}

#[test]
fn a_rule_swaps_glyphs_only_where_its_conditions_hold() {
    let font = font_with_rules();
    let widths = |weight: f64| {
        let made = instance(&font, &place(&[weight])).unwrap();
        let base = layer(&made, "aacute").components[0].base.clone();
        let of = |glyph| layer(&made, glyph).width;
        (of("a"), of("b"), of("c"), base.as_str().to_owned())
    };
    assert_eq!(widths(49.0), (1.0, 2.0, 3.0, "a".into()));
    // The composite follows the drawing it refers to.
    assert_eq!(widths(50.0), (2.0, 1.0, 3.0, "b".into()));
    // Both rules hold: `a` goes through `b` to `c`, and `b` goes to `c` as well.
    assert_eq!(
        instance(&font, &place(&[80.0])),
        Err(InterpError::SharedSubstitute { glyph: "c".into() })
    );
}

#[test]
fn swapped_glyphs_keep_their_code_points_and_take_their_kerning() {
    let made = instance(&font_with_rules(), &place(&[50.0])).unwrap();
    assert_eq!(layer(&made, "a").codepoints[..], ['a']);
    assert!(layer(&made, "b").codepoints.is_empty());
    let source = only_source(&made);
    let group = &source.groups[&name("public.kern1.a")];
    assert_eq!(group[..], [name("b"), name("aacute")]);
    let pairs: Vec<(&Name, &Name)> = source.kerning.keys().map(|(a, b)| (a, b)).collect();
    assert_eq!(pairs, [(&name("b"), &name("x")), (&name("x"), &name("a"))]);
}

#[test]
fn a_chain_of_substitutes_moves_every_drawing_once() {
    let mut font = font_with_rules();
    edit_designspace(&mut font, |d| {
        d.rules.rules = vec![rule(None, None, &[("a", "b"), ("b", "c")])];
    });
    let made = instance(&font, &place(&[0.0])).unwrap();
    let widths = ["a", "b", "c"].map(|glyph| layer(&made, glyph).width);
    assert_eq!(widths, [2.0, 3.0, 1.0]);
    assert_eq!(layer(&made, "aacute").components[0].base.as_str(), "c");
}

#[test]
fn bad_rules_are_refused() {
    let mut font = font_with_rules();
    edit_designspace(&mut font, |d| {
        d.rules.rules = vec![rule(None, None, &[("a", "gone")])];
    });
    assert_eq!(
        instance(&font, &place(&[0.0])),
        Err(InterpError::MissingSubstitute {
            glyph: "gone".into()
        })
    );
    edit_designspace(&mut font, |d| {
        d.rules.rules[0].condition_sets[0].conditions[0].name = "Optical".into();
    });
    assert_eq!(
        instance(&font, &place(&[0.0])),
        Err(InterpError::UnknownAxis {
            axis: "Optical".into()
        })
    );
    font.set_designspace(None).unwrap();
    assert_eq!(
        instance(&font, &place(&[0.0])),
        Err(InterpError::NoDesignspace)
    );
}
