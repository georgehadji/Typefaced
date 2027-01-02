//! What happens to a compiled font before it is written (implementation plan §5.10; M2
//! Step 8): hinting a TrueType font ([`Hinter`]) and packing a font as WOFF2
//! ([`Woff2Codec`]).

use crate::PortError;

/// Packs a font as WOFF2.
pub trait Woff2Codec: Send + Sync {
    /// The WOFF2 file of `sfnt`, the bytes of one TTF or OTF.
    fn encode(&self, sfnt: &[u8]) -> Result<Vec<u8>, PortError>;
}

/// Adds hinting instructions to a static TrueType font.
pub trait Hinter: Send + Sync {
    /// `ttf` with its hints replaced. Variable fonts and OTFs are refused.
    fn hint_ttf(&self, ttf: &[u8], options: &HintOptions) -> Result<Vec<u8>, PortError>;

    /// The tool's name and version for the build report, or why it is not known.
    fn version(&self) -> String;
}

/// The sizes to hint for, in pixels per em. The defaults are ttfautohint's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HintOptions {
    /// The smallest size with its own set of hints.
    pub range_min: u16,
    /// The largest size with its own set of hints; larger sizes use this set. A higher value
    /// makes the font bigger.
    pub range_max: u16,
    /// Above this size the font is not hinted at all; 0 means no limit.
    pub limit: u16,
}

impl Default for HintOptions {
    fn default() -> Self {
        Self {
            range_min: 8,
            range_max: 50,
            limit: 200,
        }
    }
}
