//! `tf-io`: the anti-corruption layer between norad 0.19.2 and `tf-model` (implementation
//! plan §5.17, ADR-0005). norad types never leave this crate.
//!
//! - [`load_ufo`] checks an untrusted UFO folder before norad parses it (size and count
//!   limits, paths that could leave the folder, links), then maps it to a [`tf_model::Font`]
//!   and a [`UfoSession`].
//! - [`save_ufo`] writes the model back through the session's shadow `norad::Font`, so glyph
//!   files and layer folders keep their names (gate G10), into a temporary sibling folder that
//!   then replaces the target, synced first.
//! - [`load_designspace`] and [`save_designspace`] do the same for a designspace and every UFO
//!   it names, as one model font; the designspace file keeps its loaded bytes unless the
//!   designspace changed (M1 deviation 19).
//! - [`load_package`] and [`save_package`] read and write a `.typefaced` package (a zip,
//!   gate G5): its entries are checked as untrusted input and extracted into a work folder
//!   the caller gives, then the project inside loads as above; a save is deterministic.
//! - Saving back where a project was loaded is incremental (M1 Step 12): nothing is written
//!   for an unchanged source, only the changed `.glif` files when only glyph layers changed;
//!   files another program changed since are not overwritten (`E_EXTERNAL_CHANGE`) unless
//!   the caller forces the save.
//! - [`Repository`] is how programs load and save: it holds a lock against other programs on
//!   the same computer meanwhile, and undoes an interrupted save before a load. The functions
//!   above take no lock.
//! - [`FileJournal`] keeps a document's command journal in a file (the `JournalStore` port
//!   of `tf-ports`, M1 Step 8).
//! - [`FolderSink`] writes the files of an export (the `OutputSink` port, M2 Step 7.2).
//! - Errors are [`IoError`]s with stable codes ([`IoError::code`]).
//!
//! Round-trip contract (gate G1, ADR-0005 amendment): for every UFO norad loads, the files
//! `save_ufo` writes are byte-identical to the files `norad::Font::save` writes for the same
//! input; a second load and save is a fixpoint; norad reads the output equal to the input.

mod atomic;
mod designspace;
mod error;
mod incremental;
mod journal;
mod limits;
mod lock;
mod losses;
mod mapping;
mod names;
mod package;
mod proposals;
mod repository;
mod scratch;
mod sink;
mod ufo;

pub use designspace::{DesignspaceSession, MAX_SOURCES, load_designspace, save_designspace};
pub use error::IoError;
pub use journal::FileJournal;
pub use limits::{
    MAX_FILE_BYTES, MAX_GLYPHS_PER_LAYER, MAX_UFO_BYTES, MAX_XML_DEPTH, check_name,
    check_relative_path,
};
pub use package::{
    FORMAT_VERSION, MAX_COMPRESSION_RATIO, MAX_ENTRY_NAME_BYTES, MAX_ENTRY_NAME_DEPTH,
    MAX_PACKAGE_BYTES, MAX_PACKAGE_ENTRIES, PackageSession, RATIO_FREE_BYTES, load_package,
    save_package,
};
pub use proposals::ProposalFolder;
pub use repository::Repository;
pub use scratch::write_scratch;
pub use sink::FolderSink;
pub use ufo::{UfoSession, load_ufo, save_ufo};
