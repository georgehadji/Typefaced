//! WOFF2: packing a font and unpacking it again gives the same tables and outlines.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use skrifa::raw::{FontRef, TableProvider, types::Tag};
use skrifa::{
    GlyphId, MetadataProvider,
    instance::{LocationRef, Size},
    outline::DrawSettings,
};
use tf_compile::{Woff2, compile_to_otf, compile_to_ttf};
use tf_ports::Woff2Codec;

const VARIABLE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/data/two-masters.designspace"
);

fn fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

fn outlines(font: &FontRef) -> Vec<String> {
    (0..font.maxp().unwrap().num_glyphs())
        .map(|glyph| {
            let mut pen = skrifa::outline::pen::SvgPen::new();
            font.outline_glyphs()
                .get(GlyphId::from(glyph))
                .unwrap()
                .draw(
                    DrawSettings::unhinted(Size::unscaled(), LocationRef::default()),
                    &mut pen,
                )
                .unwrap();
            pen.to_string()
        })
        .collect()
}

/// `head` without the two values WOFF2 changes by design: the checksum of the whole file, and
/// the flag that says the font was repacked.
fn stable_head(font: &FontRef) -> Vec<u8> {
    let mut head = font
        .table_data(Tag::new(b"head"))
        .unwrap()
        .as_bytes()
        .to_vec();
    head[8..12].fill(0);
    head[16] &= !0b0000_1000;
    head
}

fn round_trips(font: &[u8]) {
    let packed = Woff2.encode(font).unwrap();
    assert_eq!(&packed[..4], b"wOF2");
    assert!(packed.len() < font.len());
    let unpacked = woofwoof::decompress(&packed).unwrap();

    let (before, after) = (
        FontRef::new(font).unwrap(),
        FontRef::new(&unpacked).unwrap(),
    );
    let tags = |font: &FontRef| -> Vec<Tag> {
        font.table_directory()
            .table_records()
            .iter()
            .map(|record| record.tag())
            .collect()
    };
    assert_eq!(tags(&before), tags(&after));
    for tag in tags(&before) {
        // glyf and loca are encoded anew; the outlines are compared below.
        if ![Tag::new(b"head"), Tag::new(b"glyf"), Tag::new(b"loca")].contains(&tag) {
            assert!(
                before.table_data(tag).unwrap().as_bytes()
                    == after.table_data(tag).unwrap().as_bytes(),
                "{tag} differs"
            );
        }
    }
    assert_eq!(stable_head(&before), stable_head(&after));
    assert_eq!(outlines(&before), outlines(&after));
}

#[test]
fn a_static_ttf_round_trips() {
    round_trips(&compile_to_ttf(&fixture("min.ufo")).unwrap());
}

#[test]
fn an_otf_round_trips() {
    round_trips(&compile_to_otf(&fixture("min.ufo")).unwrap());
}

#[test]
fn a_variable_ttf_round_trips() {
    round_trips(&compile_to_ttf(Path::new(VARIABLE)).unwrap());
}

#[test]
fn data_that_is_no_font_is_refused() {
    let ttf = compile_to_ttf(&fixture("min.ufo")).unwrap();
    for bytes in [&b""[..], b"not a font", &ttf[..ttf.len() / 2]] {
        assert_eq!(Woff2.encode(bytes).unwrap_err().code, "E_WOFF2_FAILED");
    }
}
