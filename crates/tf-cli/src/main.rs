//! `typefaced`, the headless command line (implementation plan §5.18; M1 Step 13). It is a
//! composition root: it gives an [`Engine`] the `tf-io` repository and reaches documents
//! only through engine calls and catalog commands (`doc.open`, `doc.saveAs`, `doc.close`,
//! `query.fontSummary`), never through `tf-io`'s load and save functions.
//!
//! - `typefaced info <path> [--json]`: family, units per em, glyph count, sources, axes and
//!   load warnings.
//! - `typefaced convert <input> <output> [--force]`: the format follows the output's
//!   extension; `--force` replaces an existing output.
//!
//! Exit status: 0 on success, 1 on an engine error (printed with its code), 2 on bad usage.
//! Packages are extracted under a folder in the system temp dir, deleted on exit. Save locks
//! go to the user's own state folder (see `lock_folder`), which every Typefaced program shares.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use tf_commands::command::{DocClose, DocFormat, DocOpen, DocSaveAs};
use tf_commands::{Command, CommandError};
use tf_engine::{Created, Engine, ExecCtx, MemoryJournal, Origin};
use tf_io::Repository;

const USAGE: &str = "usage: typefaced info <path> [--json]
       typefaced convert <input> <output> [--force]";

enum Failure {
    Usage(String),
    Engine(CommandError),
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // The process id and the start time: a folder left by a killed run never collides.
    let started = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let work = std::env::temp_dir().join(format!("typefaced-cli-{}-{started}", std::process::id()));
    let result = run(&args, &work);
    let _ = std::fs::remove_dir_all(&work);
    match result {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(Failure::Usage(message)) => {
            eprintln!("{message}\n{USAGE}");
            ExitCode::from(2)
        }
        Err(Failure::Engine(error)) => {
            eprintln!("error {}: {}", error.code, error.message);
            ExitCode::from(1)
        }
    }
}

fn run(args: &[String], work: &Path) -> Result<String, Failure> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["info", path] => info(path, false, work),
        ["info", path, "--json"] | ["info", "--json", path] => info(path, true, work),
        ["convert", input, output] => convert(input, output, false, work),
        ["convert", input, output, "--force"] | ["convert", "--force", input, output] => {
            convert(input, output, true, work)
        }
        [] => Err(Failure::Usage("no command given".into())),
        _ => Err(Failure::Usage(format!(
            "unknown arguments: {}",
            args.join(" ")
        ))),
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

fn info(path: &str, json: bool, work: &Path) -> Result<String, Failure> {
    let created = open(&engine(work), path)?;
    let summary = tf_engine::query::font_summary(&created.handle.snapshot());
    if json {
        let value = serde_json::json!({
            "summary": summary,
            "warnings": created.warnings,
            "readOnly": created.read_only,
        });
        let text = serde_json::to_string_pretty(&value).map_err(|e| {
            Failure::Engine(CommandError::new(tf_commands::ErrorCode::Io, e.to_string()))
        })?;
        return Ok(text + "\n");
    }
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
    for warning in &created.warnings {
        let _ = writeln!(out, "warning: {warning}");
    }
    Ok(out)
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

fn convert(input: &str, output: &str, force: bool, work: &Path) -> Result<String, Failure> {
    let format = format_of(output).ok_or_else(|| {
        Failure::Usage(format!(
            "{output}: the output must end in .ufo, .designspace or .typefaced"
        ))
    })?;
    let created = open(&engine(work), input)?;
    let cli = ExecCtx::new(Origin::Cli, 0);
    let save_as = Command::DocSaveAs(DocSaveAs {
        format,
        path: output.to_owned(),
        overwrite: force,
    });
    created
        .handle
        .execute(&cli, &save_as)
        .map_err(Failure::Engine)?;
    let close = Command::DocClose(DocClose { discard: false });
    created
        .handle
        .execute(&cli, &close)
        .map_err(Failure::Engine)?;
    Ok(format!("{input} -> {output}\n"))
}
