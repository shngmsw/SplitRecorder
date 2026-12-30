//! How much longer the disk lasts.

use recorder_words::{self as words, State};
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use recorder_core::take::length_that_fits;

const CHECK_EVERY: Duration = Duration::from_secs(5);
/// Below this the time is shown in red before a take.
pub const SHORT_BEFORE: Duration = Duration::from_secs(60 * 60);
/// Below this it is shown during a take.
pub const SHORT_DURING: Duration = Duration::from_secs(15 * 60);

/// A folder on the network can take seconds to answer, so asking happens on its own thread.
pub struct Space {
    folder: PathBuf,
    left: Left,
    asked: Option<Instant>,
    answer: Option<JoinHandle<Option<u64>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Left {
    NotKnownYet,
    /// The drive of the folder is not there.
    NoFolder,
    Time(Duration),
}

impl Space {
    pub fn new() -> Self {
        Self {
            folder: PathBuf::new(),
            left: Left::NotKnownYet,
            asked: None,
            answer: None,
        }
    }

    pub fn left(&mut self, folder: &Path) -> Left {
        if folder != self.folder {
            *self = Self::new();
            self.folder = folder.to_owned();
        }
        if self.answer.as_ref().is_some_and(JoinHandle::is_finished)
            && let Some(answer) = self.answer.take()
        {
            self.left = match answer.join() {
                Ok(Some(free)) => Left::Time(length_that_fits(free)),
                Ok(None) | Err(_) => Left::NoFolder,
            };
        }
        let due = self.asked.is_none_or(|at| at.elapsed() >= CHECK_EVERY);
        if due && self.answer.is_none() {
            let folder = self.folder.clone();
            self.asked = Some(Instant::now());
            self.answer = Some(std::thread::spawn(move || {
                recorder_system::free_bytes(&folder)
            }));
        }
        self.left
    }
}

/// `約52時間`, or minutes when it is less than two hours.
pub fn describe(time: Duration) -> State {
    let minutes = time.as_secs() / 60;
    if minutes < 120 {
        words::minutes(minutes)
    } else {
        words::hours(minutes / 60)
    }
}

#[cfg(test)]
mod tests {
    use recorder_words::Words;

    use super::*;

    #[test]
    fn the_time_left_is_that_of_both_tracks() {
        // One hour of three 24-bit channels at 48 kHz.
        let hour = 3 * 3 * 48_000 * 3_600;
        assert_eq!(length_that_fits(hour), Duration::from_secs(3_600));
        assert_eq!(
            describe(length_that_fits(52 * hour + hour / 2)).text(),
            "約52時間"
        );
        assert_eq!(describe(length_that_fits(hour)).text(), "約60分");
        assert_eq!(describe(length_that_fits(1_000)).text(), "約0分");
    }

    #[test]
    fn another_folder_is_asked_about_at_once() {
        let mut space = Space::new();
        let here = std::env::temp_dir();
        let started = Instant::now();
        while space.left(&here) == Left::NotKnownYet {
            assert!(started.elapsed() < Duration::from_secs(10));
        }
        assert!(matches!(space.left(&here), Left::Time(_)));
        assert_eq!(space.left(&here.join("other")), Left::NotKnownYet);
    }
}
