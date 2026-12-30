//! Goes through a take from its beginning to its end and picks out what is speech.

use std::path::Path;
use std::time::{Duration, Instant};

use recorder_core::Track;
use recorder_core::saved::{Saved, Voice};
use recorder_core::speech::{SPEECH_RATE, Speech};
use recorder_core::speed::Processor;
use recorder_core::transcript;
use recorder_words as words;
use sherpa_onnx::VoiceActivityDetector;

use crate::Outcome;
use crate::engine::{Engine, WINDOW, ears};
use crate::pieces::{Piece, Pieces};

/// A GPU may have to get ready first, once after each update of its driver.
const GETTING_READY: Duration = Duration::from_secs(120);
/// How much of each track is searched for speech to measure with.
const SEARCHED: u64 = 300 * SPEECH_RATE as u64;

/// What the listener wants after a piece.
#[derive(PartialEq, Eq)]
enum Then {
    GoOn,
    Enough,
}

pub fn write(processor: Processor, model: &Path, dir: &Path) -> Outcome<()> {
    let mut engine = Engine::load(model, processor)?;
    let mut lines = Vec::new();
    let progress = |done| println!("{done:.4}");
    listen(model, dir, u64::MAX, progress, |track, piece| {
        lines.extend(engine.write_down(&piece, track)?);
        Ok(Then::GoOn)
    })?;
    if !transcript::save(dir, lines)? {
        println!("{}", transcript::NO_SPEECH);
    }
    Ok(())
}

/// Prints how many seconds of speech there were, how long it took to write them down, and the
/// text. Fails when that takes longer than `limit`.
pub fn measure(
    processor: Processor,
    model: &Path,
    dir: &Path,
    wanted: f64,
    limit: f64,
) -> Outcome<()> {
    let mut engine = Engine::load(model, processor)?;
    let mut pieces = Vec::new();
    let mut speech = 0.0;
    listen(
        model,
        dir,
        SEARCHED,
        |_| {},
        |track, piece| {
            speech += piece.samples.len() as f64 / f64::from(SPEECH_RATE);
            pieces.push((track, piece));
            Ok(if speech < wanted {
                Then::GoOn
            } else {
                Then::Enough
            })
        },
    )?;
    if let Some((track, piece)) = pieces.first() {
        let (done, ready) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            if ready.recv_timeout(GETTING_READY) == Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            {
                std::process::exit(1);
            }
        });
        engine.write_down(piece, *track)?;
        drop(done);
    }
    let started = Instant::now();
    let mut text = String::new();
    for (track, piece) in &pieces {
        for line in engine.write_down(piece, *track)? {
            text.push_str(&line.text);
        }
        if started.elapsed().as_secs_f64() > limit {
            return Err("slower than the CPU".into());
        }
    }
    println!("{speech}\n{}\n{text}", started.elapsed().as_secs_f64());
    Ok(())
}

/// Tells of each piece of speech, one track after the other. `Enough` ends the track.
fn listen(
    model: &Path,
    dir: &Path,
    until: u64,
    progress: impl Fn(f64),
    mut tell: impl FnMut(Track, Piece) -> Outcome<Then>,
) -> Outcome<()> {
    let take = Saved::read(dir)?.ok_or(words::NO_FILES)?;
    let files = recorder_capture::files();
    let mut voices = Vec::new();
    for track in Track::ALL {
        voices.push((track, Speech::open(&take, Voice::Track(track), &files)?));
    }
    let whole: u64 = voices.iter().map(|(_, speech)| speech.length()).sum();
    let mut before = 0;
    for (track, speech) in voices {
        let length = speech.length();
        let progress = |read| progress((before + read) as f64 / whole.max(1) as f64);
        let ears = ears(model)?;
        one_track(speech, &ears, until, progress, |piece| tell(track, piece))?;
        before += length;
    }
    Ok(())
}

fn one_track(
    mut speech: Speech,
    ears: &VoiceActivityDetector,
    until: u64,
    progress: impl Fn(u64),
    mut tell: impl FnMut(Piece) -> Outcome<Then>,
) -> Outcome<()> {
    let mut pieces = Pieces::default();
    let mut samples = Vec::new();
    let mut done = 0;
    loop {
        let before = samples.len();
        if done < until {
            speech.read(&mut samples)?;
        }
        let read = samples.len() - before;
        let ended = read == 0;
        if ended {
            samples.resize(samples.len().next_multiple_of(WINDOW), 0.0);
        }
        let (windows, rest) = samples.as_chunks::<WINDOW>();
        for window in windows {
            ears.accept_waveform(window);
            pieces.hear(window);
        }
        samples = rest.to_vec();
        if ended {
            ears.flush();
        }
        while let Some(speech) = ears.front() {
            let start = speech.start().max(0) as u64;
            let piece = pieces.add(start..start + speech.n().max(0) as u64);
            ears.pop();
            if let Some(piece) = piece
                && tell(piece)? == Then::Enough
            {
                return Ok(());
            }
        }
        if ended {
            break;
        }
        if !ears.detected()
            && let Some(piece) = pieces.quiet()
            && tell(piece)? == Then::Enough
        {
            return Ok(());
        }
        done += read as u64;
        progress(done);
    }
    if let Some(piece) = pieces.end() {
        tell(piece)?;
    }
    Ok(())
}
