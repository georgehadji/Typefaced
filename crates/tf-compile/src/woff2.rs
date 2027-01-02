//! WOFF2 packing with woofwoof: Google's woff2 library with a Rust Brotli encoder.

use tf_ports::{PortError, Woff2Codec};
use write_fonts::read::FontRef;

/// Brotli's best compression, the default of Google's own tool.
const BROTLI_QUALITY: usize = 11;

/// The [`Woff2Codec`] of the app.
#[derive(Clone, Copy, Debug, Default)]
pub struct Woff2;

impl Woff2Codec for Woff2 {
    fn encode(&self, sfnt: &[u8]) -> Result<Vec<u8>, PortError> {
        let failed = |reason: String| {
            PortError::new(
                "E_WOFF2_FAILED",
                format!("cannot pack the font as WOFF2: {reason}"),
            )
        };
        // The C++ library only sees data that is a single font.
        FontRef::new(sfnt).map_err(|e| failed(e.to_string()))?;
        woofwoof::compress(sfnt, "", BROTLI_QUALITY, true)
            .ok_or_else(|| failed("the encoder refused it".to_owned()))
    }
}
