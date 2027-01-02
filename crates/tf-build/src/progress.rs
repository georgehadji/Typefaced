//! How far a build is, and how to stop it (M2 gate G10).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kurbo::BezPath;
use serde::Serialize;
use tf_geometry::{BooleanEngine, BooleanError};

/// What a build does: to one style at a time, and [`Write`](Self::Write) once for all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    /// Makes the font of the style from the masters.
    Instance,
    /// Decomposes, removes overlaps, rounds and sets directions.
    Prepare,
    Compile,
    Hint,
    /// Packs as WOFF2.
    Pack,
    /// Writes every file. A cancel comes too late from here on.
    Write,
}

/// Sent before each stage.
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

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::{Rect, Shape};
    use tf_boolean::Linesweeper;

    #[test]
    fn the_engine_works_until_the_cancel_and_then_refuses_every_operation() {
        let cancel = CancelFlag::default();
        let engine = Cancellable {
            engine: &Linesweeper,
            cancel: &cancel,
        };
        let a = Rect::new(0.0, 0.0, 100.0, 100.0).to_path(0.1);
        let b = Rect::new(50.0, 0.0, 150.0, 100.0).to_path(0.1);
        let run = || {
            [
                engine.remove_overlap(&a),
                engine.union(&a, &b),
                engine.intersection(&a, &b),
                engine.difference(&a, &b),
            ]
        };

        let areas = run().map(|path| path.unwrap().area().round());
        assert_eq!(areas, [10_000.0, 15_000.0, 5_000.0, 5_000.0]);

        cancel.cancel();
        assert!(run().iter().all(Result::is_err));
    }
}
