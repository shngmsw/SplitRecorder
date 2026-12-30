//! Pretend sound cards, for tests and for trying the app without recording anything real.

use std::time::{Duration, Instant};

use crate::Track;
use crate::recorder::{CaptureError, Inputs, Source, Stream};
use crate::sound::{Batch, Channels, Packet};
use crate::time::{Clock, Frames, SAMPLE_RATE, Tick};

/// Time since the process first asked.
#[derive(Clone, Copy)]
pub struct DemoClock(Instant);

impl Default for DemoClock {
    fn default() -> Self {
        Self(Instant::now())
    }
}

impl Clock for DemoClock {
    fn now(&self) -> Tick {
        Tick::from_hns(1_000_000_000).plus(self.0.elapsed())
    }
}

impl DemoClock {
    /// A low tone as the microphone and a high one as the PC.
    pub fn inputs(self) -> Inputs {
        let tone = |track: Track, hz| {
            Box::new(DemoSource {
                clock: self,
                channels: track.channels(),
                hz,
            })
        };
        Inputs {
            mic: tone(Track::Mic, 220.0),
            pc: tone(Track::Pc, 880.0),
        }
    }
}

/// Plays a tone that swells once a second.
pub struct DemoSource {
    pub clock: DemoClock,
    pub channels: Channels,
    pub hz: f64,
}

struct DemoStream {
    clock: DemoClock,
    channels: Channels,
    hz: f64,
    opened: Tick,
    sent: u64,
}

impl Source for DemoSource {
    fn open(&self) -> Result<Box<dyn Stream>, CaptureError> {
        Ok(Box::new(DemoStream {
            clock: self.clock,
            channels: self.channels,
            hz: self.hz,
            opened: self.clock.now(),
            sent: 0,
        }))
    }
}

impl Stream for DemoStream {
    fn read(&mut self) -> Result<Batch, CaptureError> {
        std::thread::sleep(Duration::from_millis(10));
        let read_at = self.clock.now();
        let ready = u64::try_from(read_at.frames_since(self.opened)).unwrap_or(0);
        let samples = (self.sent..ready)
            .flat_map(|n| {
                let t = n as f64 / f64::from(SAMPLE_RATE);
                let swell = (t * std::f64::consts::PI).sin().powi(2) * 0.3;
                let sample = (t * self.hz * std::f64::consts::TAU).sin() * swell;
                std::iter::repeat_n(sample as f32, self.channels.count())
            })
            .collect();
        let start = read_at.minus(Frames::new(ready - self.sent));
        self.sent = ready;
        Ok(Batch {
            read_at,
            packets: vec![Packet::new(Some(start), self.channels, samples)],
        })
    }
}
