use crate::time::{Frames, Tick};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channels {
    Mono,
    Stereo,
}

impl Channels {
    pub const fn count(self) -> usize {
        match self {
            Channels::Mono => 1,
            Channels::Stereo => 2,
        }
    }
}

/// Interleaved samples at [`crate::time::SAMPLE_RATE`], always a whole number of frames.
#[derive(Clone, Debug)]
pub struct Packet {
    /// When the device captured the first frame, if the device said so.
    device_time: Option<Tick>,
    channels: Channels,
    samples: Vec<f32>,
}

impl Packet {
    pub fn new(device_time: Option<Tick>, channels: Channels, mut samples: Vec<f32>) -> Self {
        samples.truncate(samples.len() - samples.len() % channels.count());
        Self {
            device_time,
            channels,
            samples,
        }
    }

    pub fn device_time(&self) -> Option<Tick> {
        self.device_time
    }

    pub fn channels(&self) -> Channels {
        self.channels
    }

    pub fn samples(&self) -> &[f32] {
        &self.samples
    }

    pub fn frames(&self) -> Frames {
        Frames::new((self.samples.len() / self.channels.count()) as u64)
    }
}

/// Every packet a device had ready at `read_at`. The last frame was captured just before it.
#[derive(Clone, Debug)]
pub struct Batch {
    pub read_at: Tick,
    pub packets: Vec<Packet>,
}
