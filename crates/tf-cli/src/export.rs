//! [`Exporter`]: the engine's build service, made of `tf-build` and the real tools.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use tf_boolean::{Checked, Linesweeper};
use tf_build::{Build, BuildReport, ExportRequest, Progress};
use tf_commands::CommandError;
use tf_compile::{Compiler, Ttfautohint, Woff2};
use tf_engine::{BuildJob, BuildService};
use tf_io::FolderSink;
use tf_ports::{CompileRequest, HintOptions};

/// Builds with fontc. `ttfautohint` runs only when the command asks for hinting.
pub struct Exporter {
    pub ttfautohint: PathBuf,
}

impl BuildService for Exporter {
    fn build(
        &self,
        job: BuildJob<'_>,
        cancel: &Arc<AtomicBool>,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<BuildReport, CommandError> {
        let start = Instant::now();
        let build = Build {
            engine: &Checked(Linesweeper),
            compiler: &Compiler::default(),
            hinter: &Ttfautohint::new(&self.ttfautohint),
            woff2: &Woff2,
            sink: &FolderSink::new(&job.command.destination),
            clock: &|| start.elapsed(),
        };
        let options = &job.command.options;
        let request = ExportRequest {
            profile: job.command.profile,
            hint: options.hint.then(HintOptions::default),
            compile: CompileRequest {
                source: job.source.map(Into::into),
                shared_features: options.shared_features.as_ref().map(Into::into),
                // The build sets it for each style.
                master: None,
            },
            overwrite: job.command.overwrite,
            revision: job.revision.0,
        };
        let plan = request.plan(job.font).validate()?;
        Ok(build.run(plan, &Arc::clone(cancel).into(), progress)?)
    }
}
