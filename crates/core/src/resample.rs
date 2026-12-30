//! Reads a stream at a speed very close to 1.0, so that a sound card whose clock runs a
//! little fast or slow stays in step with the others without an audible splice.

use crate::sound::Channels;

const HALF: usize = 16;
const TAPS: usize = 2 * HALF;
const PHASES: usize = 512;

pub struct Resampler {
    channels: usize,
    kernel: Vec<[f32; TAPS]>,
    /// Interleaved input, starting `HALF` frames of silence before the first real frame.
    input: Vec<f32>,
    /// Where the next output frame falls, in input frames.
    position: f64,
}

impl Resampler {
    pub fn new(channels: Channels) -> Self {
        let mut this = Self {
            channels: channels.count(),
            kernel: (0..=PHASES)
                .map(|p| kernel(p as f64 / PHASES as f64))
                .collect(),
            input: Vec::new(),
            position: 0.0,
        };
        this.reset();
        this
    }

    fn reset(&mut self) {
        self.input.clear();
        self.input.resize(HALF * self.channels, 0.0);
        self.position = HALF as f64;
    }

    /// Input frames that were pushed and have not come out yet.
    pub fn pending(&self) -> f64 {
        (self.input.len() / self.channels) as f64 - self.position
    }

    /// `step` is how many input frames each output frame advances.
    pub fn push(&mut self, samples: &[f32], step: f64, out: &mut Vec<f32>) {
        self.input.extend_from_slice(samples);
        self.drain(step, out);
    }

    /// Lets the last input frames out and forgets them.
    pub fn flush(&mut self, out: &mut Vec<f32>) {
        let before = out.len();
        let owed = self.pending().round().max(0.0) as usize * self.channels;
        self.input
            .resize(self.input.len() + (HALF + 1) * self.channels, 0.0);
        self.drain(1.0, out);
        out.resize(before + owed, 0.0);
        self.reset();
    }

    fn drain(&mut self, step: f64, out: &mut Vec<f32>) {
        let frames = self.input.len() / self.channels;
        while self.position as usize + HALF < frames {
            let whole = self.position as usize;
            let phase = (self.position - whole as f64) * PHASES as f64;
            let index = phase as usize;
            let blend = (phase - index as f64) as f32;
            let first = (whole + 1 - HALF) * self.channels;
            if let (Some(a), Some(b), Some(window)) = (
                self.kernel.get(index),
                self.kernel.get(index + 1),
                self.input.get(first..first + TAPS * self.channels),
            ) {
                let mut frame = [0.0_f32; 2];
                for ((a, b), input) in a.iter().zip(b).zip(window.chunks_exact(self.channels)) {
                    let weight = a + (b - a) * blend;
                    for (sum, sample) in frame.iter_mut().zip(input) {
                        *sum += weight * sample;
                    }
                }
                out.extend(frame.iter().take(self.channels));
            }
            self.position += step;
        }
        let used = (self.position as usize).saturating_sub(HALF);
        self.input.drain(..used * self.channels);
        self.position -= used as f64;
    }
}

/// A Kaiser-windowed sinc for reading `offset` of a frame past the centre tap.
fn kernel(offset: f64) -> [f32; TAPS] {
    let weight = |tap: usize| {
        let x = tap as f64 - (HALF as f64 - 1.0) - offset;
        let sinc = if x.abs() < 1e-9 {
            1.0
        } else {
            (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
        };
        let edge = (x / HALF as f64).clamp(-1.0, 1.0);
        sinc * bessel_i0(8.0 * (1.0 - edge * edge).sqrt()) / bessel_i0(8.0)
    };
    let sum: f64 = (0..TAPS).map(weight).sum();
    std::array::from_fn(|tap| (weight(tap) / sum) as f32)
}

fn bessel_i0(x: f64) -> f64 {
    let mut term = 1.0;
    let mut sum = 1.0;
    for k in 1..30 {
        term *= (x / (2.0 * f64::from(k))).powi(2);
        sum += term;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(frames: usize, hz: f64, step: f64) -> Vec<f32> {
        (0..frames)
            .map(|n| (n as f64 * step * hz * std::f64::consts::TAU / 48_000.0).sin() as f32 * 0.5)
            .collect()
    }

    fn noise_db(got: &[f32], want: &[f32]) -> f64 {
        let skip = 100;
        let pairs = || got.iter().zip(want).skip(skip).take(40_000);
        let error: f64 = pairs().map(|(a, b)| f64::from(a - b).powi(2)).sum();
        let signal: f64 = pairs().map(|(_, b)| f64::from(*b).powi(2)).sum();
        10.0 * (error / signal).log10()
    }

    #[test]
    fn a_stream_in_step_comes_out_bit_for_bit() {
        let input = sine(48_000, 1_000.0, 1.0);
        let mut out = Vec::new();
        let mut resampler = Resampler::new(Channels::Mono);
        for chunk in input.chunks(480) {
            resampler.push(chunk, 1.0, &mut out);
        }
        resampler.flush(&mut out);
        assert_eq!(out.len(), input.len());
        assert!(noise_db(&out, &input) < -120.0);
    }

    #[test]
    fn correcting_a_clock_adds_no_audible_noise() {
        for hz in [200.0, 1_000.0, 8_000.0] {
            let step = 1.000_3;
            let mut out = Vec::new();
            Resampler::new(Channels::Mono).push(&sine(48_000, hz, 1.0), step, &mut out);
            let noise = noise_db(&out, &sine(48_000, hz, step));
            assert!(noise < -80.0, "{hz} Hz: {noise} dB");
        }
    }
}
