//! Whatever text and numbers a client sends, the saved UFO is a file that other programs can
//! read: the commands either refuse a value or write it so that it comes back unchanged.
//! Run on real files, through `tf-io`'s repository.

// A test binary: helpers outside `#[test]` functions unwrap too (clippy.toml covers tests only).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use proptest::prelude::*;
use tf_commands::Command;
use tf_commands::command::{
    DocFormat, DocNew, DocSaveAs, DocTemplate, FeaturesSetCode, FontSetInfo, GlyphAddAnchor,
    GlyphAddComponent, GlyphCreate, GlyphId, GlyphRename, InfoField, InfoValue, KerningPair,
    KerningSetGroup, KerningSetPairs, KerningSide, LayerId, Transform,
};
use tf_commands::registry::{FONT_INFO_KEYS, InfoValueType};
use tf_engine::{Engine, ExecCtx, MemoryJournal, Origin};
use tf_io::Repository;
use tf_ports::FontRepository;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("tf-saved-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Any text, with the characters that XML cannot hold or treats specially far more often
/// than by chance.
fn text() -> impl Strategy<Value = String> {
    let special = prop::sample::select(vec![
        '\0',
        '\u{1}',
        '\u{b}',
        '\u{1f}',
        '\t',
        '\n',
        '\r',
        '\u{7f}',
        '\u{85}',
        '\u{2028}',
        '\u{fffe}',
        '\u{ffff}',
        '\u{10ffff}',
        '<',
        '>',
        '&',
        '"',
        '\'',
        ']',
        ' ',
    ]);
    let character =
        prop_oneof![1 => special, 9 => any::<char>(), 20 => prop::char::range('a', 'z')];
    prop::collection::vec(character, 0..8).prop_map(String::from_iter)
}

/// Any number except the subnormal ones, which norad saves as 0.
fn number() -> impl Strategy<Value = f64> {
    prop_oneof![
        prop::num::f64::NORMAL,
        -2000.0..2000.0,
        prop::sample::select(vec![
            0.0,
            -0.0,
            f64::NAN,
            f64::INFINITY,
            f64::MAX,
            f64::MIN_POSITIVE
        ]),
    ]
}

fn command() -> impl Strategy<Value = Command> {
    let keys: Vec<(&str, InfoValueType)> = FONT_INFO_KEYS.to_vec();
    let info = (prop::sample::select(keys), text(), number()).prop_map(|((key, ty), text, n)| {
        let value = match ty {
            InfoValueType::String => InfoValue::String(text),
            InfoValueType::NumberList => InfoValue::NumberList(vec![n, n]),
            _ => InfoValue::Number(n),
        };
        Command::FontSetInfo(FontSetInfo {
            source: None,
            fields: vec![InfoField {
                key: key.to_owned(),
                value: Some(value),
            }],
        })
    });
    // `.notdef` or `space`, the glyphs of a new document.
    let glyph = || (0u32..2).prop_map(GlyphId);
    prop_oneof![
        4 => info,
        2 => (text(), number()).prop_map(|(name, width)| Command::GlyphCreate(GlyphCreate {
            name,
            codepoints: Vec::new(),
            width,
        })),
        1 => (glyph(), text()).prop_map(|(id, name)| {
            Command::GlyphRename(GlyphRename { id, name })
        }),
        1 => (glyph(), text(), number(), number()).prop_map(|(id, name, x, y)| {
            Command::GlyphAddAnchor(GlyphAddAnchor { id, layer: LayerId(0), name, x, y })
        }),
        1 => [number(), number(), number()].prop_map(|[xx, yx, dx]| {
            let transform = Transform { xx, xy: 0.0, yx, yy: 1.0, dx, dy: 0.0 };
            let (id, base) = (GlyphId(1), ".notdef".to_owned());
            Command::GlyphAddComponent(GlyphAddComponent { id, layer: LayerId(0), base, transform })
        }),
        1 => (text(), text(), number()).prop_map(|(left, right, value)| {
            let pairs = vec![KerningPair { left, right, value }];
            Command::KerningSetPairs(KerningSetPairs { source: None, pairs })
        }),
        1 => (text(), prop::collection::vec(text(), 0..3)).prop_map(|(name, members)| {
            let (source, side) = (None, KerningSide::First);
            Command::KerningSetGroup(KerningSetGroup { source, side, name, members })
        }),
        1 => text().prop_map(|text| {
            Command::FeaturesSetCode(FeaturesSetCode { source: None, text })
        }),
    ]
}

/// The XML files under `folder`.
fn xml_files(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            xml_files(&path, found);
        } else if path
            .extension()
            .is_some_and(|e| e == "plist" || e == "glif")
        {
            found.push(path);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn every_accepted_value_is_saved_so_that_it_can_be_read(
        commands in prop::collection::vec(command(), 1..40),
        windows_line_ends in any::<bool>(),
    ) {
        // By chance alone, two special characters in this order are rare.
        let text = "# a\r\n\r\r\n".to_owned();
        let features = Command::FeaturesSetCode(FeaturesSetCode { source: None, text });
        let commands = commands.into_iter().chain(windows_line_ends.then_some(features));
        let commands: Vec<Command> = commands.collect();
        let dir = TempDir::new();
        let locks = Some(dir.0.join("locks"));
        let repository = Arc::new(Repository::new(dir.0.join("work"), locks, "0.1.0"));
        let engine = Engine::new().with_repository(Arc::clone(&repository) as _);
        let new = Command::DocNew(DocNew { template: DocTemplate::Blank });
        let doc = engine.create(&new, Box::new(MemoryJournal::new())).unwrap().handle;
        let ctx = ExecCtx::new(Origin::Cli, 0);
        for command in &commands {
            // Refused or not: the next check is about what was accepted.
            let _ = doc.execute(&ctx, command);
        }
        let ufo = dir.0.join("saved.ufo");
        let path = ufo.to_str().unwrap().to_owned();
        let save = Command::DocSaveAs(DocSaveAs {
            format: DocFormat::Ufo,
            path: path.clone(),
            overwrite: false,
        });
        if let Err(error) = doc.execute(&ctx, &save) {
            return Err(TestCaseError::fail(format!("cannot be saved: {error}")));
        }
        let mut files = Vec::new();
        xml_files(&ufo, &mut files);
        prop_assert!(files.len() >= 5);
        for file in files {
            let content = std::fs::read_to_string(&file).unwrap();
            prop_assert_eq!(tf_model::check_text(&content), Ok(()), "{}", file.display());
            for code in 0..0x20u8 {
                let references = [format!("&#{code};"), format!("&#x{code:x};")];
                let allowed = matches!(code, 9 | 10 | 13);
                prop_assert!(
                    allowed || !references.iter().any(|r| content.contains(r)),
                    "{} refers to U+{:04X}", file.display(), code
                );
            }
        }
        // Everything comes back, in every detail.
        let font = &doc.snapshot().font;
        if let Err(error) = repository.resume(&path, font) {
            return Err(TestCaseError::fail(format!("comes back changed: {error}")));
        }
        prop_assert!(font.warnings().is_empty(), "{:?}", font.warnings());
    }
}
