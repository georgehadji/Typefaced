//! [`BuildReport`]: what a build made, from what and with what. It is written next to the fonts
//! as `build-report.json`, after them: a folder without it holds an unfinished export.

use std::time::Duration;

use serde::Serialize;
use sha2::{Digest, Sha256};
use tf_commands::query::{ExportProfile, Finding};
use tf_ports::HintOptions;

use crate::Stage;

/// The file name of the report.
pub const REPORT_FILE: &str = "build-report.json";

/// The report of a finished build. It holds no paths: people send it with the fonts.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildReport {
    /// The revision of the document that was exported.
    pub revision: u64,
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hinting {
    /// Name and version of the hinter.
    pub tool: String,
    /// See [`HintOptions`].
    pub range_min: u16,
    pub range_max: u16,
    pub limit: u16,
}

impl Hinting {
    pub(crate) fn new(tool: String, options: &HintOptions) -> Self {
        Self {
            tool,
            range_min: options.range_min,
            range_max: options.range_max,
            limit: options.limit,
        }
    }
}

/// One font file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Output {
    /// The file name.
    pub name: String,
    /// Family and style name.
    pub style: String,
    /// In bytes.
    pub size: usize,
    /// In lowercase hexadecimal.
    pub sha256: String,
}

impl Output {
    pub(crate) fn new(name: &str, style: &str, bytes: &[u8]) -> Self {
        Self {
            name: name.into(),
            style: style.into(),
            size: bytes.len(),
            sha256: format!("{:x}", Sha256::digest(bytes)),
        }
    }
}

/// The time that one stage took for all styles together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Timing {
    pub stage: Stage,
    pub milliseconds: u128,
}

/// Adds up the time of each stage. A stage lasts until the next one starts.
pub(crate) struct Timer<'a> {
    clock: &'a dyn Fn() -> Duration,
    running: Option<(Stage, Duration)>,
    totals: Vec<(Stage, Duration)>,
}

impl<'a> Timer<'a> {
    pub(crate) fn new(clock: &'a dyn Fn() -> Duration) -> Self {
        Self {
            clock,
            running: None,
            totals: Vec::new(),
        }
    }

    pub(crate) fn start(&mut self, stage: Stage) {
        self.stop();
        self.running = Some((stage, (self.clock)()));
    }

    fn stop(&mut self) {
        let Some((stage, since)) = self.running.take() else {
            return;
        };
        let time = (self.clock)().saturating_sub(since);
        match self.totals.iter_mut().find(|(s, _)| *s == stage) {
            Some((_, total)) => *total += time,
            None => self.totals.push((stage, time)),
        }
    }

    pub(crate) fn finish(mut self) -> Vec<Timing> {
        self.stop();
        let timing = |(stage, time): (Stage, Duration)| Timing {
            stage,
            milliseconds: time.as_millis(),
        };
        self.totals.into_iter().map(timing).collect()
    }
}
