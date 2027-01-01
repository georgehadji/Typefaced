//! Files nested far deeper than any real font nests them: every load path refuses them with an
//! error, on a thread with a small stack, where a parser that recurses once per level would
//! overflow and stop the whole test program.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::{Path, PathBuf};

use common::rich::assert_code;
use common::{TempDir, copy_dir, min_ufo};
use tf_io::{IoError, MAX_XML_DEPTH, load_designspace, load_ufo};

/// The nesting of the crafted files. Each is about 3 MB, well under the file size limit.
const DEEP: usize = 200_000;
/// A quarter of what Rust gives a new thread.
const SMALL_STACK: usize = 512 << 10;

/// Runs `load` on a thread with [`SMALL_STACK`].
fn on_a_small_stack<T: Send + 'static>(load: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(SMALL_STACK)
        .spawn(load)
        .unwrap()
        .join()
        .unwrap()
}

/// `levels` arrays, one inside the other.
fn arrays(levels: usize) -> String {
    format!("{}{}", "<array>".repeat(levels), "</array>".repeat(levels))
}

fn plist(body: &str) -> String {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\">{body}</plist>\n")
}

/// `<dict>` with `body` under one key.
fn dict(body: &str) -> String {
    format!("<dict><key>com.example.deep</key>{body}</dict>")
}

/// A copy of `min.ufo` with `text` as its file `name`.
fn ufo_with(scratch: &TempDir, name: &str, text: &str) -> PathBuf {
    let ufo = scratch.join("in.ufo");
    copy_dir(&min_ufo(), &ufo);
    std::fs::write(ufo.join(name), text).unwrap();
    ufo
}

fn load(ufo: &Path) -> Result<tf_model::Font, IoError> {
    let ufo = ufo.to_path_buf();
    on_a_small_stack(move || load_ufo(&ufo).map(|(font, _)| font))
}

/// A `.glif` of `min.ufo` whose lib holds `body`.
fn glif(body: &str) -> String {
    let text = std::fs::read_to_string(min_ufo().join("glyphs/A_.glif")).unwrap();
    assert!(!text.contains("<lib>"));
    text.replace("</glyph>", &format!("<lib>{}</lib></glyph>", dict(body)))
}

#[test]
fn deep_nesting_in_any_parsed_file_is_refused() {
    let deep = plist(&dict(&arrays(DEEP)));
    for (name, text) in [
        ("metainfo.plist", deep.clone()),
        ("fontinfo.plist", deep.clone()),
        ("lib.plist", deep.clone()),
        ("groups.plist", deep.clone()),
        ("kerning.plist", deep.clone()),
        ("layercontents.plist", deep.clone()),
        ("glyphs/contents.plist", deep.clone()),
        ("glyphs/layerinfo.plist", deep),
        ("glyphs/A_.glif", glif(&arrays(DEEP))),
    ] {
        let scratch = TempDir::new("deep");
        let ufo = ufo_with(&scratch, name, &text);
        let file = Path::new(name).file_name().unwrap().to_str().unwrap();
        assert_code(load(&ufo), "E_LIMIT_EXCEEDED", file);
    }
}

#[test]
fn deep_nesting_in_a_designspace_is_refused() {
    let scratch = TempDir::new("deep-designspace");
    copy_dir(&min_ufo(), &scratch.join("a.ufo"));
    let file = scratch.join("deep.designspace");
    let text = format!(
        "<?xml version=\"1.0\"?><designspace format=\"5.0\"><axes/><sources>\
         <source filename=\"a.ufo\"/></sources><lib>{}</lib></designspace>",
        dict(&arrays(DEEP))
    );
    std::fs::write(&file, text).unwrap();
    let result = on_a_small_stack(move || load_designspace(&file).map(|(font, _)| font));
    assert_code(result, "E_LIMIT_EXCEEDED", "deep.designspace");
}

#[test]
fn nesting_up_to_the_limit_loads_and_one_level_more_does_not() {
    let limit = usize::try_from(MAX_XML_DEPTH).unwrap();
    // `<plist><dict>` and `<glyph><lib><dict>` are levels too.
    for (name, outer, text) in [
        (
            "lib.plist",
            2,
            (|n| plist(&dict(&arrays(n)))) as fn(usize) -> String,
        ),
        ("glyphs/A_.glif", 3, |n| glif(&arrays(n))),
    ] {
        let scratch = TempDir::new("nesting-limit");
        load(&ufo_with(&scratch, name, &text(limit - outer))).unwrap();
        let scratch = TempDir::new("nesting-over");
        assert_code(
            load(&ufo_with(&scratch, name, &text(limit - outer + 1))),
            "E_LIMIT_EXCEEDED",
            "nesting",
        );
    }
}

#[test]
fn deep_nesting_in_the_old_text_format_is_refused() {
    let scratch = TempDir::new("text-plist");
    let ufo = ufo_with(&scratch, "lib.plist", "");
    for text in [
        // Plain, and behind something that looks like XML.
        format!("{}{}", "(".repeat(DEEP), ")".repeat(DEEP)),
        format!("<abcd>{}", "(".repeat(DEEP)),
        format!("<plist>{}", "(".repeat(DEEP)),
        String::new(),
    ] {
        std::fs::write(ufo.join("lib.plist"), text).unwrap();
        assert_code(load(&ufo), "E_UFO_MALFORMED", "lib.plist");
    }
}

#[test]
fn files_norad_keeps_as_bytes_are_not_parsed() {
    let scratch = TempDir::new("opaque");
    let ufo = ufo_with(&scratch, "notes.plist", &plist(&arrays(DEEP)));
    std::fs::create_dir(ufo.join("data")).unwrap();
    std::fs::write(ufo.join("data/com.example.plist"), b"bplist00 not one").unwrap();
    std::fs::write(ufo.join("glyphs/stray.glif"), glif(&arrays(DEEP))).unwrap();
    load(&ufo).unwrap();
}
