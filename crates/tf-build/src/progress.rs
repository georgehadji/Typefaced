//! How far a build is, and how to stop it (M2 gate G10).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kurbo::BezPath;
use tf_geometry::{BooleanEngine, BooleanError};

/// What a build does to one style at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Makes the font of the style from the masters.
    Instance,
    /// Decomposes, removes overlaps, rounds and sets directions.
    Prepare,
    Compile,
    Hint,
    /// Packs as WOFF2.
    Pack,
}

/// Sent before each stage of each style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub stage: Stage,
    /// Styles that are through this stage.
    pub done: usize,
    /// Styles in the build.
    pub total: usize,
}

/// Stops the build it was given to, from any thread. Clones share one flag, which stays set.
#[derive(Clone, Debug, Default)]
pub struct CancelFlag(Arc<AtomicBool>);

impl CancelFlag {
    /// The build ends before its next stage, or its next glyph while it removes overlaps.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// `engine`, which refuses every outline once the build is cancelled: overlap removal, the slow
/// part of the preparation, then runs out at once. The caller must look at the flag before it
/// believes an error.
pub(crate) struct Cancellable<'a, E> {
    pub(crate) engine: &'a E,
    pub(crate) cancel: &'a CancelFlag,
}

impl<E: BooleanEngine> Cancellable<'_, E> {
    fn unless_cancelled(
        &self,
        run: impl FnOnce(&E) -> Result<BezPath, BooleanError>,
    ) -> Result<BezPath, BooleanError> {
        match self.cancel.is_cancelled() {
            true => Err(BooleanError::Unreliable),
            false => run(self.engine),
        }
    }
}

impl<E: BooleanEngine> BooleanEngine for Cancellable<'_, E> {
    fn remove_overlap(&self, path: &BezPath) -> Result<BezPath, BooleanError> {
        self.unless_cancelled(|engine| engine.remove_overlap(path))
    }

    fn union(&self, a: &BezPath, b: &BezPath) -> Result<BezPath, BooleanError> {
        self.unless_cancelled(|engine| engine.union(a, b))
    }

    fn intersection(&self, a: &BezPath, b: &BezPath) -> Result<BezPath, BooleanError> {
        self.unless_cancelled(|engine| engine.intersection(a, b))
    }

    fn difference(&self, a: &BezPath, b: &BezPath) -> Result<BezPath, BooleanError> {
        self.unless_cancelled(|engine| engine.difference(a, b))
    }
}
