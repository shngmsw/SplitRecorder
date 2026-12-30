//! Lets everything else build, and be tested with pretend sound cards, off Windows.

use recorder_core::file::Files;
use recorder_core::player::Speaker;
use recorder_core::recorder::{CaptureError, Inputs, Source, Stream};
use recorder_core::time::{Clock, Tick};
use recorder_words as words;

use crate::{App, Mic, MicChoice, PcChoice};

fn unsupported() -> CaptureError {
    CaptureError(words::ONLY_ON_WINDOWS.into())
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Tick {
        Tick::from_hns(0)
    }
}

struct Nothing;

impl Source for Nothing {
    fn open(&self) -> Result<Box<dyn Stream>, CaptureError> {
        Err(unsupported())
    }
}

pub fn inputs(_: MicChoice, _: PcChoice) -> Inputs {
    Inputs {
        mic: Box::new(Nothing),
        pc: Box::new(Nothing),
    }
}

pub fn mics() -> Result<Vec<Mic>, CaptureError> {
    Err(unsupported())
}

pub fn apps() -> Result<Vec<App>, CaptureError> {
    Err(unsupported())
}

pub fn sound_settings() -> Result<Vec<String>, CaptureError> {
    Err(unsupported())
}

pub fn speaker() -> Result<Box<dyn Speaker>, CaptureError> {
    Err(CaptureError(words::ONLY_ON_WINDOWS.into()))
}

pub fn files() -> Files {
    Files::default()
}
