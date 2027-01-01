//! Designspace projects (M1 Step 10): a generated two-UFO project with a sparse layer master,
//! G1 on it, the designspace file kept byte for byte, edits reaching the right UFO, path
//! escapes refused before anything opens, and the `discrete-axis` fixture of `tf-compile`.

// A test binary: helpers outside `#[test]` functions unwrap too (clippy.toml covers tests only).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::rich::assert_code;
use common::{TempDir, check_g1_designspace, copy_dir, files, link_dir, min_ufo};
use tf_io::{load_designspace, load_ufo, save_designspace, write_scratch};
use tf_model::{LayerId, SourceId, SubsetValue};

/// Bold first, so the default (Light, at the mapped default 80) is not the first UFO. The
/// comment, the copy and mute flags and the instance `<info/>` are what norad would drop.
const DESIGNSPACE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!-- Written by a test: norad drops this comment, the flags and the info element. -->
<designspace format="5.0">
  <axes>
    <axis tag="wght" name="Weight" minimum="100" maximum="900" default="400">
      <map input="100" output="10"/>
      <map input="400" output="80"/>
      <map input="900" output="200"/>
    </axis>
  </axes>
  <rules>
    <rule name="heavy">
      <conditionset>
        <condition name="Weight" minimum="150" maximum="200"/>
      </conditionset>
      <sub name="A" with="O"/>
    </rule>
  </rules>
  <sources>
    <source filename="masters/Bold.ufo" name="Bold">
      <glyph name="O" mute="1"/>
      <location>
        <dimension name="Weight" xvalue="200"/>
      </location>
    </source>
    <source filename="masters/Light.ufo" name="Light">
      <lib copy="1"/>
      <location>
        <dimension name="Weight" xvalue="80"/>
      </location>
    </source>
    <source filename="masters/Light.ufo" name="Light support" layer="support">
      <location>
        <dimension name="Weight" xvalue="140"/>
      </location>
    </source>
  </sources>
  <instances>
    <instance familyname="Test" stylename="Medium" name="Medium">
      <location>
        <dimension name="Weight" xvalue="120"/>
      </location>
      <info/>
    </instance>
  </instances>
  <lib>
    <dict>
      <key>com.example.note</key>
      <string>kept</string>
    </dict>
  </lib>
</designspace>
"#;

/// Writes the project into `dir`: `masters/Light.ufo` (with a sparse `support` layer),
/// `masters/Bold.ufo` (a wider `A`) and `Test.designspace` with `text`.
fn project(dir: &Path, text: &str) -> PathBuf {
    let masters = dir.join("masters");
    for name in ["Light.ufo", "Bold.ufo"] {
        copy_dir(&min_ufo(), &masters.join(name));
    }
    let bold_path = masters.join("Bold.ufo");
    let mut bold = norad::Font::load(&bold_path).unwrap();
    bold.get_glyph_mut("A").unwrap().width = 900.0;
    bold.save(&bold_path).unwrap();
    let light_path = masters.join("Light.ufo");
    let mut light = norad::Font::load(&light_path).unwrap();
    let a = light.get_glyph("A").unwrap().clone();
    light.layers.new_layer("support").unwrap().insert_glyph(a);
    light.save(&light_path).unwrap();
    let path = dir.join("Test.designspace");
    std::fs::write(&path, text).unwrap();
    path
}

