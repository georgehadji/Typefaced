//! Compiles a `.ufo` or `.designspace` to TTF, or a `.ufo` to OTF when the output ends
//! in `.otf`, and prints the elapsed milliseconds. The third argument is a folder outside
//! the project that the feature code may include files from.
//!
//! `cargo run --release -p tf-compile --example compile -- <input> <output.ttf|output.otf>
//! [shared feature folder]`

use std::error::Error;
use std::path::PathBuf;
use std::time::Instant;

use tf_compile::{CompileOptions, compile_to_otf_with, compile_to_ttf_with};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let (Some(input), Some(output)) = (args.next(), args.next()) else {
        return Err(
            "usage: compile <input.ufo|input.designspace> <output.ttf|output.otf> \
                    [shared feature folder]"
                .into(),
        );
    };
    let (input, output) = (PathBuf::from(input), PathBuf::from(output));
    let options = CompileOptions {
        shared_features: args.next().map(PathBuf::from),
    };
    let is_otf = output
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("otf"));
    let started = Instant::now();
    let font = if is_otf {
        compile_to_otf_with(&input, &options)?
    } else {
        compile_to_ttf_with(&input, &options)?
    };
    let elapsed = started.elapsed();
    std::fs::write(output, font)?;
    println!("{}", elapsed.as_millis());
    Ok(())
}
