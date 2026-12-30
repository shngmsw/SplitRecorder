//! Writes down what is said in one take, then ends. The app starts it as a program of its own,
//! so that the memory it needs is free again afterwards and nothing it does can end a recording.
//!
//! The work itself is done by another start of the same program. A graphics driver can take a
//! program down with it, and then the CPU does the work instead.

mod choose;
mod engine;
mod listen;
mod pieces;
mod sentences;

use std::path::Path;
use std::process::ExitCode;

use recorder_core::speed::Processor;

const USAGE: &str = "usage:
  transcribe <folder of the model> <folder of the take> <auto | gpu | cpu>
  transcribe gpus
  transcribe compare <folder of the model> <folder of the take>";

type Outcome<T> = Result<T, Box<dyn std::error::Error>>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args.as_slice() {
        ["gpus"] => engine::gpus().map(|gpus| gpus.iter().for_each(|gpu| println!("{gpu}"))),
        ["compare", model, take] => choose::compare(Path::new(model), Path::new(take)),
        [choose::WRITE, processor, model, take] => with(processor, |processor| {
            std::thread::spawn(end_with_the_parent);
            listen::write(processor, Path::new(model), Path::new(take))
        }),
        [choose::MEASURE, processor, model, take, speech, limit] => with(processor, |processor| {
            std::thread::spawn(end_with_the_parent);
            let (speech, limit) = (speech.parse()?, limit.parse()?);
            listen::measure(processor, Path::new(model), Path::new(take), speech, limit)
        }),
        [model, take, wanted] => {
            std::thread::spawn(end_with_the_parent);
            let wanted = Processor::from_id(wanted);
            choose::transcribe(Path::new(model), Path::new(take), wanted)
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn with(processor: &str, work: impl FnOnce(Processor) -> Outcome<()>) -> Outcome<()> {
    work(Processor::from_id(processor).ok_or(USAGE)?)
}

/// Whoever started this holds the other end of the input. It closes when they stop this work or
/// end themselves.
fn end_with_the_parent() {
    std::io::copy(&mut std::io::stdin(), &mut std::io::sink()).ok();
    std::process::exit(1);
}
