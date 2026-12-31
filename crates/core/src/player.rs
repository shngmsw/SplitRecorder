//! Plays a take on its own thread, so the window never waits for the disk.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::file::{FULL_SCALE, FileError, Reader};
use crate::recorder::CaptureError;
use crate::time::{Frames, SAMPLE_RATE};

const LOOK_EVERY: Duration = Duration::from_millis(10);

/// Where stereo sound goes.
pub trait Speaker {
    /// How many frames it takes now without waiting.
    fn room(&mut self) -> Result<usize, CaptureError>;
    fn write(&mut self, samples: &[f32]) -> Result<(), CaptureError>;
    /// Frames it took that nobody has heard yet.
    fn waiting(&mut self) -> Result<usize, CaptureError>;
    /// Forgets those.
    fn clear(&mut self) -> Result<(), CaptureError>;
    fn pause(&mut self, paused: bool) -> Result<(), CaptureError>;
}

/// Both open on the thread that uses them.
pub type OpenReader = Box<dyn FnOnce() -> Result<Box<dyn Reader>, FileError> + Send>;
pub type OpenSpeaker = Box<dyn FnOnce() -> Result<Box<dyn Speaker>, CaptureError> + Send>;

#[derive(Debug, thiserror::Error)]
enum PlayError {
    #[error("{0}")]
    File(#[from] FileError),
    #[error("{0}")]
    Speaker(#[from] CaptureError),
}

pub struct Player {
    shared: Arc<Mutex<Shared>>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct Shared {
    length: Frames,
    position: Frames,
    seek: Option<Frames>,
    paused: bool,
    stop: bool,
    has_files: bool,
    end: Option<Result<(), String>>,
}

impl Player {
    pub fn start(reader: OpenReader, speaker: OpenSpeaker) -> Self {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let theirs = shared.clone();
        let thread = std::thread::spawn(move || {
            let end = play(reader, speaker, &theirs).map_err(|error| error.to_string());
            lock(&theirs).end = Some(end);
        });
        Self {
            shared,
            thread: Some(thread),
        }
    }

    /// Zero until the files are open.
    pub fn length(&self) -> Frames {
        lock(&self.shared).length
    }

    pub fn position(&self) -> Frames {
        let shared = lock(&self.shared);
        shared.seek.unwrap_or(shared.position)
    }

    pub fn seek(&self, to: Frames) {
        lock(&self.shared).seek = Some(to);
    }

    pub fn is_paused(&self) -> bool {
        lock(&self.shared).paused
    }

    pub fn pause(&self, paused: bool) {
        lock(&self.shared).paused = paused;
    }

    /// Once there is nothing more to hear, and whether that is because of an error.
    pub fn end(&self) -> Option<Result<(), String>> {
        lock(&self.shared).end.clone()
    }
}

impl Drop for Player {
    /// Waits, so that the files are closed and can be moved right after. Before they are open
    /// there is nothing to wait for but the speaker, and its driver can hang.
    fn drop(&mut self) {
        let has_files = {
            let mut shared = lock(&self.shared);
            shared.stop = true;
            shared.has_files
        };
        if let Some(thread) = self.thread.take_if(|_| has_files) {
            thread.join().ok();
        }
    }
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

fn play(reader: OpenReader, speaker: OpenSpeaker, shared: &Mutex<Shared>) -> Result<(), PlayError> {
    let mut speaker = speaker()?;
    {
        let mut shared = lock(shared);
        if shared.stop {
            return Ok(());
        }
        shared.has_files = true;
    }
    let mut reader = reader()?;
    lock(shared).length = reader.length();
    let (mut paused, mut sent, mut at_end) = (false, Frames::ZERO, false);
    let (mut block, mut samples) = (Vec::new(), Vec::new());
    loop {
        let (stop, seek, wants_pause) = {
            let mut shared = lock(shared);
            (shared.stop, shared.seek.take(), shared.paused)
        };
        if stop {
            return Ok(());
        }
        if let Some(to) = seek {
            reader.seek(to)?;
            speaker.clear()?;
            (sent, at_end) = (to, false);
        }
        if wants_pause != paused {
            speaker.pause(wants_pause)?;
            paused = wants_pause;
        }
        if !paused && !at_end {
            block.clear();
            let room = speaker.room()?;
            reader.read(room, &mut block)?;
            samples.clear();
            samples.extend(block.iter().map(|s| *s as f32 / FULL_SCALE as f32));
            speaker.write(&samples)?;
            let frames = (block.len() / 2) as u64;
            sent = Frames::new(sent.get() + frames);
            at_end = sent >= reader.length() || (frames == 0 && room > 0);
        }
        let waiting = speaker.waiting()?;
        let heard = sent.saturating_sub(Frames::new(waiting as u64));
        lock(shared).position = heard;
        if at_end && waiting == 0 {
            return Ok(());
        }
        std::thread::sleep(LOOK_EVERY);
    }
}

/// Takes sound as fast as a real speaker does and makes none, for trying the window.
pub struct SilentSpeaker {
    waiting: f64,
    last: Instant,
    paused: bool,
}

impl SilentSpeaker {
    pub fn open() -> Result<Box<dyn Speaker>, CaptureError> {
        Ok(Box::new(Self {
            waiting: 0.0,
            last: Instant::now(),
            paused: false,
        }))
    }

    fn catch_up(&mut self) {
        let passed = self.last.elapsed();
        self.last = Instant::now();
        if !self.paused {
            let heard = passed.as_secs_f64() * f64::from(SAMPLE_RATE);
            self.waiting = (self.waiting - heard).max(0.0);
        }
    }
}

impl Speaker for SilentSpeaker {
    fn room(&mut self) -> Result<usize, CaptureError> {
        self.catch_up();
        Ok((f64::from(SAMPLE_RATE) / 10.0 - self.waiting).max(0.0) as usize)
    }

    fn write(&mut self, samples: &[f32]) -> Result<(), CaptureError> {
        self.waiting += samples.len() as f64 / 2.0;
        Ok(())
    }

    fn waiting(&mut self) -> Result<usize, CaptureError> {
        self.catch_up();
        Ok(self.waiting as usize)
    }

    fn clear(&mut self) -> Result<(), CaptureError> {
        self.waiting = 0.0;
        Ok(())
    }

    fn pause(&mut self, paused: bool) -> Result<(), CaptureError> {
        self.catch_up();
        self.paused = paused;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use crate::sound::Channels;

    /// Half a second of silence.
    struct Short(u64);

    impl Reader for Short {
        fn channels(&self) -> Channels {
            Channels::Stereo
        }

        fn length(&self) -> Frames {
            Frames::from_millis(500)
        }

        fn read(&mut self, frames: usize, out: &mut Vec<i32>) -> Result<(), FileError> {
            let count = (self.length().get() - self.0).min(frames as u64);
            self.0 += count;
            out.resize(out.len() + count as usize * 2, 0);
            Ok(())
        }

        fn seek(&mut self, to: Frames) -> Result<(), FileError> {
            self.0 = to.get();
            Ok(())
        }
    }

    fn short() -> OpenReader {
        Box::new(|| Ok(Box::new(Short(0))))
    }

    /// Has room only every other time, as a real speaker does when it is asked often.
    struct Busy(Box<dyn Speaker>, u32);

    impl Speaker for Busy {
        fn room(&mut self) -> Result<usize, CaptureError> {
            self.1 += 1;
            let room = self.0.room()?;
            Ok(if self.1.is_multiple_of(2) { room } else { 0 })
        }

        fn write(&mut self, samples: &[f32]) -> Result<(), CaptureError> {
            self.0.write(samples)
        }

        fn waiting(&mut self) -> Result<usize, CaptureError> {
            self.0.waiting()
        }

        fn clear(&mut self) -> Result<(), CaptureError> {
            self.0.clear()
        }

        fn pause(&mut self, paused: bool) -> Result<(), CaptureError> {
            self.0.pause(paused)
        }
    }

    #[test]
    fn a_speaker_without_room_is_not_the_end() {
        let busy = || Ok(Box::new(Busy(SilentSpeaker::open()?, 0)) as Box<dyn Speaker>);
        let player = Player::start(short(), Box::new(busy));
        wait(|| player.end().is_some());
        assert_eq!(player.position(), player.length());
    }

    fn wait(done: impl Fn() -> bool) {
        let started = Instant::now();
        while !done() {
            assert!(started.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_take_can_be_paused_moved_and_heard_to_its_end() {
        let player = Player::start(short(), Box::new(SilentSpeaker::open));
        wait(|| player.position() > Frames::from_millis(50));
        player.pause(true);
        std::thread::sleep(Duration::from_millis(50));
        let paused = player.position();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(player.position(), paused);
        assert_eq!(player.end(), None);

        player.seek(Frames::from_millis(400));
        assert_eq!(player.position(), Frames::from_millis(400));
        player.pause(false);
        wait(|| player.end().is_some());
        assert_eq!(player.end(), Some(Ok(())));
        assert_eq!(player.position(), player.length());
    }

    #[test]
    fn a_speaker_that_never_opens_does_not_hold_up_the_window_or_the_files() {
        let (release, until) = mpsc::channel();
        let (opened, opens) = mpsc::channel();
        let reader = Box::new(move || {
            opened.send(()).ok();
            short()()
        });
        let speaker = Box::new(move || {
            until.recv().ok();
            SilentSpeaker::open()
        });
        let player = Player::start(reader, speaker);
        std::thread::sleep(Duration::from_millis(50));
        let (dropped, drops) = mpsc::channel();
        std::thread::spawn(move || {
            drop(player);
            dropped.send(()).ok();
        });
        let waited = drops.recv_timeout(Duration::from_secs(3));
        waited.expect("the speaker holds up the window");
        // An open file could not be moved, and nobody would close it. Once the speaker is there
        // after all, the thread ends without having touched any.
        release.send(()).unwrap();
        let touched = opens.recv_timeout(Duration::from_secs(3));
        assert_eq!(touched, Err(mpsc::RecvTimeoutError::Disconnected));
    }

    #[test]
    fn a_speaker_that_is_missing_is_reported() {
        let broken = || Err(CaptureError("音声機器がありません".into()));
        let player = Player::start(short(), Box::new(broken));
        wait(|| player.end().is_some());
        assert_eq!(player.end(), Some(Err("音声機器がありません".into())));
    }
}
