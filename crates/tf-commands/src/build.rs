//! What a client hears of `export.build` (M2 gate G10): [`Progress`] while it runs, and the
//! [`BuildReport`] at the end, which is also written next to the fonts.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::query::{ExportProfile, Finding};

/// What a build does: to one style at a time, and [`Write`](Self::Write) once for all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    /// Makes the font of the style from the masters.
    Instance,
    /// Decomposes, removes overlaps, rounds and sets directions.
    Prepare,
    Compile,
    Hint,
    /// Packs as WOFF2.
    Pack,
    /// Writes every file. A cancel comes too late from here on.
    Write,
}

/// Sent before each stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub stage: Stage,
    /// Styles that are through this stage.
    pub done: u32,
    /// Styles in the build.
    pub total: u32,
}

/// The report of a finished build. It holds no paths: people send it with the fonts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct BuildReport {
    /// The revision of the document that was exported.
    pub revision: u32,
    pub profile: ExportProfile,
    /// The hinting that the request asked for.
    pub hinting: Option<Hinting>,
    /// Whether feature code could include files from a folder that the user picked.
    pub shared_features: bool,
    /// Name and version of the compiler.
    pub compiler: String,
    /// Warnings and notes of the preflight.
    pub findings: Vec<Finding>,
    /// Style by style, in the order of the designspace.
    pub outputs: Vec<Output>,
    /// In the order in which the stages first ran.
    pub timings: Vec<Timing>,
}

/// How the TTFs were hinted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Hinting {
    /// Name and version of the hinter.
    pub tool: String,
    /// The smallest size with its own set of hints, in pixels per em.
    pub range_min: u16,
    /// The largest size with its own set of hints.
    pub range_max: u16,
    /// Above this size the font is not hinted; 0 means no limit.
    pub limit: u16,
}

/// One font file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Output {
    /// The file name.
    pub name: String,
    /// Family and style name.
    pub style: String,
    /// In bytes.
    pub size: u32,
    /// In lowercase hexadecimal.
    pub sha256: String,
}

/// The time that one stage took for all styles together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Timing {
    pub stage: Stage,
    pub milliseconds: u32,
}