#[test]
fn a_project_loads_as_one_font_with_a_source_per_ufo() {
    let dir = TempDir::new("ds-load");
    let path = project(dir.path(), DESIGNSPACE);
    let (font, session) = load_designspace(&path).unwrap();

    // Two UFOs, three masters; Light is the default although Bold comes first.
    assert_eq!(font.sources().count(), 2);
    assert_eq!(font.default_source(), SourceId(1));
    assert_eq!(session.ufo(SourceId(0)).unwrap().0, "masters/Bold.ufo");
    assert_eq!(session.ufo(SourceId(1)).unwrap().0, "masters/Light.ufo");
    let bold = font.source(SourceId(0)).unwrap();
    let light = font.source(SourceId(1)).unwrap();
    let bold_layers: Vec<LayerId> = bold.layers.iter().map(|l| l.id).collect();
    let light_layers: Vec<LayerId> = light.layers.iter().map(|l| l.id).collect();
    assert_eq!(bold_layers, [LayerId(0)]);
    assert_eq!(light_layers, [LayerId(1), LayerId(2)]);
    assert_eq!(font.default_layer(), LayerId(1));

    let designspace = font.designspace().unwrap();
    let masters: Vec<(SourceId, Option<LayerId>)> = designspace
        .masters
        .iter()
        .map(|m| (m.source, m.layer))
        .collect();
    assert_eq!(
        masters,
        [
            (SourceId(0), None),
            (SourceId(1), None),
            (SourceId(1), Some(LayerId(2)))
        ]
    );
    assert_eq!(
        designspace.rules.rules[0].substitutions[0].with.as_str(),
        "O"
    );
    assert_eq!(
        designspace.instances[0].stylename.as_deref(),
        Some("Medium")
    );
    assert!(designspace.lib.contains_key("com.example.note"));

    // One glyph per name across sources: `A` has a layer in every layer that holds it.
    let a = font.glyph(font.glyphs().id_of("A").unwrap()).unwrap();
    let layers: Vec<LayerId> = a.layers.keys().copied().collect();
    assert_eq!(layers, [LayerId(0), LayerId(1), LayerId(2)]);
    assert_eq!(a.layers[&LayerId(0)].width, 900.0);
    let o = font.glyph(font.glyphs().id_of("O").unwrap()).unwrap();
    assert_eq!(o.layers.len(), 2);
}

#[test]
fn a_project_passes_g1_and_keeps_its_designspace_bytes() {
    let dir = TempDir::new("ds-g1");
    let path = project(&dir.join("in"), DESIGNSPACE);
    let losses = check_g1_designspace(&path, &dir.join("out"));
    // min.ufo is a UFO 3 that norad writes back as it reads it, apart from the creator.
    assert!(
        losses.iter().all(|l| l.contains("metainfo.plist: creator")),
        "{losses:?}"
    );
}

#[test]
fn an_edit_reaches_only_its_ufo_and_the_designspace_file_is_left_alone() {
    let dir = TempDir::new("ds-edit");
    let path = project(dir.path(), DESIGNSPACE);
    let (mut font, mut session) = load_designspace(&path).unwrap();
    // Save in place first, so later saves start from tf-io's own bytes.
    save_designspace(&font, &mut session, &path, false).unwrap();
    let before = files(dir.path());

    let id = font.glyphs().id_of("A").unwrap();
    let mut glyph = (**font.glyph(id).unwrap()).clone();
    Arc::make_mut(glyph.layers.get_mut(&LayerId(0)).unwrap()).width = 950.0;
    font.replace_glyph(id, Arc::new(glyph)).unwrap();
    save_designspace(&font, &mut session, &path, false).unwrap();

    let after = files(dir.path());
    let changed: Vec<&String> = before
        .keys()
        .filter(|k| before.get(*k) != after.get(*k))
        .collect();
    assert_eq!(changed, ["masters/Bold.ufo/glyphs/A_.glif"]);
    assert_eq!(after["Test.designspace"], DESIGNSPACE.as_bytes());
}

