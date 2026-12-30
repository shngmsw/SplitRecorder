//! One voice of a take as speech recognition wants it: 16,000 samples a second, one channel.

use std::sync::LazyLock;

use crate::file::{FULL_SCALE, FileError, Files, Reader};
use crate::saved::{Saved, Voice};
use crate::time::SAMPLE_RATE;

pub const SPEECH_RATE: u32 = SAMPLE_RATE / STEP as u32;
const STEP: usize = 3;
const HALF: usize = 48;
const TAPS: usize = 2 * HALF + 1;
/// Of the sampling rate. What lies above 8,000 Hz would fold back into the speech.
const CUTOFF: f64 = 7_400.0 / SAMPLE_RATE as f64;
const BLOCK: usize = 48_000;

/// Reads the parts of a voice one after the other, as if they were one file.
pub struct Speech {
    parts: std::vec::IntoIter<Box<dyn Reader>>,
    now: Option<Box<dyn Reader>>,
    length: u64,
    block: Vec<i32>,
    filter: Down,
    ended: bool,
}

impl Speech {
    pub fn open(take: &Saved, voice: Voice, files: &Files) -> Result<Self, FileError> {
        let parts = take
            .parts(voice)
            .into_iter()
            .map(|file| files.open(&file.path, file.format))
            .collect::<Result<Vec<_>, _>>()?;
        let length = parts.iter().map(|part| part.length().get()).sum();
        let mut parts = parts.into_iter();
        Ok(Self {
            now: parts.next(),
            parts,
            length,
            block: Vec::new(),
            filter: Down::new(),
            ended: false,
        })
    }

    /// How many samples come out in all.
    pub fn length(&self) -> u64 {
        self.length.div_ceil(STEP as u64)
    }

    /// Adds about a second to `out`. Nothing is added at the end.
    pub fn read(&mut self, out: &mut Vec<f32>) -> Result<(), FileError> {
        while let Some(reader) = &mut self.now {
            self.block.clear();
            reader.read(BLOCK, &mut self.block)?;
            if self.block.is_empty() {
                self.now = self.parts.next();
                continue;
            }
            let channels = reader.channels().count();
            let scale = 1.0 / (FULL_SCALE as f32 * channels as f32);
            let mono = self
                .block
                .chunks_exact(channels)
                .map(|frame| frame.iter().map(|s| *s as f32).sum::<f32>() * scale);
            self.filter.push(mono, out);
            return Ok(());
        }
        if !std::mem::replace(&mut self.ended, true) {
            self.filter.push(std::iter::repeat_n(0.0, HALF), out);
        }
        Ok(())
    }
}

/// Takes every third sample, after everything too high for the new rate is gone.
struct Down {
    /// Starts `HALF` samples of silence before the first real one.
    input: Vec<f32>,
}

impl Down {
    fn new() -> Self {
        Self {
            input: vec![0.0; HALF],
        }
    }

    fn push(&mut self, samples: impl Iterator<Item = f32>, out: &mut Vec<f32>) {
        self.input.extend(samples);
        let mut used = 0;
        for window in self.input.windows(TAPS).step_by(STEP) {
            out.push(window.iter().zip(KERNEL.iter()).map(|(s, k)| s * k).sum());
            used += STEP;
        }
        self.input.drain(..used.min(self.input.len()));
    }
}

/// A sinc under a Blackman window.
static KERNEL: LazyLock<[f32; TAPS]> = LazyLock::new(|| {
    use std::f64::consts::{PI, TAU};
    let weight = |tap: usize| {
        let x = tap as f64 - HALF as f64;
        let sinc = if tap == HALF {
            2.0 * CUTOFF
        } else {
            (TAU * CUTOFF * x).sin() / (PI * x)
        };
        let turn = TAU * tap as f64 / (TAPS - 1) as f64;
        sinc * (0.42 - 0.5 * turn.cos() + 0.08 * (2.0 * turn).cos())
    };
    let sum: f64 = (0..TAPS).map(weight).sum();
    std::array::from_fn(|tap| (weight(tap) / sum) as f32)
});

#[cfg(test)]
mod tests {
    use super::*;

    fn loudness_after(hz: f64) -> f32 {
        let samples = (0..48_000).map(|n| (n as f64 * hz * std::f64::consts::TAU / 48_000.0).sin());
        let mut out = Vec::new();
        Down::new().push(samples.map(|s| s as f32), &mut out);
        let middle = out.iter().skip(1_000).take(8_000);
        (middle.map(|s| s * s).sum::<f32>() / 8_000.0 * 2.0).sqrt()
    }

    #[test]
    fn speech_stays_and_what_is_too_high_goes() {
        assert!((loudness_after(300.0) - 1.0).abs() < 0.01);
        assert!((loudness_after(5_000.0) - 1.0).abs() < 0.01);
        assert!(loudness_after(9_000.0) < 0.001);
        assert!(loudness_after(15_700.0) < 0.001);
    }
}
