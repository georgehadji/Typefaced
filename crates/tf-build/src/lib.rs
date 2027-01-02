//! `tf-build`: the export pipeline (implementation plan §5.13, M2 Step 7.1).
//!
//! An [`ExportRequest`] and a [`Font`](tf_model::Font) make an [`ExportPlan`]. The checks of
//! `tf-qa` validate it, and only a validated plan goes to [`Build::run`], which returns the
//! font files in memory. Compiler, hinter, WOFF2 and boolean engine are ports.
//!
//! The stages, for each output style: make the static font (an instance or a master), prepare
//! its outlines, compile, hint, pack. Every style is prepared before the first compile, so a
//! problem that shows only there still stops the build before the compiler runs.
//!
//! An unvalidated plan does not run:
//!
//! ```compile_fail,E0308
//! # use tf_build::{Build, CancelFlag, ExportProfile, ExportRequest};
//! # fn example<E: tf_geometry::BooleanEngine>(build: &Build<E>, font: &tf_model::Font) {
//! let plan = ExportRequest::new(ExportProfile::Web).plan(font);
//! build.run(plan, &CancelFlag::default(), &mut |_| {});
//! # }
//! ```
//!
//! ```no_run
//! # use tf_build::{Build, CancelFlag, ExportProfile, ExportRequest};
//! # fn example<E: tf_geometry::BooleanEngine>(build: &Build<E>, font: &tf_model::Font) {
//! let plan = ExportRequest::new(ExportProfile::Web).plan(font);
//! build.run(plan.validate().unwrap(), &CancelFlag::default(), &mut |_| {});
//! # }
//! ```

mod build;
mod error;
mod plan;
mod progress;

pub use build::{Build, Built, Format, Output};
pub use error::BuildError;
pub use plan::{Draft, ExportPlan, ExportRequest, Validated};
pub use progress::{CancelFlag, Progress, Stage};
pub use tf_commands::query::ExportProfile;
