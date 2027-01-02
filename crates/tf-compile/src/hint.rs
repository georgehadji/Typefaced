//! Hinting with ttfautohint, a separate program that runs once per font (ADR-0018).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use tf_ports::{HintOptions, Hinter, PortError};
use write_fonts::read::{FontRef, types::Tag};

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);
const POLL_INTERVAL: Duration = Duration::from_millis(10);
/// How much of the tool's output is read.
const MAX_OUTPUT_BYTES: u64 = 4096;

/// The [`Hinter`] of the app: the ttfautohint program at a configured path. It is never
/// looked up in `PATH`.
#[derive(Clone, Debug)]
pub struct Ttfautohint {
    program: PathBuf,
    timeout: Duration,
}

/// What a finished run left behind.
struct Run {
    status: ExitStatus,
    stdout: String,
    stderr: String,
}

impl Ttfautohint {
    /// The program at `program`. Nothing is checked until it runs.
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// Stops the program when it runs longer than `timeout` (two minutes unless set).
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Runs the program in `folder` with `args`, without a shell, and waits for it.
    fn run(&self, folder: &Path, args: &[String]) -> Result<Run, PortError> {
        // The program runs in another folder, so a relative path would change its meaning.
        let program = std::path::absolute(&self.program)
            .map_err(|e| failed(format!("its path is not usable: {e}")))?;
        if !program.is_file() {
            return Err(PortError::new(
                "E_TOOL_MISSING",
                format!("ttfautohint is not at '{}'", program.display()),
            ));
        }
        // Files, not pipes: a full pipe would block the program.
        let scratch = || tempfile::tempfile().map_err(|e| failed(format!("no scratch file: {e}")));
        let (mut stdout, mut stderr) = (scratch()?, scratch()?);
        let share = |file: &File| {
            file.try_clone()
                .map_err(|e| failed(format!("no scratch file: {e}")))
        };
        let mut command = Command::new(&program);
        command
            .args(args)
            .current_dir(folder)
            .stdin(Stdio::null())
            .stdout(share(&stdout)?)
            .stderr(share(&stderr)?);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            /// No console window flashes up behind the app.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command
            .spawn()
            .map_err(|e| failed(format!("it cannot start: {e}")))?;
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if start.elapsed() < self.timeout => std::thread::sleep(POLL_INTERVAL),
                result => {
                    // The process may have ended by itself in the meantime.
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(failed(match result {
                        Err(e) => format!("waiting for it failed: {e}"),
                        Ok(_) => format!("it did not finish within {:?}", self.timeout),
                    }));
                }
            }
        };
        Ok(Run {
            status,
            stdout: read_start(&mut stdout),
            stderr: read_start(&mut stderr),
        })
    }
}

impl Hinter for Ttfautohint {
    fn hint_ttf(&self, ttf: &[u8], options: &HintOptions) -> Result<Vec<u8>, PortError> {
        check_static_ttf(ttf)?;
        let io = |e: std::io::Error| failed(format!("its files are not usable: {e}"));
        let folder = tempfile::tempdir().map_err(io)?;
        std::fs::write(folder.path().join("in.ttf"), ttf).map_err(io)?;
        let run = self.run(folder.path(), &arguments(options))?;
        if !run.status.success() {
            return Err(failed(format!("{}: {}", run.status, run.stderr)));
        }
        let hinted = std::fs::read(folder.path().join("out.ttf")).map_err(io)?;
        check_static_ttf(&hinted)?;
        Ok(hinted)
    }

    fn version(&self) -> String {
        let run = tempfile::tempdir()
            .map_err(|e| failed(e.to_string()))
            .and_then(|folder| self.run(folder.path(), &["--version".to_owned()]));
        match run {
            Ok(run) if run.status.success() => {
                run.stdout.lines().next().unwrap_or_default().to_owned()
            }
            Ok(run) => format!("unknown version ({})", run.status),
            Err(e) => format!("unknown version ({e})"),
        }
    }
}

/// The command line. The file names are relative to the program's folder, so no name of the
/// user's folders, which the Windows build may not be able to read, reaches it.
fn arguments(options: &HintOptions) -> [String; 6] {
    [
        format!("--hinting-range-min={}", options.range_min),
        format!("--hinting-range-max={}", options.range_max),
        format!("--hinting-limit={}", options.limit),
        // Without it, the tool adds its own name to the font's version text.
        "--no-info".to_owned(),
        "in.ttf".to_owned(),
        "out.ttf".to_owned(),
    ]
}

fn check_static_ttf(font: &[u8]) -> Result<(), PortError> {
    let font = FontRef::new(font).map_err(|e| failed(format!("not a font: {e}")))?;
    if font.table_data(Tag::new(b"fvar")).is_some() {
        return Err(failed("a variable font cannot be hinted"));
    }
    match font.table_data(Tag::new(b"glyf")) {
        Some(_) => Ok(()),
        None => Err(failed("only a font with TrueType outlines can be hinted")),
    }
}

fn failed(reason: impl std::fmt::Display) -> PortError {
    PortError::new("E_HINTING_FAILED", format!("ttfautohint: {reason}"))
}

/// The first part of what the program wrote; empty when it cannot be read.
fn read_start(file: &mut File) -> String {
    let mut bytes = Vec::new();
    let read = file
        .seek(SeekFrom::Start(0))
        .and_then(|_| file.take(MAX_OUTPUT_BYTES).read_to_end(&mut bytes));
    match read {
        Ok(_) => String::from_utf8_lossy(&bytes).trim().to_owned(),
        Err(_) => String::new(),
    }
}
