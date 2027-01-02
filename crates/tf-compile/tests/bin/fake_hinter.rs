//! Stands in for ttfautohint in the tests. The value of `--hinting-limit` picks what it does.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["--version"] {
        println!("ttfautohint 0.0 (fake)\nmore lines");
        return ExitCode::SUCCESS;
    }
    let limit = args
        .iter()
        .find_map(|arg| arg.strip_prefix("--hinting-limit="));
    let result = match limit {
        Some("1") => {
            eprintln!("args: {}", args.join(" "));
            return ExitCode::from(3);
        }
        Some("2") => {
            std::thread::sleep(std::time::Duration::from_secs(60));
            Ok(())
        }
        Some("3") => std::fs::write("out.ttf", "not a font"),
        // Writes nothing at all.
        Some("4") => Ok(()),
        // More than a pipe holds.
        Some("5") => {
            eprintln!("{}", "x".repeat(1 << 20));
            return ExitCode::FAILURE;
        }
        _ => std::fs::copy("in.ttf", "out.ttf").map(drop),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
