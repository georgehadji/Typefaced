//! Journal append + sync timing (M1 Step 8): one sample is a `FileJournal` append of a
//! typical entry (a `glyph.setWidth` record, about 200 bytes) and its `sync_data`. 1,000
//! samples in the system temp dir; prints p50, p95 and p99, and exits with status 1 when
//! p95 is 8 ms or more (the plan then asks the user before syncs are batched). Not run in
//! CI: shared runners' disks say little about a user's machine. Run with
//! `cargo bench -p tf-io --bench journal`.

use std::process::ExitCode;
use std::time::Instant;

use tf_io::FileJournal;
use tf_ports::JournalStore;

const SAMPLES: usize = 1_000;
const BUDGET_MS: f64 = 8.0;
const LINE: &[u8] = br#"{"revision":42,"atMs":1761040000000,"op":{"kind":"command","origin":{"kind":"user"},"command":{"id":"glyph.setWidth","args":{"id":17,"layer":0,"width":612.5}}}}"#;

fn percentile(sorted: &[f64], p: f64) -> f64 {
    let rank = (p / 100.0 * sorted.len() as f64).ceil() as usize;
    sorted[rank.saturating_sub(1).min(sorted.len() - 1)]
}

fn run() -> std::io::Result<f64> {
    let path =
        std::env::temp_dir().join(format!("tf-io-journal-bench-{}.jsonl", std::process::id()));
    let mut journal = FileJournal::create(&path)?;
    let mut samples = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        let start = Instant::now();
        journal.append(LINE)?;
        journal.flush()?;
        samples.push(start.elapsed().as_secs_f64() * 1e3);
    }
    drop(journal);
    std::fs::remove_file(&path)?;
    samples.sort_by(f64::total_cmp);
    let p95 = percentile(&samples, 95.0);
    println!(
        "journal append + sync_data: n={SAMPLES} p50={:.3} ms p95={p95:.3} ms p99={:.3} ms max={:.3} ms",
        percentile(&samples, 50.0),
        percentile(&samples, 99.0),
        samples[SAMPLES - 1],
    );
    Ok(p95)
}

fn main() -> ExitCode {
    match run() {
        Ok(p95) if p95 < BUDGET_MS => ExitCode::SUCCESS,
        Ok(p95) => {
            eprintln!("FAIL: p95 {p95:.3} ms >= {BUDGET_MS} ms");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("benchmark failed: {error}");
            ExitCode::FAILURE
        }
    }
}
