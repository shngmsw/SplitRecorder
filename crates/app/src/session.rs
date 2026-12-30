//! What the app is doing, without any drawing.

use recorder_words as words;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use recorder_capture::{MicChoice, PcChoice};
use recorder_core::demo::DemoClock;
use recorder_core::recorder::{Listening, Recording, StartError};

#[derive(Clone, Copy)]
pub enum Sound {
    Real,
    Demo(DemoClock),
}

/// What to listen to.
#[derive(Clone)]
pub struct Choice {
    pub mic: MicChoice,
    pub pc: PcChoice,
}

pub enum Session {
    /// The app is only in the notification area and has let go of the devices.
    Closed(JoinHandle<()>),
    /// Devices can take seconds to open, so it happens on its own thread.
    Opening(JoinHandle<Result<Listening, StartError>>),
    /// The levels move and nothing is written.
    Ready(Listening),
    Failed(String),
    Recording(Recording),
    Saving(JoinHandle<Last>),
    /// The devices are closed again.
    Done(Last),
}

pub enum Last {
    Saved {
        dir: PathBuf,
        length: Duration,
    },
    /// Whatever was written before the error is still in the folder.
    Damaged {
        dir: PathBuf,
        error: String,
    },
}

impl Session {
    pub fn open(sound: Sound, choice: Choice) -> Self {
        Session::Failed(String::new()).reopened(sound, choice)
    }

    fn reopened(self, sound: Sound, choice: Choice) -> Self {
        Session::Opening(std::thread::spawn(move || {
            // The old devices close first. Some headsets can only be opened once.
            self.let_go();
            match sound {
                Sound::Real => Listening::start(
                    recorder_capture::clock(),
                    recorder_capture::inputs(choice.mic, choice.pc),
                ),
                Sound::Demo(clock) => Listening::start(Arc::new(clock), clock.inputs()),
            }
        }))
    }

    /// Listens again, with another microphone or after a take. A take in progress goes on.
    pub fn reopen(&mut self, sound: Sound, choice: Choice) {
        self.step(|now| match now {
            busy @ (Session::Recording(_) | Session::Saving(_)) => busy,
            idle @ (Session::Closed(_)
            | Session::Opening(_)
            | Session::Ready(_)
            | Session::Failed(_)
            | Session::Done(_)) => idle.reopened(sound, choice),
        });
    }

    /// Lets go of the devices. A take in progress goes on.
    pub fn close(&mut self) {
        self.step(|now| match now {
            busy @ (Session::Recording(_) | Session::Saving(_) | Session::Closed(_)) => busy,
            idle @ (Session::Opening(_)
            | Session::Ready(_)
            | Session::Failed(_)
            | Session::Done(_)) => Session::Closed(std::thread::spawn(move || idle.let_go())),
        });
    }

    /// Returns when the devices are closed.
    fn let_go(self) {
        match self {
            Session::Closed(work) => drop(work.join()),
            Session::Opening(work) => drop(work.join()),
            Session::Ready(_)
            | Session::Failed(_)
            | Session::Recording(_)
            | Session::Saving(_)
            | Session::Done(_) => {}
        }
    }

    pub fn record(&mut self, dir: &Path) {
        self.step(|now| match now {
            Session::Ready(listening) => match listening.record(dir) {
                Ok(recording) => Session::Recording(recording),
                Err(error) => Session::Failed(error.to_string()),
            },
            other @ (Session::Closed(_)
            | Session::Opening(_)
            | Session::Failed(_)
            | Session::Recording(_)
            | Session::Saving(_)
            | Session::Done(_)) => other,
        });
    }

    pub fn stop(&mut self) {
        self.step(|now| match now {
            Session::Recording(recording) => {
                Session::Saving(std::thread::spawn(move || save(recording)))
            }
            other @ (Session::Closed(_)
            | Session::Opening(_)
            | Session::Ready(_)
            | Session::Failed(_)
            | Session::Saving(_)
            | Session::Done(_)) => other,
        });
    }

    /// Moves on when the work in the background is done.
    pub fn poll(&mut self) {
        self.step(|now| match now {
            Session::Opening(work) if work.is_finished() => match work.join() {
                Ok(Ok(listening)) => Session::Ready(listening),
                Ok(Err(error)) => Session::Failed(error.to_string()),
                Err(_) => Session::Failed(words::CANNOT_OPEN_DEVICE.into()),
            },
            Session::Saving(work) if work.is_finished() => match work.join() {
                Ok(last) => Session::Done(last),
                Err(_) => Session::Failed(words::SAVING_FAILED.into()),
            },
            other @ (Session::Closed(_)
            | Session::Opening(_)
            | Session::Ready(_)
            | Session::Failed(_)
            | Session::Recording(_)
            | Session::Saving(_)
            | Session::Done(_)) => other,
        });
    }

    fn step(&mut self, change: impl FnOnce(Self) -> Self) {
        *self = change(std::mem::replace(self, Session::Failed(String::new())));
    }
}

fn save(recording: Recording) -> Last {
    let dir = recording.dir().to_owned();
    match recording.stop() {
        Ok(finished) => Last::Saved {
            dir,
            length: finished.length.duration(),
        },
        Err(error) => Last::Damaged {
            dir,
            error: error.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn wait(session: &mut Session, done: fn(&Session) -> bool) {
        let started = Instant::now();
        while !done(session) {
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(10));
            session.poll();
        }
    }

    #[test]
    fn a_take_goes_from_the_button_to_a_saved_folder() {
        let dir = std::env::temp_dir().join(format!("recorder-app-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let sound = Sound::Demo(DemoClock::default());
        let choice = Choice {
            mic: MicChoice::SystemDefault,
            pc: PcChoice::Everything,
        };
        let mut session = Session::open(sound, choice.clone());
        // A press before the devices are open changes nothing.
        session.record(&dir);
        wait(&mut session, |s| matches!(s, Session::Ready(_)));
        assert!(!dir.exists());

        session.record(&dir);
        assert!(matches!(session, Session::Recording(_)));
        // Neither a second press nor another microphone interrupts a take.
        session.record(&dir.join("second"));
        session.reopen(sound, choice.clone());
        assert!(matches!(session, Session::Recording(_)));
        session.stop();
        wait(&mut session, |s| matches!(s, Session::Done(_)));
        assert!(matches!(&session, Session::Done(Last::Saved { dir: saved, .. }) if *saved == dir));
        assert!(dir.join("mic.wav").exists() && dir.join("pc.wav").exists());
        assert!(!dir.join("second").exists());

        session.reopen(sound, choice.clone());
        wait(&mut session, |s| matches!(s, Session::Ready(_)));
        session.record(&dir);
        assert!(matches!(session, Session::Failed(_)));

        // From the notification area and back, also while the devices still open.
        session.close();
        assert!(matches!(session, Session::Closed(_)));
        session.reopen(sound, choice.clone());
        session.close();
        session.reopen(sound, choice);
        wait(&mut session, |s| matches!(s, Session::Ready(_)));
        session.record(&dir.join("third"));
        session.close();
        assert!(matches!(session, Session::Recording(_)));
    }
}
