use recorder_words as words;
use std::fmt;

use crate::sound::Channels;

/// The two things a take keeps apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Track {
    Mic,
    Pc,
}

impl Track {
    pub const ALL: [Track; 2] = [Track::Mic, Track::Pc];

    pub const fn channels(self) -> Channels {
        match self {
            Track::Mic => Channels::Mono,
            Track::Pc => Channels::Stereo,
        }
    }
}

impl fmt::Display for Track {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Track::Mic => words::MIC.fmt(f),
            Track::Pc => words::DESKTOP.fmt(f),
        }
    }
}
