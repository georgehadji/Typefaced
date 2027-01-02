//! [`FontCompiler`]: turns a font into font-file bytes (implementation plan §5.10, §5.13).

use std::path::PathBuf;

use tf_model::Font;

use crate::PortError;

/// Where the feature code of a font may read the files it includes from: they are not in the
/// model.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompileRequest {
    /// The `.ufo` or `.designspace` the document was loaded from. Includes are found from
    /// there and may read from the folder that holds it. `None` for a document that was never
    /// saved.
    pub source: Option<PathBuf>,
    /// Another folder that includes may read from. Set it only to a folder the user picked: a
    /// downloaded font must not choose what it reads.
    pub shared_features: Option<PathBuf>,
    /// For a font made from one master of a designspace: the `filename` of that master. The
    /// includes of its feature code are found from there, and `source` is the designspace.
    pub master: Option<String>,
}

/// Compiles fonts. Calls block and use several threads; they keep nothing between calls.
pub trait FontCompiler: Send + Sync {
    /// A static TTF, or a variable one when the font has a designspace.
    fn compile_ttf(&self, font: &Font, request: &CompileRequest) -> Result<Vec<u8>, PortError>;

    /// A static OTF with CFF outlines. Refuses a font with a designspace.
    fn compile_otf(&self, font: &Font, request: &CompileRequest) -> Result<Vec<u8>, PortError>;

    /// The compiler and its version, for the build report.
    fn version(&self) -> String;
}
