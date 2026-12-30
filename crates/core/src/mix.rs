//! Adds up several devices, each with a clock of its own, into the sound of one track.

use std::collections::VecDeque;

use crate::align::Aligner;
use crate::sound::{Batch, Channels, Packet};
use crate::time::{Frames, Tick};

/// How long the mix waits for a device that is late. A silent device sends nothing at all.
const WAIT: Frames = Frames::from_millis(150);

pub struct Mix {
    channels: Channels,
    origin: Tick,
    parts: Vec<Part>,
    sent: Frames,
}

struct Part {
    aligner: Aligner,
    /// Where in the mix this device joined.
    start: Frames,
    waiting: VecDeque<f32>,
    scratch: Vec<f32>,
}

impl Mix {
    pub fn new(channels: Channels, origin: Tick) -> Self {
        Self {
            channels,
            origin,
            parts: Vec::new(),
            sent: Frames::ZERO,
        }
    }

    /// One more device, whose number is one higher than that of the last one.
    pub fn add(&mut self) {
        self.parts.push(Part {
            aligner: Aligner::new(self.channels, self.origin.plus(self.sent.duration())),
            start: self.sent,
            waiting: VecDeque::new(),
            scratch: Vec::new(),
        });
    }

    /// Every device after it moves down by one.
    pub fn remove(&mut self, device: usize) {
        if device < self.parts.len() {
            self.parts.remove(device);
        }
    }

    pub fn push(&mut self, device: usize, batch: &Batch) {
        if let Some(part) = self.parts.get_mut(device) {
            part.aligner.push(batch, &mut part.scratch);
            part.waiting.extend(part.scratch.drain(..));
        }
    }

    /// What is complete at `now`.
    pub fn take(&mut self, now: Tick) -> Batch {
        self.take_until(now, self.position(now).saturating_sub(WAIT))
    }

    /// Everything, for when no more will come.
    pub fn take_rest(&mut self, now: Tick) -> Batch {
        self.take_until(now, self.position(now))
    }

    fn take_until(&mut self, now: Tick, end: Frames) -> Batch {
        let frames = end.saturating_sub(self.sent);
        if frames == Frames::ZERO {
            return Batch {
                read_at: now,
                packets: Vec::new(),
            };
        }
        let mut sum = vec![0.0; frames.get() as usize * self.channels.count()];
        for part in &mut self.parts {
            let end = end.saturating_sub(part.start);
            part.aligner.silence_until(end, &mut part.scratch);
            part.waiting.extend(part.scratch.drain(..));
            let count = sum.len().min(part.waiting.len());
            for (sum, sample) in sum.iter_mut().zip(part.waiting.drain(..count)) {
                *sum += sample;
            }
        }
        let start = self.origin.plus(self.sent.duration());
        self.sent = end;
        Batch {
            read_at: now,
            packets: vec![Packet::new(Some(start), self.channels, sum)],
        }
    }

    fn position(&self, tick: Tick) -> Frames {
        Frames::new(u64::try_from(tick.frames_since(self.origin)).unwrap_or(0))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::time::SAMPLE_RATE;

    const ORIGIN: Tick = Tick::from_hns(77_000_000_000);

    fn at(millis: u64) -> Tick {
        ORIGIN.plus(Duration::from_millis(millis))
    }

    /// Ten milliseconds of one level, as a card that runs `extra` frames per second fast has it.
    fn sound(step: u64, extra: u64, level: f32) -> Batch {
        let rate = u64::from(SAMPLE_RATE) + extra;
        let frames = (step + 1) * rate / 100 - step * rate / 100;
        let samples = vec![level; frames as usize * 2];
        Batch {
            read_at: at(step * 10 + 10),
            packets: vec![Packet::new(Some(at(step * 10)), Channels::Stereo, samples)],
        }
    }

    fn left(batches: &[Batch]) -> Vec<f32> {
        let packets = batches.iter().flat_map(|batch| &batch.packets);
        packets
            .flat_map(|packet| packet.samples().iter().step_by(2).copied())
            .collect()
    }

    #[test]
    fn a_call_on_the_headset_joins_the_music_on_the_speaker() {
        let mut mix = Mix::new(Channels::Stereo, ORIGIN);
        mix.add();
        let mut out = Vec::new();
        for step in 0..1_000 {
            mix.push(0, &sound(step, 0, 0.25));
            // The headset is found at second 2, on a faster clock. It plays from second 3 to
            // second 6 and is unplugged at second 7.
            match step {
                200 => mix.add(),
                300..600 => mix.push(1, &sound(step, 5, 0.5)),
                700 => mix.remove(1),
                _ => {}
            }
            out.push(mix.take(at(step * 10 + 10)));
        }
        out.push(mix.take_rest(at(10_000)));
        let left = left(&out);
        assert_eq!(left.len(), 480_000);
        let near = |second: f64, level: f32| {
            let sample = left[(second * f64::from(SAMPLE_RATE)) as usize];
            assert!((sample - level).abs() < 0.01, "{second}: {sample}");
        };
        for (second, level) in [(1.0, 0.25), (2.99, 0.25), (3.01, 0.75), (4.5, 0.75)] {
            near(second, level);
        }
        for (second, level) in [(5.98, 0.75), (6.02, 0.25), (9.99, 0.25)] {
            near(second, level);
        }
    }

    #[test]
    fn nothing_is_sent_twice_or_left_out_between_reads() {
        let mut mix = Mix::new(Channels::Stereo, ORIGIN);
        mix.add();
        let mut next = 0;
        for step in 0..300 {
            mix.push(0, &sound(step, 0, 0.5));
            for packet in mix.take(at(step * 10 + 10)).packets {
                let start = packet.device_time().unwrap().frames_since(ORIGIN);
                assert!((start - next).abs() <= 1, "{start} after {next}");
                next += packet.frames().get() as i64;
            }
        }
        // It lags by the wait and no more.
        assert!((3 * 48_000 - 7_200 - 10..=3 * 48_000).contains(&next));
    }
}
