//! Compile timing of one static corpus style to TTF and OTF: prints p50, p95 and the time per
//! 1,000 glyphs. A diagnostic without a gate; without the corpus it says so and succeeds.
//! Run with `cargo bench -p tf-compile --bench export`.

use std::error::Error;
use std::hint::black_box;
use std::path::Path;
use std::time::Instant;

use skrifa::FontRef;
use skrifa::raw::TableProvider;
use tf_compile::{CompileError, compile_to_otf, compile_to_ttf};

const RUNS: usize = 10;

type Compile = fn(&Path) -> Result<Vec<u8>, CompileError>;

fn percentile(sorted: &[f64], p: f64) -> f64 {
    let rank = (p / 100.0 * sorted.len() as f64).ceil() as usize;
    sorted[rank.saturating_sub(1).min(sorted.len() - 1)]
}

fn main() -> Result<(), Box<dyn Error>> {
    let ufo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/corpus/.cache/inria-sans/InriaSans-Regular.ufo");
    if !ufo.is_dir() {
        println!("skipped: no corpus (run `cargo xtask corpus fetch`)");
        return Ok(());
    }
    let formats: [(&str, Compile); 2] = [("TTF", compile_to_ttf), ("OTF", compile_to_otf)];
    for (format, compile) in formats {
        // The warm-up run fills the file cache.
        let bytes = compile(&ufo)?;
        let glyphs = FontRef::new(&bytes)?.maxp()?.num_glyphs();
        let mut millis = Vec::with_capacity(RUNS);
        for _ in 0..RUNS {
            let start = Instant::now();
            black_box(compile(black_box(&ufo))?);
            millis.push(start.elapsed().as_secs_f64() * 1e3);
        }
        millis.sort_by(f64::total_cmp);
        let p50 = percentile(&millis, 50.0);
        println!(
            "{format}, {glyphs} glyphs: p50={p50:.0} ms p95={:.0} ms, {:.0} ms per 1,000 glyphs",
            percentile(&millis, 95.0),
            p50 * 1000.0 / f64::from(glyphs),
        );
    }
    Ok(())
}
