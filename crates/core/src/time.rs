use std::ops::Add;
use std::time::Duration;

pub const SAMPLE_RATE: u32 = 48_000;
const TICKS_PER_SECOND: i128 = 10_000_000;

/// A point on the one clock that every track shares, in 100 ns units.
/// On Windows this is the performance counter that WASAPI stamps packets with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Tick(u64);

impl Tick {
    pub const fn from_hns(hns: u64) -> Self {
        Self(hns)
    }

    pub const fn hns(self) -> u64 {
        self.0
    }

    /// Negative when `self` is before `origin`.
    pub fn frames_since(self, origin: Tick) -> i64 {
        let ticks = i128::from(self.0) - i128::from(origin.0);
        let frames = (ticks * i128::from(SAMPLE_RATE)).div_euclid(TICKS_PER_SECOND);
        i64::try_from(frames).unwrap_or(if frames < 0 { i64::MIN } else { i64::MAX })
    }

    pub fn minus(self, frames: Frames) -> Tick {
        let ticks = i128::from(frames.0) * TICKS_PER_SECOND / i128::from(SAMPLE_RATE);
        Tick(
            self.0
                .saturating_sub(u64::try_from(ticks).unwrap_or(u64::MAX)),
        )
    }

    pub fn plus(self, duration: Duration) -> Tick {
        let ticks = u64::try_from(duration.as_nanos() / 100).unwrap_or(u64::MAX);
        Tick(self.0.saturating_add(ticks))
    }
}

/// A length or a position on the take's timeline, in frames at [`SAMPLE_RATE`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Frames(u64);

impl Frames {
    pub const ZERO: Frames = Frames(0);

    pub const fn new(frames: u64) -> Self {
        Self(frames)
    }

    pub const fn from_millis(millis: u64) -> Self {
        Self(millis * SAMPLE_RATE as u64 / 1000)
    }

    pub const fn get(self) -> u64 {
        self.0
    }

    pub fn saturating_sub(self, other: Frames) -> Frames {
        Frames(self.0.saturating_sub(other.0))
    }

    pub fn duration(self) -> Duration {
        Duration::from_nanos(self.0.saturating_mul(1_000_000_000) / u64::from(SAMPLE_RATE))
    }
}

impl Add for Frames {
    type Output = Frames;
    fn add(self, other: Frames) -> Frames {
        Frames(self.0 + other.0)
    }
}

pub trait Clock: Send + Sync {
    fn now(&self) -> Tick;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_is_48000_frames_in_both_directions() {
        let origin = Tick::from_hns(50_000_000);
        assert_eq!(Tick::from_hns(60_000_000).frames_since(origin), 48_000);
        assert_eq!(Tick::from_hns(40_000_000).frames_since(origin), -48_000);
        assert_eq!(origin.minus(Frames::new(48_000)).hns(), 40_000_000);
    }
}
