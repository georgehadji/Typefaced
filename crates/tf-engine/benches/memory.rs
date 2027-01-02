//! The memory budgets (G8), with a global allocator that counts live bytes:
//! - implementation plan §10.4: a 1,000-glyph project with 200 undo steps stays under
//!   500 MB. 1,000 glyphs of 100 points, 200 single-glyph edits through
//!   `Document::execute`;
//! - ADR-0017 (spike 6 on the real model): 30,000 glyphs of 100 points, 200 single-glyph
//!   edits; the history may grow live bytes by at most 10% over the base document;
//! - ADR-0010: an agent's session of 200 single-glyph edits on 1,000 glyphs gives its memory
//!   back when it goes away: at most 1% of the document stays.
//!
//! Prints the numbers; exits with status 1 when a budget fails. Run with
//! `cargo bench -p tf-engine --bench memory`.

// A counting allocator implements `GlobalAlloc`, an unsafe trait; it only forwards to the
// system allocator.
#![allow(unsafe_code)]

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::json;
use tf_engine::agent::{AgentSession, Caller, Limits, Setup};
use tf_engine::{Document, Engine, ExecCtx, Origin};
use tf_ports::{AuditEntry, AuditLog, JournalStore};

const EDITS: u32 = 200;
const BUDGET_BYTES: usize = 500 * 1024 * 1024;
const MAX_GROWTH: f64 = 0.10;
const MAX_LEFT: f64 = 0.01;

/// The system allocator, counting the bytes currently allocated.
struct Counting;

static LIVE: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every method forwards to `System` with the same arguments; the counter never
// touches the memory.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller upholds the `GlobalAlloc::alloc` contract, which `System` shares.
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            LIVE.fetch_add(layout.size(), Ordering::Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: as for `alloc`.
        unsafe { System.dealloc(ptr, layout) };
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: as for `alloc`.
        let new = unsafe { System.realloc(ptr, layout, new_size) };
        if !new.is_null() {
            LIVE.fetch_add(new_size, Ordering::Relaxed);
            LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        }
        new
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn live() -> usize {
    LIVE.load(Ordering::Relaxed)
}

fn mb(bytes: usize) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

/// Live bytes of a document of `glyphs` glyphs, before and after 200 single-glyph edits
/// (each its own undo step), counted from the live bytes at the start. Approximate: memory
/// allocated before the start and freed during the run would lower both numbers.
fn measure(glyphs: u32) -> Result<(usize, usize), String> {
    let start = live();
    let mut doc = Document::new(common::font(glyphs, 100).map_err(|e| e.to_string())?);
    let base = live().saturating_sub(start);
    let ctx = ExecCtx::new(Origin::Cli, 0);
    for step in 0..EDITS {
        // Spread over the font, as edits in a real session are.
        let id = (step * 7_919) % glyphs;
        doc.execute(&ctx, &common::edit(id, step))
            .map_err(|e| e.to_string())?;
    }
    let steps = doc.history().undo_len();
    if steps != EDITS as usize {
        return Err(format!("{steps} undo steps, not {EDITS}"));
    }
    let after = live().saturating_sub(start);
    drop(doc);
    Ok((base, after))
}

/// Keeps nothing: a journal and an audit log live on disk, not in this measurement.
struct Nowhere;

impl JournalStore for Nowhere {
    fn append(&mut self, _: &[u8]) -> io::Result<()> {
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn read_all(&self) -> io::Result<Vec<Vec<u8>>> {
        Ok(Vec::new())
    }

    fn new_base_folder(&mut self) -> io::Result<PathBuf> {
        Err(io::Error::other("nothing is saved here"))
    }

    fn clear(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl AuditLog for Nowhere {
    fn record(&self, _: &AuditEntry<'_>) -> io::Result<()> {
        Ok(())
    }
}

/// Live bytes of an open document of `glyphs` glyphs: before an agent's session, with its
/// 200 edits, and after it went away.
fn measure_session(glyphs: u32) -> Result<(usize, usize, usize), String> {
    let start = live();
    let font = common::font(glyphs, 100).map_err(|e| e.to_string())?;
    let handle = Engine::new()
        .open(font, None, Box::new(Nowhere))
        .map_err(|e| e.to_string())?;
    let before = live().saturating_sub(start);
    let setup = Setup {
        caller: Caller::App { session: 0 },
        project: "bench".into(),
        label: "Bench".into(),
        tools: None,
        audit: Arc::new(Nowhere),
        allowed: Arc::new(|| true),
        limits: Limits::default(),
    };
    let mut session = AgentSession::new(handle.clone(), setup).map_err(|e| e.to_string())?;
    for step in 0..EDITS {
        let id = (step * 7_919) % glyphs;
        let args = json!({ "id": id, "layer": 0, "matrix": { "xx": 1, "xy": 0, "yx": 0, "yy": 1, "dx": step + 1, "dy": 0 }, "selection": null });
        let result = session.call("glyph_transform", args);
        if result.is_error {
            return Err(result.content);
        }
    }
    let open = live().saturating_sub(start);
    drop(session);
    // The session does not wait for its discard; the actor answers this call after it.
    handle.subscribe().map_err(|e| e.to_string())?;
    Ok((before, open, live().saturating_sub(start)))
}

fn run() -> Result<bool, String> {
    let mut within_budget = true;

    let (_, after) = measure(1_000)?;
    println!(
        "1,000 glyphs, {EDITS} undo steps: {:.1} MB live (budget {:.0} MB)",
        mb(after),
        mb(BUDGET_BYTES)
    );
    if after >= BUDGET_BYTES {
        eprintln!("FAIL: {:.1} MB >= {:.0} MB", mb(after), mb(BUDGET_BYTES));
        within_budget = false;
    }

    let (base, after) = measure(30_000)?;
    let growth = after.saturating_sub(base) as f64 / base as f64;
    println!(
        "30,000 glyphs: base {:.1} MB, after {EDITS} edits {:.1} MB, growth {:.2}% (budget {:.0}%)",
        mb(base),
        mb(after),
        growth * 100.0,
        MAX_GROWTH * 100.0
    );
    if growth > MAX_GROWTH {
        eprintln!(
            "FAIL: history growth {:.2}% > {:.0}%",
            growth * 100.0,
            MAX_GROWTH * 100.0
        );
        within_budget = false;
    }

    let (before, open, after) = measure_session(1_000)?;
    let left = after.saturating_sub(before) as f64 / before as f64;
    println!(
        "1,000 glyphs, an agent's session of {EDITS} edits: {:.1} MB before, {:.1} MB open, {:.1} MB after, {:.2}% left (budget {:.0}%)",
        mb(before),
        mb(open),
        mb(after),
        left * 100.0,
        MAX_LEFT * 100.0
    );
    if left > MAX_LEFT {
        eprintln!("FAIL: {:.2}% left > {:.0}%", left * 100.0, MAX_LEFT * 100.0);
        within_budget = false;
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
