//! What the user can pick to record. It is read again and again in the background, so that a
//! microphone plugged in just now, or an app started just now, is there when a list opens.

use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use recorder_capture::{App, Mic, MicId};

use crate::session::Sound;

const READ_EVERY: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct Choices {
    pub now: Lists,
    reading: Option<JoinHandle<Lists>>,
    read_at: Option<Instant>,
}

/// Nothing until they were read for the first time.
#[derive(Default)]
pub struct Lists {
    pub mics: Option<Result<Vec<Mic>, String>>,
    pub apps: Option<Result<Vec<App>, String>>,
}

impl Choices {
    /// `is_open` keeps a list as it is while the user looks at it.
    pub fn poll(&mut self, sound: Sound, is_open: bool) {
        if is_open {
            return;
        }
        if self.reading.as_ref().is_some_and(JoinHandle::is_finished)
            && let Some(Ok(lists)) = self.reading.take().map(JoinHandle::join)
        {
            self.now = lists;
            self.read_at = Some(Instant::now());
        }
        let due = self.read_at.is_none_or(|at| at.elapsed() >= READ_EVERY);
        if due && self.reading.is_none() {
            self.reading = Some(std::thread::spawn(move || Lists::read(sound)));
        }
    }
}

impl Lists {
    fn read(sound: Sound) -> Self {
        match sound {
            Sound::Real => Self {
                mics: Some(recorder_capture::mics().map_err(|error| error.to_string())),
                apps: Some(recorder_capture::apps().map_err(|error| error.to_string())),
            },
            Sound::Demo(_) => Self {
                mics: Some(Ok(demo_mics())),
                apps: Some(Ok(demo_apps())),
            },
        }
    }
}

fn demo_mics() -> Vec<Mic> {
    ["USB Microphone", "Headset", "Microphone Array", "Webcam"]
        .map(|name| Mic {
            id: MicId::new(name),
            name: name.into(),
        })
        .into()
}

fn demo_apps() -> Vec<App> {
    [
        ("chrome.exe", "Google Chrome"),
        ("ms-teams.exe", "Microsoft Teams"),
        ("zoom.exe", "Zoom Meetings"),
    ]
    .map(|(exe, name)| App {
        exe: exe.into(),
        name: name.into(),
    })
    .into()
}
