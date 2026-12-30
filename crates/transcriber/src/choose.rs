//! Decides whether the CPU or the GPU does the work, and has the CPU do it when the GPU fails.

use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};

use recorder_core::speed::{Processor, Run, Speed, likeness};
use recorder_core::transcript;
use recorder_words as words;

use crate::Outcome;

pub const WRITE: &str = "write";
pub const MEASURE: &str = "measure";

/// Seconds of speech. Long enough to tell the two apart, short enough to wait for.
const SAMPLE: f64 = 30.0;
/// With less than this, both are done before anything can be told.
const TOO_SHORT: f64 = 5.0;
/// What someone who asks for a comparison is ready to wait for.
const LONG_SAMPLE: f64 = 300.0;

pub fn transcribe(model: &Path, take: &Path, wanted: Option<Processor>) -> Outcome<()> {
    // A PC without a GPU never loads what only GPUs need.
    let gpu = match wanted {
        Some(Processor::Cpu) => None,
        Some(Processor::Gpu) | None => first_gpu(),
    };
    let Some(gpu) = gpu else {
        write(Processor::Cpu, model, take)?;
        return Ok(());
    };
    let processor = wanted.unwrap_or_else(|| recommended(&gpu, model, take));
    // A GPU that hears nothing may be a broken one, so the CPU listens too.
    let done = processor == Processor::Gpu
        && matches!(write(Processor::Gpu, model, take), Ok(Heard::Speech));
    if !done {
        let heard = write(Processor::Cpu, model, take)?;
        if processor == Processor::Gpu && heard == Heard::Speech {
            // The take was fine, so it was the GPU.
            Speed::failed(&gpu).save(model)?;
        }
    }
    Ok(())
}

/// Shows both, for finding out how much a GPU helps.
pub fn compare(model: &Path, take: &Path) -> Outcome<()> {
    let measured = measure(Processor::Cpu, model, take, LONG_SAMPLE, f64::INFINITY)?;
    let (speech, on_cpu) = measured;
    println!("speech  {speech:.1} s");
    println!("CPU     {:.2} s", on_cpu.seconds);
    let Some(gpu) = first_gpu() else {
        println!("GPU     none");
        return Ok(());
    };
    match measure(Processor::Gpu, model, take, LONG_SAMPLE, f64::INFINITY) {
        Ok((_, on_gpu)) => {
            println!("GPU     {:.2} s  ({gpu})", on_gpu.seconds);
            println!("faster  {:.1} times", on_cpu.seconds / on_gpu.seconds);
            let alike = likeness(&on_cpu.text, &on_gpu.text) * 100.0;
            println!("alike   {alike:.0} %");
        }
        Err(error) => println!("GPU     {error}  ({gpu})"),
    }
    Ok(())
}

fn recommended(gpu: &str, model: &Path, take: &Path) -> Processor {
    if let Some(known) = Speed::read(model).filter(|known| known.gpu == gpu) {
        return known.recommended;
    }
    let Ok((speech, on_cpu)) = measure(Processor::Cpu, model, take, SAMPLE, f64::INFINITY) else {
        return Processor::Cpu;
    };
    if speech < TOO_SHORT {
        return Processor::Cpu;
    }
    // Once it has taken as long as the CPU, it has lost.
    let on_gpu = measure(Processor::Gpu, model, take, SAMPLE, on_cpu.seconds).ok();
    let speed = Speed::compare(gpu, &on_cpu, on_gpu.as_ref().map(|(_, run)| run));
    // Measured again next time when it cannot be kept.
    speed.save(model).ok();
    speed.recommended
}

fn first_gpu() -> Option<String> {
    run(&["gpus".as_ref()], |_| {})
        .ok()?
        .lines()
        .next()
        .map(str::to_owned)
}

#[derive(PartialEq, Eq)]
enum Heard {
    Speech,
    Nothing,
}

fn write(processor: Processor, model: &Path, take: &Path) -> Outcome<Heard> {
    let args = [WRITE.as_ref(), processor.id().as_ref(), model, take];
    // The app shows which one it is, and draws its progress from the lines that follow.
    println!("{}", processor.id());
    let said = run(&args, |line| println!("{line}"))?;
    if said.lines().last() == Some(transcript::NO_SPEECH) {
        return Ok(Heard::Nothing);
    }
    // A process that a driver took down can still claim that all went well.
    transcript::of(take).ok_or(words::CANNOT_MAKE_FILE)?;
    Ok(Heard::Speech)
}

/// Returns how many seconds of speech it was, too.
fn measure(
    processor: Processor,
    model: &Path,
    take: &Path,
    speech: f64,
    limit: f64,
) -> Outcome<(f64, Run)> {
    let (speech, limit) = (speech.to_string(), limit.to_string());
    let args = [
        MEASURE.as_ref(),
        processor.id().as_ref(),
        model,
        take,
        speech.as_ref(),
        limit.as_ref(),
    ];
    let said = run(&args, |_| {})?;
    let mut lines = said.lines();
    let mut number = || lines.next().and_then(|line| line.parse::<f64>().ok());
    let (speech, seconds) = number().zip(number()).ok_or("no answer")?;
    let text = lines.collect();
    Ok((speech, Run { seconds, text }))
}

/// Starts this program again and waits. The other one ends when this one does, because its
/// input closes then.
fn run(args: &[&Path], mut heard: impl FnMut(&str)) -> Outcome<String> {
    let mut child = Command::new(std::env::current_exe()?)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let _input = child.stdin.take();
    let mut errors = child.stderr.take();
    let complaint = std::thread::spawn(move || {
        let mut all = Vec::new();
        if let Some(errors) = &mut errors {
            errors.read_to_end(&mut all).ok();
        }
        // The libraries may have talked before.
        let all = String::from_utf8_lossy(&all);
        all.lines().last().unwrap_or_default().to_owned()
    });
    let mut said = String::new();
    let lines = child.stdout.take().map(|out| BufReader::new(out).lines());
    for line in lines.into_iter().flatten().map_while(Result::ok) {
        heard(&line);
        said.push_str(&line);
        said.push('\n');
    }
    let status = child.wait()?;
    let complaint = complaint.join().unwrap_or_default();
    if status.success() {
        return Ok(said);
    }
    // A program that crashed has nothing to say.
    Err(if complaint.is_empty() {
        status.to_string().into()
    } else {
        complaint.into()
    })
}
