//! The list of takes, and listening to one of them.

use recorder_words as words;
use std::cmp::Reverse;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::Duration;

use chrono::{DateTime, Local, NaiveDateTime};
use recorder_core::file::Format;
use recorder_core::play::Playback;
use recorder_core::player::{OpenReader, OpenSpeaker, Player};
use recorder_core::saved::{self, Saved, Voice};
use recorder_core::time::Frames;
use recorder_core::transcript;

use crate::converter::files;
use crate::places::TAKE_NAME;

pub struct Item {
    pub dir: PathBuf,
    /// The name the user gave, or the date.
    pub title: String,
    pub date: Option<String>,
    at: NaiveDateTime,
    pub length: Duration,
    pub format: Format,
    pub has_mix: bool,
    pub bytes: u64,
    pub transcript: Option<PathBuf>,
    take: Saved,
}

impl Item {
    fn new(take: Saved) -> Self {
        let name = take.name();
        let date = |at: &NaiveDateTime| at.format("%Y/%m/%d %H:%M").to_string();
        let (at, title, date) = match NaiveDateTime::parse_from_str(&name, TAKE_NAME) {
            Ok(at) => (at, date(&at), None),
            Err(_) => {
                let at = DateTime::<Local>::from(take.made).naive_local();
                (at, name, Some(date(&at)))
            }
        };
        Self {
            dir: take.dir.clone(),
            title,
            date,
            at,
            length: take.length(files()).duration(),
            format: take.format(),
            has_mix: !take.parts(Voice::Mix).is_empty(),
            bytes: take.bytes(),
            transcript: transcript::of(&take.dir),
            take,
        }
    }
}

#[derive(Default)]
pub struct Takes {
    folder: PathBuf,
    /// Nothing until the folder was read for the first time.
    pub items: Option<Vec<Item>>,
    /// Many takes, or a folder on the network, take a while.
    reading: Option<JoinHandle<std::io::Result<Vec<Item>>>>,
    playing: Option<(PathBuf, Player)>,
    pub renaming: Option<Renaming>,
    /// A new take is at the top, wherever the list was.
    pub to_top: bool,
    pub error: Option<String>,
}

pub struct Renaming {
    pub dir: PathBuf,
    pub text: String,
    /// The text field takes the keyboard when it appears.
    pub is_new: bool,
}

impl Takes {
    pub fn read(&mut self, folder: &Path) {
        if folder != self.folder {
            self.items = None;
            self.folder = folder.to_owned();
        }
        let folder = folder.to_owned();
        self.reading = Some(std::thread::spawn(move || {
            let mut items: Vec<Item> = saved::list(&folder)?.into_iter().map(Item::new).collect();
            // A copied folder is new to Windows, but its name still says when it was recorded.
            items.sort_by_key(|item| Reverse(item.at));
            Ok(items)
        }));
    }

    pub fn poll(&mut self) {
        if self.reading.as_ref().is_some_and(JoinHandle::is_finished)
            && let Some(Ok(read)) = self.reading.take().map(JoinHandle::join)
        {
            match read {
                Ok(items) => self.items = Some(items),
                Err(error) => {
                    self.items = Some(Vec::new());
                    self.error = Some(words::because(words::CANNOT_OPEN_FOLDER, error).into());
                }
            }
        }
        let ended = self.playing.as_ref().and_then(|(_, player)| player.end());
        if let Some(end) = ended {
            self.playing = None;
            if let Err(error) = end {
                self.error = Some(words::because(words::CANNOT_PLAY, error).into());
            }
        }
    }

    /// Plays from the beginning, or goes on where it was paused, or pauses.
    pub fn play_or_pause(&mut self, dir: &Path, speaker: OpenSpeaker) {
        self.error = None;
        if let Some(player) = self.player(dir) {
            player.pause(!player.is_paused());
            return;
        }
        // The old one ends first, so that two are never heard together.
        self.playing = None;
        let items = self.items.iter().flatten();
        if let Some(item) = items.into_iter().find(|item| item.dir == dir) {
            let take = item.take.clone();
            let open: OpenReader = Box::new(move || Ok(Box::new(Playback::open(&take, files())?)));
            self.playing = Some((dir.to_owned(), Player::start(open, speaker)));
        }
    }

    pub fn player(&self, dir: &Path) -> Option<&Player> {
        self.playing
            .as_ref()
            .filter(|(playing, _)| playing == dir)
            .map(|(_, player)| player)
    }

    pub fn transcript(&self, dir: &Path) -> Option<&Path> {
        let mut items = self.items.iter().flatten();
        items.find(|item| item.dir == dir)?.transcript.as_deref()
    }

