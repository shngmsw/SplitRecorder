//! Turns stamped packets into one unbroken run of frames that starts at the take's origin.

use crate::resample::Resampler;
use crate::sound::{Batch, Channels, Packet};
use crate::time::{Frames, SAMPLE_RATE, Tick};

/// A larger difference between a packet's time and the timeline is a gap, not clock drift.
const GAP: f64 = SAMPLE_RATE as f64 * 0.040;
/// Clock drift is worked off over about this many seconds.
const CORRECTION_SECONDS: f64 = 10.0;
/// 0.1 %. Real sound cards are within a few hundredths of a percent, and speech at this
/// speed difference sounds the same.
const MAX_CORRECTION: f64 = 0.001;
const SMOOTHING_SECONDS: f64 = 2.0;

pub struct Aligner {
    channels: Channels,
    origin: Tick,
    written: u64,
    stamps: Stamps,
    resampler: Resampler,
    /// How far the timeline is behind the device clock, smoothed, in frames.
    lag: f64,
}

impl Aligner {
    pub fn new(channels: Channels, origin: Tick) -> Self {
        Self {
            channels,
            origin,
            written: 0,
            stamps: Stamps::Device,
            resampler: Resampler::new(channels),
            lag: 0.0,
        }
    }

    /// Frames handed out so far.
    pub fn written(&self) -> Frames {
        Frames::new(self.written)
    }

    pub fn push(&mut self, batch: &Batch, out: &mut Vec<f32>) {
        let total: u64 = batch.packets.iter().map(|p| p.frames().get()).sum();
        let mut before = 0;
        for packet in &batch.packets {
            let estimate = batch.read_at.minus(Frames::new(total - before));
            before += packet.frames().get();
            if packet.channels() == self.channels && packet.frames() > Frames::ZERO {
                let start = self.stamps.resolve(packet.device_time(), estimate);
                self.place(start.frames_since(self.origin), packet, out);
            }
        }
    }

    fn place(&mut self, start: i64, packet: &Packet, out: &mut Vec<f32>) {
        let mut samples = packet.samples();
        let next = self.written as f64 + self.resampler.pending();
        let lag = start as f64 - next;
        if lag > GAP || (self.written == 0 && self.resampler.pending() == 0.0 && lag > 0.0) {
            self.silence_until(Frames::new(start.max(0) as u64), out);
        } else if lag < -GAP || start < 0 {
            let late = (-lag).round() as usize * self.channels.count();
            samples = samples.get(late..).unwrap_or_default();
            self.lag = 0.0;
        } else {
            let weight = 1.0
                - (-(packet.frames().get() as f64) / (SMOOTHING_SECONDS * f64::from(SAMPLE_RATE)))
                    .exp();
            self.lag += (lag - self.lag) * weight;
        }
        let correction = (self.lag / (CORRECTION_SECONDS * f64::from(SAMPLE_RATE)))
            .clamp(-MAX_CORRECTION, MAX_CORRECTION);
        let before = out.len();
        self.resampler.push(samples, 1.0 - correction, out);
        self.count(out.len() - before);
    }

    /// Moves the timeline to `target` when it is not there yet.
    pub fn silence_until(&mut self, target: Frames, out: &mut Vec<f32>) {
        let before = out.len();
        if self.resampler.pending() > 0.0 {
            self.resampler.flush(out);
        }
        self.count(out.len() - before);
        let missing = target.get().saturating_sub(self.written);
        out.resize(out.len() + missing as usize * self.channels.count(), 0.0);
        self.written += missing;
        self.lag = 0.0;
    }

    fn count(&mut self, samples: usize) {
        self.written += (samples / self.channels.count()) as u64;
    }
}

/// Which clock a track's packets are placed by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stamps {
    Device,
    /// The device's times made no sense once, so they are not used again in this take.
    Arrival,
}

impl Stamps {
    fn resolve(&mut self, device: Option<Tick>, estimate: Tick) -> Tick {
        const LATENCY: Frames = Frames::from_millis(500);
        const SLACK: Frames = Frames::from_millis(50);
        if let (Stamps::Device, Some(time)) = (*self, device) {
            let behind = estimate.frames_since(time);
            if behind <= LATENCY.get() as i64 && behind >= -(SLACK.get() as i64) {
                return time;
            }
            *self = Stamps::Arrival;
        }
        estimate
    }
}
