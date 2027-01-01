//! `typefaced`, the headless command line (implementation plan §5.18; M1 Step 13). It is a
//! composition root: it gives an [`Engine`] the `tf-io` repository and reaches documents
//! only through engine calls and catalog commands (`doc.open`, `doc.saveAs`, `doc.close`,
//! `query.fontSummary`), never through `tf-io`'s load and save functions.
//!
//! - `typefaced info <path> [--json]`: family, units per em, glyph count, sources and axes.
//! - `typefaced convert <input> <output> [--force]`: the format follows the output's
//!   extension; `--force` replaces an existing output.
//!
//! Warnings of a load and a save go to the error stream, one per line; `--json` puts them in
//! its answer instead.
//!
//! Exit status: 0 on success, also with warnings or when the reader of the output stops early;
//! 1 on an engine error (printed with its code) or when the output cannot be written; 2 on bad
//! usage.
//! Packages are extracted under a folder in the system temp dir, deleted on exit. Save locks
//! go to the user's own state folder (see `lock_folder`), which every Typefaced program shares.

use std::ffi::OsString;
use std::fmt::{Display, Write as _};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use tf_commands::command::{DocClose, DocFormat, DocOpen, DocSaveAs};
use tf_commands::{Command, CommandError};
use tf_engine::{Created, Engine, Event, ExecCtx, MemoryJournal, Origin};
use tf_io::Repository;

const USAGE: &str = "usage: typefaced info <path> [--json]
       typefaced convert <input> <output> [--force]";

/// What a command did: its result, and what the user should know in both cases.
struct Report {
    result: Result<String, Failure>,
    warnings: Vec<String>,
}

enum Failure {
    Usage(String),
    Engine(CommandError),
}

