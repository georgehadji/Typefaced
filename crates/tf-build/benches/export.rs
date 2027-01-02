//! The export budget (implementation plan §10.4, M2 gate G9): the Desktop pipeline (preflight,
//! preparation, compiling) on InriaSans-Regular, loaded. Exits 1 when the time per 1,000 glyphs
//! reaches 2 s for the TTF or 3 s for the OTF. Without the corpus it says so and succeeds.
//! Run with `cargo bench -p tf-build --bench export`.

use std::error::Error;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tf_boolean::{Checked, Linesweeper};
use tf_build::{Build, CancelFlag, ExportProfile, ExportRequest};
use tf_compile::{Compiler, Ttfautohint, Woff2};
use tf_model::Font;
use tf_ports::{CompileRequest, FontCompiler, OutputSink, PortError};

const RUNS: usize = 10;
/// Milliseconds per 1,000 glyphs. Nobody raises them without the user (gate G9).
const BUDGETS: [(&str, f64); 2] = [("TTF", 2000.0), ("OTF", 3000.0)];

/// Notes how long each format compiles.
#[derive(Default)]
struct Timed {
    compiler: Compiler,
    ttf: Mutex<Duration>,
    otf: Mutex<Duration>,
}

fn timed<T>(slot: &Mutex<Duration>, job: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let result = job();
    if let Ok(mut time) = slot.lock() {
        *time = start.elapsed();
    }
    result
}

impl FontCompiler for Timed {
    fn compile_ttf(&self, font: &Font, request: &CompileRequest) -> Result<Vec<u8>, PortError> {
        timed(&self.ttf, || self.compiler.compile_ttf(font, request))
    }

    fn compile_otf(&self, font: &Font, request: &CompileRequest) -> Result<Vec<u8>, PortError> {
        timed(&self.otf, || self.compiler.compile_otf(font, request))
    }

    fn version(&self) -> String {
        self.compiler.version()
    }
}

/// Keeps nothing: the budget is not about the disk.
struct Nowhere;

impl OutputSink for Nowhere {
    fn check(&self, _: &str, _: bool) -> Result<(), PortError> {
        Ok(())
    }

    fn write(&self, _: &str, _: &[u8], _: bool) -> Result<(), PortError> {
        Ok(())
    }
}

/// The time for the TTF and for the OTF: that of the whole build without compiling the other
/// one. Both contain the preparation of both, so they are a little high.
fn run(font: &Font, source: &Path) -> Result<[Duration; 2], Box<dyn Error>> {
    let start = Instant::now();
    let compiler = Timed::default();
    let build = Build {
        engine: &Checked(Linesweeper),
        compiler: &compiler,
        hinter: &Ttfautohint::new("not used"),
        woff2: &Woff2,
        sink: &Nowhere,
        clock: &|| start.elapsed(),
    };
    let request = ExportRequest {
        compile: CompileRequest {
            source: Some(source.into()),
            ..CompileRequest::default()
        },
        ..ExportRequest::new(ExportProfile::Desktop)
    };
    let plan = request.plan(font).validate()?;
    build.run(plan, &CancelFlag::default(), &mut |_| {})?;
    let all = start.elapsed();
    let of = |slot: &Mutex<Duration>| slot.lock().map(|time| *time).unwrap_or_default();
    Ok([all - of(&compiler.otf), all - of(&compiler.ttf)])
}

fn main() -> Result<ExitCode, Box<dyn Error>> {
    let ufo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/.cache/inria-sans/InriaSans-Regular.ufo");
    if !ufo.is_dir() {
        println!("skipped: no corpus (run `cargo xtask corpus fetch`)");
        return Ok(ExitCode::SUCCESS);
    }
    let (font, _) = tf_io::load_ufo(&ufo)?;
    let glyphs = font.glyphs().len();
    // The warm-up run.
    run(&font, &ufo)?;
    let mut runs = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        runs.push(run(&font, &ufo)?);
    }
    let mut code = ExitCode::SUCCESS;
    for (format, (name, budget)) in BUDGETS.into_iter().enumerate() {
        let mut millis: Vec<f64> = runs.iter().map(|r| r[format].as_secs_f64() * 1e3).collect();
        millis.sort_by(f64::total_cmp);
        // Of ten runs, the median is the fifth and p95 is the slowest.
        let (p50, p95) = (millis[RUNS / 2 - 1], millis[RUNS - 1]);
        let per_thousand = p95 * 1000.0 / glyphs as f64;
        let verdict = if per_thousand < budget {
            "ok"
        } else {
            "FAILED"
        };
        println!(
            "{name}, {glyphs} glyphs: p50={p50:.0} ms p95={p95:.0} ms, p95 per 1,000 glyphs \
             {per_thousand:.0} ms (budget {budget:.0} ms): {verdict}"
        );
        if per_thousand >= budget {
            code = ExitCode::FAILURE;
        }
    }
    Ok(code)
}
