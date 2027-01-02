//! Text shaping (implementation plan §5.14): [`shape`] sets a text with a compiled font through
//! harfrust, and [`Shaper`] answers `shape.test` for the engine: it compiles the state of a
//! document or sandbox and shapes with the result.

mod shaper;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::str::FromStr;

use harfrust::{Buffer, Feature, GlyphId, ShapeOptions, ShaperFont};
use tf_commands::query::ShapedGlyph;
use tf_commands::{CommandError, ErrorCode};

pub use harfrust::{Direction, Font, Language, Script};
pub use shaper::Shaper;

/// The most characters of a text. More is no test of a font, and a rule that multiplies glyphs
/// multiplies them all.
pub const MAX_CHARS: usize = 1000;
/// The most features of one call.
const MAX_FEATURES: usize = 100;

/// Why a text was not shaped.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ShapeError {
    #[error("the text has more than {MAX_CHARS} characters")]
    TooLong,
    #[error("the text has a line break or another control character; shape one line at a time")]
    ControlCharacter,
    #[error("more than {MAX_FEATURES} features")]
    TooManyFeatures,
    #[error("{0:?} is not a feature: write its tag to turn it on (liga), -liga or liga=0 for off")]
    Feature(String),
    #[error("the data is not a font")]
    NotAFont,
    #[error(transparent)]
    Shaper(#[from] harfrust::ShapeError),
    #[error("the shaper panicked")]
    Panicked,
}

impl From<ShapeError> for CommandError {
    fn from(error: ShapeError) -> Self {
        let code = match error {
            ShapeError::TooLong | ShapeError::TooManyFeatures => ErrorCode::LimitExceeded,
            ShapeError::ControlCharacter | ShapeError::Feature(_) => ErrorCode::InvalidField,
            ShapeError::NotAFont | ShapeError::Shaper(_) | ShapeError::Panicked => {
                ErrorCode::CompileFailed
            }
        };
        Self::new(code, error.to_string())
    }
}

/// How to set a text. What is `None` is found from its characters.
#[derive(Clone, Debug, Default)]
pub struct Settings {
    features: Vec<Feature>,
    pub direction: Option<Direction>,
    pub script: Option<Script>,
    pub language: Option<Language>,
}

impl Settings {
    /// Settings with `features` in HarfBuzz's syntax (`liga`, `-kern`, `aalt=2`).
    pub fn with_features(features: &[String]) -> Result<Self, ShapeError> {
        if features.len() > MAX_FEATURES {
            return Err(ShapeError::TooManyFeatures);
        }
        let parse = |text: &String| {
            Feature::from_str(text)
                .map_err(|_| ShapeError::Feature(text.chars().take(40).collect()))
        };
        Ok(Self {
            features: features.iter().map(parse).collect::<Result<_, _>>()?,
            ..Self::default()
        })
    }
}

/// Opens the bytes of a TTF or OTF.
pub fn open(bytes: Vec<u8>) -> Result<Font, ShapeError> {
    caught(|| Font::new(bytes, 0).ok_or(ShapeError::NotAFont))
}

/// Whether [`shape`] takes `text`, which needs no font to know.
pub fn check_text(text: &str) -> Result<(), ShapeError> {
    if text.chars().nth(MAX_CHARS).is_some() {
        return Err(ShapeError::TooLong);
    }
    // The last two are the line and the paragraph separator of Unicode.
    match text.contains(|c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')) {
        true => Err(ShapeError::ControlCharacter),
        false => Ok(()),
    }
}

/// The glyphs of `text`, from left to right, in font units. A cluster is the number of a
/// character of `text`.
pub fn shape(font: &Font, text: &str, settings: &Settings) -> Result<Vec<ShapedGlyph>, ShapeError> {
    check_text(text)?;
    caught(|| {
        let mut buffer = Buffer::new();
        for (cluster, character) in (0..).zip(text.chars()) {
            buffer.push(character.into(), cluster);
        }
        if let Some(direction) = settings.direction {
            buffer.set_direction(direction);
        }
        buffer.set_script(settings.script);
        buffer.set_language(settings.language.clone());
        buffer.guess_segment_properties();
        let font = ShaperFont::new(font);
        let options = ShapeOptions::new().features(&settings.features);
        harfrust::shape(&font, &mut buffer, options)?;
        let glyphs = buffer.glyph_infos().iter().zip(buffer.glyph_positions());
        Ok(glyphs
            .map(|(info, position)| ShapedGlyph {
                // harfrust cuts a name after 63 bytes.
                name: font.glyph_name(GlyphId::new(info.glyph_id)).map_or_else(
                    || format!("gid{}", info.glyph_id),
                    |n| n.as_str().to_owned(),
                ),
                cluster: info.cluster,
                x_advance: position.x_advance,
                y_advance: position.y_advance,
                x_offset: position.x_offset,
                y_offset: position.y_offset,
            })
            .collect())
    })
}

/// Runs `job`; a panic is an error, as with fontc.
fn caught<T>(job: impl FnOnce() -> Result<T, ShapeError>) -> Result<T, ShapeError> {
    catch_unwind(AssertUnwindSafe(job)).unwrap_or(Err(ShapeError::Panicked))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(error: ShapeError) -> ErrorCode {
        CommandError::from(error).code
    }

    #[test]
    fn a_text_is_one_line_of_limited_length() {
        assert!(check_text("").is_ok());
        assert!(check_text(&"é".repeat(MAX_CHARS)).is_ok());
        let long = check_text(&"é".repeat(MAX_CHARS + 1)).unwrap_err();
        assert_eq!(code(long), ErrorCode::LimitExceeded);
        for text in ["a\nb", "a\u{2028}b"] {
            let lines = check_text(text).unwrap_err();
            assert_eq!(code(lines), ErrorCode::InvalidField);
        }
    }

    #[test]
    fn features_are_read_as_harfbuzz_does() {
        let read = |text: &str| Settings::with_features(&[text.to_owned()]);
        for (text, value) in [("liga", 1), ("+liga", 1), ("-kern", 0), ("aalt=2", 2)] {
            assert_eq!(read(text).unwrap().features[0].value, value, "{text}");
        }
        for text in ["", "ligature", "liga;"] {
            assert_eq!(code(read(text).unwrap_err()), ErrorCode::InvalidField);
        }
        let many = vec!["liga".to_owned(); MAX_FEATURES + 1];
        let many = Settings::with_features(&many).unwrap_err();
        assert_eq!(code(many), ErrorCode::LimitExceeded);
    }

    #[test]
    fn data_that_is_no_font_and_a_panic_are_errors() {
        let error = open(b"not a font".to_vec()).err().unwrap();
        assert_eq!(code(error), ErrorCode::CompileFailed);
        let error = caught::<()>(|| panic!("a bug in the shaper")).unwrap_err();
        assert!(matches!(error, ShapeError::Panicked));
        assert_eq!(code(error), ErrorCode::CompileFailed);
    }
}