impl From<Failure> for Report {
    fn from(failure: Failure) -> Self {
        Self {
            result: Err(failure),
            warnings: Vec::new(),
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    // The process id and the start time: a folder left by a killed run never collides.
    let started = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let work = std::env::temp_dir().join(format!("typefaced-cli-{}-{started}", std::process::id()));
    let report = run(&args, &work);
    let _ = std::fs::remove_dir_all(&work);
    for warning in &report.warnings {
        // A name from a font can hold a line break or a terminal's control codes.
        let line = warning.replace(char::is_control, " ");
        print_error(format_args!("warning: {line}"));
    }
    match report.result {
        Ok(text) => match print(&text) {
            Ok(()) => ExitCode::SUCCESS,
            // `typefaced info font.ufo | head -1`: the reader has what it wants.
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
            Err(error) => {
                print_error(format_args!(
                    "error: cannot write to the standard output: {error}"
                ));
                ExitCode::from(1)
            }
        },
        Err(Failure::Usage(message)) => {
            print_error(format_args!("{message}\n{USAGE}"));
            ExitCode::from(2)
        }
        Err(Failure::Engine(error)) => {
            print_error(format_args!("error {}: {}", error.code, error.message));
            ExitCode::from(1)
        }
    }
}

fn print(text: &str) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    stdout.write_all(text.as_bytes())?;
    stdout.flush()
}

/// Unlike `eprintln!`, does not panic when the error stream is closed: the exit status still
/// tells the result.
fn print_error(line: impl Display) {
    let _ = writeln!(io::stderr().lock(), "{line}");
}

fn run(args: &[OsString], work: &Path) -> Report {
    // The engine takes paths as text.
    let Some(args) = args
        .iter()
        .map(|arg| arg.to_str())
        .collect::<Option<Vec<_>>>()
    else {
        let broken = args.iter().filter(|arg| arg.to_str().is_none());
        let broken: Vec<_> = broken.map(|arg| arg.to_string_lossy()).collect();
        let message = format!("not valid Unicode: {}", broken.join(" "));
        return Failure::Usage(message).into();
    };
    match args[..] {
        ["info", path] => info(path, false, work),
        ["info", path, "--json"] | ["info", "--json", path] => info(path, true, work),
        ["convert", input, output] => convert(input, output, false, work),
        ["convert", input, output, "--force"] | ["convert", "--force", input, output] => {
            convert(input, output, true, work)
        }
        [] => Failure::Usage("no command given".into()).into(),
        _ => Failure::Usage(format!("unknown arguments: {}", args.join(" "))).into(),
    }
}

/// Where the user's Typefaced programs keep their save locks: `%LOCALAPPDATA%\Typefaced\locks`
/// on Windows, `~/Library/Application Support/Typefaced/locks` on macOS, and
/// `$XDG_STATE_HOME/typefaced/locks` (default `~/.local/state`) elsewhere.
fn lock_folder() -> Option<PathBuf> {
    // The XDG specification says to ignore a relative path; nor would it be one folder.
    let variable = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let home = || std::env::home_dir().filter(|path| path.is_absolute());
    if cfg!(windows) {
        Some(variable("LOCALAPPDATA")?.join("Typefaced").join("locks"))
    } else if cfg!(target_os = "macos") {
        Some(home()?.join("Library/Application Support/Typefaced/locks"))
    } else {
        let state = variable("XDG_STATE_HOME").or_else(|| Some(home()?.join(".local/state")))?;
        Some(state.join("typefaced/locks"))
    }
}

fn engine(work: &Path) -> Engine {
    let repository = Repository::new(work, lock_folder(), env!("CARGO_PKG_VERSION"));
    Engine::new().with_repository(Arc::new(repository))
}

/// `doc.open`, without a journal file (an in-memory store).
fn open(engine: &Engine, path: &str) -> Result<Created, Failure> {
    let command = Command::DocOpen(DocOpen {
        path: path.to_owned(),
    });
    engine
        .create(&command, Box::new(MemoryJournal::new()))
        .map_err(Failure::Engine)
}

fn info(path: &str, json: bool, work: &Path) -> Report {
    let created = match open(&engine(work), path) {
        Ok(created) => created,
        Err(failure) => return failure.into(),
    };
    if json {
        return Report {
            result: summary_json(&created),
            warnings: Vec::new(),
        };
    }
    Report {
        result: Ok(summary_text(&created)),
        warnings: created.warnings,
    }
}

fn summary_json(created: &Created) -> Result<String, Failure> {
    let summary = tf_engine::query::font_summary(&created.handle.snapshot());
    let value = serde_json::json!({
        "summary": summary,
        "warnings": created.warnings,
        "readOnly": created.read_only,
    });
    let text = serde_json::to_string_pretty(&value).map_err(|e| {
        Failure::Engine(CommandError::new(tf_commands::ErrorCode::Io, e.to_string()))
    })?;
    Ok(text + "\n")
}

fn summary_text(created: &Created) -> String {
    let summary = tf_engine::query::font_summary(&created.handle.snapshot());
    let mut out = String::new();
    let family = summary.family_name.as_deref().unwrap_or("-");
    let _ = writeln!(out, "family: {family}");
    if let Some(upm) = summary.units_per_em {
        let _ = writeln!(out, "units per em: {upm}");
    }
    let _ = writeln!(out, "glyphs: {}", summary.glyph_count);
    let _ = writeln!(out, "sources: {}", summary.sources.len());
    for source in &summary.sources {
        let default = if source.is_default { " (default)" } else { "" };
        let _ = writeln!(
            out,
            "  {}{default}: {} layers",
            source.name,
            source.layers.len()
        );
    }
    if summary.axes.is_empty() {
        let _ = writeln!(out, "axes: none");
    } else {
        let _ = writeln!(out, "axes: {}", summary.axes.len());
        for axis in &summary.axes {
            let _ = writeln!(
                out,
                "  {} {}: {} {} {}",
                axis.tag, axis.name, axis.minimum, axis.default, axis.maximum
            );
        }
    }
    if created.read_only {
        let _ = writeln!(out, "read-only: written by a newer version");
    }
    out
}

/// The format of an output path, by its extension.
fn format_of(path: &str) -> Option<DocFormat> {
    let extension = Path::new(path)
        .extension()?
        .to_string_lossy()
        .to_lowercase();
    match extension.as_str() {
        "ufo" => Some(DocFormat::Ufo),
        "designspace" => Some(DocFormat::Designspace),
        "typefaced" => Some(DocFormat::Typefaced),
        _ => None,
    }
}

fn convert(input: &str, output: &str, force: bool, work: &Path) -> Report {
    let Some(format) = format_of(output) else {
        return Failure::Usage(format!(
            "{output}: the output must end in .ufo, .designspace or .typefaced"
        ))
        .into();
    };
    let created = match open(&engine(work), input) {
        Ok(created) => created,
        Err(failure) => return failure.into(),
    };
    let mut warnings = created.warnings.clone();
    let result = save_copy(&created, format, output, force).map(|lost| {
        warnings.extend(lost);
        format!("{input} -> {output}\n")
    });
    Report { result, warnings }
}

/// `doc.saveAs`, then `doc.close`. Returns what the save left out.
fn save_copy(
    created: &Created,
    format: DocFormat,
    output: &str,
    force: bool,
) -> Result<Vec<String>, Failure> {
    let cli = ExecCtx::new(Origin::Cli, 0);
    let save_as = Command::DocSaveAs(DocSaveAs {
        format,
        path: output.to_owned(),
        overwrite: force,
    });
    let saved = created
        .handle
        .execute(&cli, &save_as)
        .map_err(Failure::Engine)?;
    let close = Command::DocClose(DocClose { discard: false });
    created
        .handle
        .execute(&cli, &close)
        .map_err(Failure::Engine)?;
    let lost = saved.events.into_iter().filter_map(|event| match event {
        Event::Warning { message } => Some(message),
        _ => None,
    });
    Ok(lost.collect())
}