    pub fn seek(&self, dir: &Path, to: f32) {
        if let Some(player) = self.player(dir) {
            let to = player.length().get() as f64 * f64::from(to);
            player.seek(Frames::new(to as u64));
        }
    }

    /// Closes the files, for when the take is about to move or the page to go away.
    pub fn stop(&mut self) {
        self.playing = None;
        self.renaming = None;
        self.error = None;
    }

    pub fn start_renaming(&mut self, dir: &Path) {
        self.stop();
        let name = dir.file_name().unwrap_or_default();
        self.renaming = Some(Renaming {
            dir: dir.to_owned(),
            text: name.to_string_lossy().into_owned(),
            is_new: true,
        });
    }

    /// Returns where the take was and where it is now.
    pub fn finish_renaming(&mut self) -> Option<(PathBuf, PathBuf)> {
        let renaming = self.renaming.as_ref()?;
        match saved::rename(&renaming.dir, &renaming.text) {
            Ok(to) => {
                let from = renaming.dir.clone();
                self.stop();
                self.read(&self.folder.clone());
                Some((from, to))
            }
            // The field stays, so the name can be corrected.
            Err(error) => {
                self.error = Some(error.to_string());
                None
            }
        }
    }

    pub fn recycle(&mut self, dir: &Path) {
        self.stop();
        if let Err(error) = recorder_system::recycle(dir) {
            self.error = Some(words::because(words::CANNOT_RECYCLE, error).into());
        }
        self.read(&self.folder.clone());
    }
}

/// `4:07`, or `1:04:07` from an hour on.
pub fn clock(time: Duration) -> String {
    let seconds = time.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

pub fn size(bytes: u64) -> String {
    let megabytes = bytes as f64 / 1_000_000.0;
    if megabytes < 1_000.0 {
        format!("{:.0} MB", megabytes.max(1.0))
    } else {
        format!("{:.1} GB", megabytes / 1_000.0)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Instant;

    use recorder_core::demo::DemoClock;
    use recorder_core::player::SilentSpeaker;
    use recorder_core::recorder::Recording;

    use super::*;

    fn wait(takes: &mut Takes, done: impl Fn(&Takes) -> bool) {
        let started = Instant::now();
        while !done(takes) {
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
            takes.poll();
        }
    }

    #[test]
    fn a_take_can_be_heard_and_renamed_from_the_list() {
        let folder = std::env::temp_dir().join(format!("recorder-list-{}", std::process::id()));
        std::fs::remove_dir_all(&folder).ok();
        let dir = folder.join("2026-10-05_09-08-07");
        let clock = DemoClock::default();
        let recording = Recording::start(Arc::new(clock), clock.inputs(), &dir).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        recording.stop().unwrap();

        let mut takes = Takes::default();
        takes.read(&folder);
        wait(&mut takes, |takes| takes.items.is_some());
        let item = &takes.items.as_ref().unwrap()[0];
        assert_eq!(item.title, "2026/10/05 09:08");
        assert_eq!(item.date, None);
        assert!(item.length >= Duration::from_millis(250));

        takes.play_or_pause(&dir, Box::new(SilentSpeaker::open));
        takes.play_or_pause(&dir, Box::new(SilentSpeaker::open));
        assert!(takes.player(&dir).unwrap().is_paused());
        takes.play_or_pause(&dir, Box::new(SilentSpeaker::open));
        wait(&mut takes, |takes| takes.player(&dir).is_none());
        assert_eq!(takes.error, None);

        takes.play_or_pause(&dir, Box::new(SilentSpeaker::open));
        takes.start_renaming(&dir);
        assert!(takes.player(&dir).is_none());
        takes.renaming.as_mut().unwrap().text = "定例/10月".into();
        assert_eq!(takes.finish_renaming(), None);
        assert!(takes.error.is_some() && takes.renaming.is_some());
        takes.renaming.as_mut().unwrap().text = "定例 10月".into();
        let moved = takes.finish_renaming();
        assert_eq!(moved, Some((dir, folder.join("定例 10月"))));
        assert!(takes.error.is_none() && takes.renaming.is_none());
        wait(&mut takes, |takes| takes.reading.is_none());
        let item = &takes.items.as_ref().unwrap()[0];
        assert_eq!(item.title, "定例 10月");
        assert!(item.date.is_some());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn times_and_sizes_are_short() {
        assert_eq!(clock(Duration::from_secs(247)), "4:07");
        assert_eq!(clock(Duration::from_secs(3_847)), "1:04:07");
        assert_eq!(size(10), "1 MB");
        assert_eq!(size(45_400_000), "45 MB");
        assert_eq!(size(1_550_000_000), "1.6 GB");
    }
}
