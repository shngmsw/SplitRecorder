//! One recording: a folder with one file per track, all starting together and equally long.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::Track;
use crate::align::Aligner;
use crate::sound::Batch;
use crate::time::{Frames, SAMPLE_RATE, Tick};
use crate::wav::{BYTES_PER_SAMPLE, TrackFile};

/// 3 hours of 24-bit stereo is 3.1 GB, under the 4 GB limit of a WAV file.
pub const PART_LENGTH: Frames = Frames::from_millis(3 * 60 * 60 * 1_000);
/// A track with no sound for this long is filled with silence up to `IDLE_MARGIN` ago.
const IDLE_AFTER: Frames = Frames::from_millis(1_500);
const IDLE_MARGIN: Frames = Frames::from_millis(1_000);

/// How long a take can get before it has used up `free` bytes.
pub fn length_that_fits(free: u64) -> Duration {
    let samples: usize = Track::ALL
        .map(|track| track.channels().count())
        .iter()
        .sum();
    let per_second = u64::from(SAMPLE_RATE) * u64::from(BYTES_PER_SAMPLE) * samples as u64;
    Duration::from_secs(free / per_second)
}

pub struct Take {
    origin: Tick,
    mic: Lane,
    pc: Lane,
}

struct Lane {
    aligner: Aligner,
    file: TrackFile,
    scratch: Vec<f32>,
}

impl Lane {
    fn create(
        dir: &Path,
        track: Track,
        origin: Tick,
        part_length: Frames,
    ) -> Result<Self, hound::Error> {
        Ok(Self {
            aligner: Aligner::new(track.channels(), origin),
            file: TrackFile::create(dir, track, part_length)?,
            scratch: Vec::new(),
        })
    }

    fn push(&mut self, batch: &Batch) -> Result<(), hound::Error> {
        self.scratch.clear();
        self.aligner.push(batch, &mut self.scratch);
        self.file.write(&self.scratch)
    }

    fn silence_until(&mut self, end: Frames) -> Result<(), hound::Error> {
        self.scratch.clear();
        self.aligner.silence_until(end, &mut self.scratch);
        self.file.write(&self.scratch)
    }
}

#[derive(Debug)]
pub struct Finished {
    pub length: Frames,
    pub mic: Vec<PathBuf>,
    pub pc: Vec<PathBuf>,
}

impl Take {
    pub fn create(dir: &Path, origin: Tick, part_length: Frames) -> Result<Self, hound::Error> {
        Ok(Self {
            origin,
            mic: Lane::create(dir, Track::Mic, origin, part_length)?,
            pc: Lane::create(dir, Track::Pc, origin, part_length)?,
        })
    }

    pub fn push(&mut self, track: Track, batch: &Batch) -> Result<(), hound::Error> {
        match track {
            Track::Mic => self.mic.push(batch),
            Track::Pc => self.pc.push(batch),
        }
    }

    /// Keeps quiet tracks growing, so a crash leaves files that still line up.
    pub fn fill_idle(&mut self, now: Tick) -> Result<(), hound::Error> {
        let now = self.position(now);
        for lane in [&mut self.mic, &mut self.pc] {
            if lane.aligner.written() + IDLE_AFTER < now {
                lane.silence_until(now.saturating_sub(IDLE_MARGIN))?;
            }
        }
        Ok(())
    }

    pub fn finish(mut self, end: Tick) -> Result<Finished, hound::Error> {
        let mut length = self.position(end);
        for lane in [&mut self.mic, &mut self.pc] {
            // Lets the aligner give up what it still holds before the lengths are compared.
            lane.silence_until(Frames::ZERO)?;
            length = length.max(lane.aligner.written());
        }
        self.mic.silence_until(length)?;
        self.pc.silence_until(length)?;
        Ok(Finished {
            length,
            mic: self.mic.file.finish()?,
            pc: self.pc.file.finish()?,
        })
    }

    fn position(&self, tick: Tick) -> Frames {
        Frames::new(u64::try_from(tick.frames_since(self.origin)).unwrap_or(0))
    }
}
