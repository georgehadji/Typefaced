//! Makes the parts of the [`BuildReport`](tf_commands::build::BuildReport), which is written
//! next to the fonts as `build-report.json`, after them: a folder without it holds an
//! unfinished export.

use std::time::Duration;

use sha2::{Digest, Sha256};
use tf_commands::build::{Hinting, Output, Stage, Timing};
use tf_ports::HintOptions;

/// The file name of the report.
pub const REPORT_FILE: &str = "build-report.json";

pub(crate) fn hinting(tool: String, options: &HintOptions) -> Hinting {
    Hinting {
        tool,
        range_min: options.range_min,
        range_max: options.range_max,
        limit: options.limit,
    }
}

pub(crate) fn output(name: &str, style: &str, bytes: &[u8]) -> Output {
    Output {
        name: name.into(),
        style: style.into(),
        // A font file cannot be larger: its offsets have 32 bits.
        size: u32::try_from(bytes.len()).unwrap_or(u32::MAX),
        sha256: format!("{:x}", Sha256::digest(bytes)),
    }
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
            milliseconds: u32::try_from(time.as_millis()).unwrap_or(u32::MAX),
        };
        self.totals.into_iter().map(timing).collect()
    }
}
