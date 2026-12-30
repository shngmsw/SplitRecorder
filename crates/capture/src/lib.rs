//! The only crate that asks Windows for anything about sound. It opens shared-mode streams and never
//! changes a setting, so nothing about the user's sound devices is different afterwards.

use std::sync::Arc;

use recorder_core::file::Files;
use recorder_core::player::OpenSpeaker;
use recorder_core::recorder::{CaptureError, Inputs};
use recorder_core::time::Clock;

#[cfg(not(windows))]
#[path = "unsupported.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MicChoice {
    /// Whatever Windows uses as the default, also when that changes during a recording.
    SystemDefault,
    Device(MicId),
}

/// Stays the same when the device is unplugged and plugged in again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MicId(String);

impl MicId {
    pub fn new(id: &str) -> Self {
        Self(id.to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mic {
    pub id: MicId,
    pub name: String,
}

/// What of the PC's sound a take holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PcChoice {
    Everything,
    /// Only this app, as soon as and as often as it runs.
    App(App),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    /// The file name in small letters, like `chrome.exe`. It stays the same after an update.
    pub exe: String,
    /// What people call it.
    pub name: String,
}

impl App {
    pub fn is(&self, exe: &str) -> bool {
        self.exe.eq_ignore_ascii_case(exe)
    }

    /// Windows hands over no calls of the new Teams when it is asked for Teams alone. Its
    /// other sounds come through, so nothing looks wrong before the take is over.
    pub fn hides_its_calls(&self) -> bool {
        self.is("ms-teams.exe")
    }
}

/// Which devices exist and which are the defaults. Two of these differ when something
/// changed the user's sound settings in between.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundSettings(Vec<String>);

pub fn mics() -> Result<Vec<Mic>, CaptureError> {
    system::mics()
}

/// The apps that have opened a speaker, for the user to choose from.
pub fn apps() -> Result<Vec<App>, CaptureError> {
    system::apps()
}

pub fn sound_settings() -> Result<SoundSettings, CaptureError> {
    system::sound_settings().map(SoundSettings)
}

/// The clock that the packets of [`inputs`] are stamped with.
pub fn clock() -> Arc<dyn Clock> {
    Arc::new(system::SystemClock)
}

/// The microphone, and what the PC plays.
pub fn inputs(mic: MicChoice, pc: PcChoice) -> Inputs {
    system::inputs(mic, pc)
}

/// Plays on the default speaker.
pub fn speaker() -> OpenSpeaker {
    Box::new(system::speaker)
}

/// Every format this PC can write. Some editions of Windows come without MP3.
pub fn files() -> Files {
    system::files()
}
