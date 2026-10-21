//! The commit gate (G6; ADR-0002 *Acceptance*): engine reducer + patch encode under 8 ms
//! p95, measured in Rust. One sample is the whole engine side of a point drag commit:
//! decode the binary `glyph.movePoints` bytes, run `Document::execute` (reducer and
//! history push) and build and encode the patch.
//!
//! The document: 1,000 glyphs of 100 points, glyph 0 with 5,000 points, and 200 history
//! entries already pushed, so every commit also drops the oldest step. Moves 1, 100, 1,000
//! and 5,000 points of glyph 0, 1,000 samples each, and prints p50, p95 and p99. Exits with
//! status 1 when any p95 is 8 ms or more. Run with
//! `cargo bench -p tf-engine --bench commit`.

mod common;

use std::hint::black_box;
use std::process::ExitCode;
use std::time::Instant;

use tf_commands::Command;
use tf_commands::command::GlyphMovePoints;
use tf_engine::{Document, ExecCtx, Origin, patch::patch};

const GLYPHS: u32 = 1_000;
const BIG: u32 = 5_000;
const HISTORY: u32 = 200;
const COUNTS: [u32; 4] = [1, 100, 1_000, 5_000];
const SAMPLES: u32 = 1_000;
const BUDGET_MS: f64 = 8.0;

fn percentile(sorted: &[f64], p: f64) -> f64 {
    let rank = (p / 100.0 * sorted.len() as f64).ceil() as usize;
    sorted[rank.saturating_sub(1).min(sorted.len() - 1)]
}

/// Prints one line and returns p95 in ms.
fn report(name: &str, mut samples_ms: Vec<f64>) -> f64 {
    samples_ms.sort_by(f64::total_cmp);
    let p95 = percentile(&samples_ms, 95.0);
    println!(
        "{name}: n={} p50={:.3} ms p95={p95:.3} ms p99={:.3} ms max={:.3} ms",
        samples_ms.len(),
        percentile(&samples_ms, 50.0),
        percentile(&samples_ms, 99.0),
        samples_ms[samples_ms.len() - 1],
    );
    p95
}

fn run() -> Result<bool, String> {
    let font = common::font(GLYPHS, BIG).map_err(|e| e.to_string())?;
    let mut doc = Document::new(font);
    // Not from the user: every commit is its own undo step.
    let ctx = ExecCtx::new(Origin::Cli, 0);
    for step in 0..HISTORY {
        doc.execute(&ctx, &common::edit(1 + step % (GLYPHS - 1), step))
            .map_err(|e| e.to_string())?;
    }
    let mut within_budget = true;
    let mut step = 0;
    for count in COUNTS {
        let mut samples = Vec::new();
        for _ in 0..SAMPLES {
            step += 1;
            let bytes = common::move_points(0, count, step)
                .encode()
                .map_err(|e| e.to_string())?;
            let start = Instant::now();
            let command = GlyphMovePoints::decode(black_box(&bytes)).map_err(|e| e.to_string())?;
            let outcome = doc
                .execute(&ctx, &Command::GlyphMovePoints(command))
                .map_err(|e| e.to_string())?;
            let patch = patch(doc.state(), &outcome.touched)
                .encode()
                .map_err(|e| e.to_string())?;
            samples.push(start.elapsed().as_secs_f64() * 1e3);
            black_box(patch);
        }
        let p95 = report(&format!("movePoints commit, {count} points"), samples);
        if p95 >= BUDGET_MS {
            eprintln!("FAIL: {count} points: p95 {p95:.3} ms >= {BUDGET_MS} ms");
            within_budget = false;
        }
    }
    Ok(within_budget)
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("benchmark failed: {error}");
            ExitCode::FAILURE
        }
    }
}
