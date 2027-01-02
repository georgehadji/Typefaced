//! The document engine's functional core (implementation plan §5.12, ADR-0003): pure
//! reducers over a persistent [`DocState`], and a synchronous [`Document`] that owns one
//! document's state, its undo/redo history, its open transaction and its sandboxes. The
//! actor ([`engine`]) runs each `Document` on a thread of its own, publishes its snapshots
//! and writes its command journal through the [`JournalStore`](tf_ports::JournalStore)
//! port; the crate itself does no file or network I/O.
//!
//! - [`ctx`]: the execution context of a command ([`ExecCtx`]: origin, transaction,
//!   sandbox, base revision, time);
//! - [`document`]: [`Document`], [`DocState`] and the outcome of a command;
//! - [`engine`]: the document actor ([`Engine`], [`DocHandle`]), lock-free snapshots and
//!   [`EngineEvent`]s;
//! - [`journal`]: the command journal's entries, its replay and [`MemoryJournal`];
//! - [`history`]: undo/redo stacks with coalescing and a cap;
//! - [`reduce`]: the dispatch from a catalog [`Command`](tf_commands::Command) to its
//!   reducer, one file per command family;
//! - [`query`]: the catalog's queries, read from a [`DocState`];
//! - [`patch`]: the [`Patch`](tf_commands::Patch) for the UI replica, built from what a
//!   change touched;
//! - `sandbox`: the three-way merge of a sandbox and its DTO mapping;
//! - `map`: DTO ↔ model conversions and model errors → stable error codes.

mod build;
pub mod ctx;
pub mod document;
pub mod engine;
mod files;
pub mod history;
pub mod journal;
mod map;
pub mod patch;
pub mod query;
#[cfg(test)]
mod recovery;
pub mod reduce;
mod sandbox;
mod shape;

pub use build::{BuildJob, BuildService};
pub use ctx::{ExecCtx, Origin, Revision, TxnId};
pub use document::{DocState, Document, Outcome};
pub use engine::{Created, DocHandle, Engine, EngineEvent};
pub use history::{CoalesceKey, DEFAULT_CAP, History};
pub use journal::{JournalError, MemoryJournal, replay};
pub use reduce::{Event, Reduced, Touched, reduce};
pub use shape::{ShapeJob, ShapeService};