#[test]
fn a_changed_designspace_is_written_by_norad_and_a_changed_source_set_is_refused() {
    let dir = TempDir::new("ds-changed");
    let path = project(dir.path(), DESIGNSPACE);
    let (mut font, mut session) = load_designspace(&path).unwrap();
    let mut designspace = (**font.designspace().unwrap()).clone();
    designspace.instances[0].stylename = Some("Semibold".into());
    font.set_designspace(Some(designspace)).unwrap();
    save_designspace(&font, &mut session, &path, false).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains(r#"stylename="Semibold""#), "{text}");
    // norad's writer: the comment and the mute are gone, the sparse layer name is kept.
    assert!(!text.contains("<!--") && !text.contains("mute"), "{text}");
    assert!(text.contains(r#"layer="support""#), "{text}");
    let (again, _) = load_designspace(&path).unwrap();
    assert_eq!(again.designspace(), font.designspace());

    let mut no_designspace = font.clone();
    no_designspace.set_designspace(None).unwrap();
    assert_code(
        save_designspace(&no_designspace, &mut session, &path, false),
        "E_SAVE_FAILED",
        "no designspace",
    );
    let (mut single, _) = tf_io::load_ufo(&min_ufo()).unwrap();
    single
        .set_designspace(Some(tf_model::Designspace::default()))
        .unwrap();
    assert_code(
        save_designspace(&single, &mut session, &path, false),
        "E_SAVE_FAILED",
        "sources changed",
    );
}

/// A designspace 5 file with every element norad 0.19 reads beyond [`DESIGNSPACE`]'s, and a
/// number that 32 bits would change.
const LABELLED: &str = r#"<?xml version='1.0' encoding='UTF-8'?>
<designspace format="5.0">
  <axes elidedfallbackname="Book">
    <axis tag="wght" name="Weight" minimum="100" maximum="900" default="400">
      <labelname xml:lang="de">Strichstärke</labelname>
      <labels ordering="1">
        <label uservalue="400" userminimum="350" usermaximum="450" name="Regular" elidable="true" linkeduservalue="700"/>
        <label uservalue="700" name="Bold" oldersibling="true">
          <labelname xml:lang="fr">Gras</labelname>
        </label>
      </labels>
      <map input="100" output="10"/>
      <map input="400" output="80"/>
      <map input="900" output="200.1"/>
    </axis>
  </axes>
  <labels>
    <label name="Poster" elidable="true" oldersibling="true">
      <labelname xml:lang="fr">Affiche</labelname>
      <location>
        <dimension name="Weight" uservalue="850"/>
      </location>
    </label>
  </labels>
  <sources>
    <source filename="masters/Light.ufo" name="Light">
      <familyname xml:lang="ja">テスト</familyname>
      <location>
        <dimension name="Weight" xvalue="80"/>
      </location>
    </source>
    <source filename="masters/Bold.ufo" name="Bold">
      <location>
        <dimension name="Weight" xvalue="200.1"/>
      </location>
    </source>
  </sources>
  <variable-fonts>
    <variable-font name="TestVF" filename="Test[wght].ttf">
      <axis-subsets>
        <axis-subset name="Weight" userminimum="100" userdefault="400" usermaximum="700"/>
      </axis-subsets>
      <lib>
        <dict>
          <key>com.example.subset</key>
          <true/>
        </dict>
      </lib>
    </variable-font>
    <variable-font name="TestBlack">
      <axis-subsets>
        <axis-subset name="Weight" uservalue="900"/>
      </axis-subsets>
    </variable-font>
  </variable-fonts>
  <instances>
    <instance name="Poster" location="Poster">
      <stylename xml:lang="de">Plakat</stylename>
      <familyname xml:lang="de">Prüfung</familyname>
      <stylemapstylename xml:lang="de">Normal</stylemapstylename>
      <stylemapfamilyname xml:lang="de">Prüfung Plakat</stylemapfamilyname>
    </instance>
  </instances>
</designspace>
"#;

/// Replaces a zipped UFO by its folder.
fn unzip(path: &Path) {
    let bytes = std::fs::read(path).unwrap();
    std::fs::remove_file(path).unwrap();
    let out = path.with_extension("out");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    zip.extract(&out).unwrap();
    std::fs::rename(out.join("font.ufo"), path).unwrap();
}

#[test]
fn a_scratch_project_holds_the_same_font() {
    let dir = TempDir::new("ds-scratch");
    let (mut font, _) = load_designspace(&project(dir.path(), DESIGNSPACE)).unwrap();
    let folder = dir.join("scratch");
    std::fs::create_dir(&folder).unwrap();

    let path = write_scratch(&font, &folder).unwrap();

    assert_eq!(path, folder.join("font.designspace"));
    unzip(&folder.join("0.ufoz"));
    unzip(&folder.join("1.ufoz"));
    let mut designspace = (**font.designspace().unwrap()).clone();
    for master in &mut designspace.masters {
        master.filename = format!("{}.ufoz", master.source.0);
    }
    font.set_designspace(Some(designspace)).unwrap();
    assert_eq!(load_designspace(&path).unwrap().0, font);

    font.set_designspace(None).unwrap();
    let folder = dir.join("single");
    std::fs::create_dir(&folder).unwrap();
    let path = write_scratch(&font, &folder).unwrap();
    assert_eq!(path, folder.join("font.ufoz"));
    unzip(&path);
    let light = dir.join("masters/Light.ufo");
    assert_eq!(load_ufo(&path).unwrap().0, load_ufo(&light).unwrap().0);
}

#[test]
fn a_changed_designspace_keeps_its_designspace_5_data() {
    let dir = TempDir::new("ds-five");
    let path = project(dir.path(), LABELLED);
    let (mut font, mut session) = load_designspace(&path).unwrap();
    let mut designspace = (**font.designspace().unwrap()).clone();

    let axis = &designspace.axes[0];
    assert_eq!(designspace.elided_fallback_name.as_deref(), Some("Book"));
    assert_eq!(axis.map.as_ref().unwrap()[2].output, 200.1);
    assert_eq!(axis.axis_ordering, Some(1));
    assert_eq!(axis.axis_labels[0].user_minimum, Some(350.0));
    assert_eq!(axis.axis_labels[0].user_maximum, Some(450.0));
    assert_eq!(axis.axis_labels[0].linked_user_value, Some(700.0));
    assert!(axis.axis_labels[0].elidable && axis.axis_labels[1].older_sibling);
    assert_eq!(axis.axis_labels[1].label_names[0].string, "Gras");
    let label = &designspace.location_labels[0];
    assert!(label.elidable && label.older_sibling);
    assert_eq!(label.location[0].uservalue, Some(850.0));
    let localised = &designspace.masters[0].localised_family_names;
    assert_eq!(localised[0].language, "ja");
    let subsets: Vec<SubsetValue> = designspace
        .variable_fonts
        .iter()
        .map(|font| font.axis_subsets[0].value)
        .collect();
    let range = SubsetValue::Range {
        minimum: Some(100.0),
        default: Some(400.0),
        maximum: Some(700.0),
    };
    assert_eq!(subsets, [range, SubsetValue::Discrete(900.0)]);
    let instance = &designspace.instances[0];
    assert_eq!(instance.location_label.as_deref(), Some("Poster"));

    designspace.masters[0].stylename = Some("Light".into());
    font.set_designspace(Some(designspace)).unwrap();
    save_designspace(&font, &mut session, &path, false).unwrap();

    // Nothing but the style name is new, in the model and in the elements of the file.
    let (again, _) = load_designspace(&path).unwrap();
    assert_eq!(again.designspace(), font.designspace());
    let words = |text: &str| -> Vec<String> {
        let mut words: Vec<String> = text
            .split(['<', '>', ' ', '\n', '/'])
            .filter(|word| !word.is_empty())
            .map(str::to_owned)
            .collect();
        words.sort();
        words
    };
    let mut expected = words(LABELLED);
    expected.push(r#"stylename="Light""#.into());
    expected.sort();
    assert_eq!(words(&std::fs::read_to_string(&path).unwrap()), expected);
}

#[test]
fn save_as_writes_the_whole_project_to_a_new_folder() {
    let dir = TempDir::new("ds-save-as");
    let path = project(&dir.join("in"), DESIGNSPACE);
    let (font, mut session) = load_designspace(&path).unwrap();
    let target = dir.join("elsewhere").join("Copy.designspace");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    save_designspace(&font, &mut session, &target, false).unwrap();
    let (copy, _) = load_designspace(&target).unwrap();
    assert_eq!(copy, font);
}

fn with_filename(filename: &str) -> String {
    DESIGNSPACE.replace("masters/Bold.ufo", filename)
}

#[test]
fn source_paths_that_leave_the_project_are_refused_before_anything_opens() {
    let dir = TempDir::new("ds-escape");
    let path = project(dir.path(), DESIGNSPACE);
    for filename in [
        "../Bold.ufo",
        "masters/../../Bold.ufo",
        "/tmp/Bold.ufo",
        "C:/Bold.ufo",
        "C:Bold.ufo",
        r"\\server\share\Bold.ufo",
        r"masters\Bold.ufo",
        "masters/NUL",
        "",
    ] {
        std::fs::write(&path, with_filename(filename)).unwrap();
        assert_code(
            load_designspace(&path),
            "E_PATH_OUTSIDE_PROJECT",
            "source filename",
        );
    }

    // A folder link inside the project could point anywhere.
    let outside = TempDir::new("ds-escape-target");
    copy_dir(&min_ufo(), &outside.join("Bold.ufo"));
    if link_dir(outside.path(), &dir.join("linked")) {
        std::fs::write(&path, with_filename("linked/Bold.ufo")).unwrap();
        assert_code(load_designspace(&path), "E_PATH_OUTSIDE_PROJECT", "link");
    }
}

#[test]
fn broken_projects_are_refused_with_their_code() {
    let dir = TempDir::new("ds-broken");
    let path = project(dir.path(), DESIGNSPACE);

    std::fs::write(&path, with_filename("masters/Missing.ufo")).unwrap();
    assert_code(load_designspace(&path), "E_IO", "Missing.ufo");

    std::fs::write(
        &path,
        DESIGNSPACE.replace(r#"layer="support""#, r#"layer="nope""#),
    )
    .unwrap();
    assert_code(load_designspace(&path), "E_INVALID_FIELD", "nope");

    for value in ["nan", "inf"] {
        let to = format!("xvalue=\"{value}\"");
        std::fs::write(&path, DESIGNSPACE.replace("xvalue=\"200\"", &to)).unwrap();
        let finite = "must be a finite number";
        assert_code(load_designspace(&path), "E_INVALID_FIELD", finite);
    }

    std::fs::write(&path, "<designspace format=\"5.0\"/>").unwrap();
    assert_code(load_designspace(&path), "E_UFO_MALFORMED", "no sources");

    std::fs::write(&path, "not xml").unwrap();
    assert_code(load_designspace(&path), "E_UFO_MALFORMED", "");

    assert_code(
        load_designspace(&dir.join("missing.designspace")),
        "E_IO",
        "missing.designspace",
    );
}

#[test]
fn two_spellings_are_one_ufo_where_the_file_system_says_so() {
    let dir = TempDir::new("ds-case");
    let path = project(
        dir.path(),
        &DESIGNSPACE.replace(
            r#"filename="masters/Light.ufo" name="Light support""#,
            r#"filename="masters/light.UFO" name="Light support""#,
        ),
    );
    let result = load_designspace(&path);
    if cfg!(any(windows, target_os = "macos")) {
        let (font, mut session) = result.unwrap();
        assert_eq!(font.sources().count(), 2);
        // Both spellings are still the UFO they were loaded from.
        save_designspace(&font, &mut session, &path, false).unwrap();
    } else {
        // `light.UFO` is another name, and no such folder exists.
        assert_code(result, "E_IO", "light.UFO");
    }
}

#[test]
fn the_discrete_axis_fixture_loads_and_round_trips() {
    let dir = TempDir::new("ds-discrete");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tf-compile/tests/data/discrete-axis.designspace");
    let text = std::fs::read_to_string(fixture)
        .unwrap()
        .replace("../../../../tests/fixtures/min.ufo", "min.ufo");
    copy_dir(&min_ufo(), &dir.join("in/min.ufo"));
    let path = dir.join("in/discrete-axis.designspace");
    std::fs::write(&path, &text).unwrap();
    let (font, _) = load_designspace(&path).unwrap();
    let axis = &font.designspace().unwrap().axes[0];
    assert_eq!(axis.values.as_deref(), Some(&[0.0, 1.0][..]));
    assert_eq!(axis.minimum, None);
    let losses = check_g1_designspace(&path, &dir.join("out"));
    // min.ufo as committed: `.glif` comments outside `<glyph>` and the creator (Step 9).
    assert!(
        losses
            .iter()
            .all(|l| l.contains("metainfo.plist: creator") || l.contains("XML comments")),
        "{losses:?}"
    );
}

#[test]
fn review_cases_are_refused_on_save_and_load() {
    let dir = TempDir::new("ds-review");
    let path = project(&dir.join("in"), DESIGNSPACE);
    let (font, mut session) = load_designspace(&path).unwrap();

    // A master may not point at another UFO than the one it was loaded from.
    let mut moved = (**font.designspace().unwrap()).clone();
    moved.masters[0].filename = "../Bold.ufo".into();
    let mut moved_font = font.clone();
    moved_font.set_designspace(Some(moved)).unwrap();
    assert_code(
        save_designspace(&moved_font, &mut session, &path, false),
        "E_SAVE_FAILED",
        "cannot move a UFO",
    );

    // A save-as target with a planted folder link is not written through.
    let outside = TempDir::new("ds-review-outside");
    let target = dir.join("out").join("Test.designspace");
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    if link_dir(outside.path(), &dir.join("out").join("masters")) {
        assert_code(
            save_designspace(&font, &mut session, &target, false),
            "E_PATH_OUTSIDE_PROJECT",
            "link",
        );
        assert!(std::fs::read_dir(outside.path()).unwrap().next().is_none());
    }

    // Too many sources.
    let source = r#"<source filename="masters/Light.ufo"><location><dimension name="Weight" xvalue="80"/></location></source>"#;
    let many = format!(
        "<designspace format=\"5.0\"><sources>{}</sources></designspace>",
        source.repeat(usize::try_from(tf_io::MAX_SOURCES).unwrap() + 1)
    );
    std::fs::write(&path, many).unwrap();
    assert_code(load_designspace(&path), "E_LIMIT_EXCEEDED", "sources");
}
