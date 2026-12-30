//! Runs one thread per input and one thread that owns every file.

use recorder_words as words;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::Track;
use crate::sound::Batch;
use crate::take::{Finished, PART_LENGTH, Take};
use crate::time::{Clock, Frames, Tick};

const REOPEN_AFTER: Duration = Duration::from_millis(500);
const OPEN_TIMEOUT: Duration = Duration::from_secs(8);
/// Longer than it takes to make two files, so a take can start in the past.
const REPLAY: Duration = Duration::from_secs(5);
const IDLE_CHECK: Duration = Duration::from_millis(250);

#[derive(Clone, Debug, thiserror::Error)]
#[error("{0}")]
pub struct CaptureError(pub String);

/// A place sound comes from. It is opened on the thread that reads it, and its packets carry
/// the channels of the track it feeds.
pub trait Source: Send {
    fn open(&self) -> Result<Box<dyn Stream>, CaptureError>;
}

pub trait Stream {
    /// Returns what the device has ready, waiting a few milliseconds at most.
    /// After an error the stream is dropped and the source is opened again.
    fn read(&mut self) -> Result<Batch, CaptureError>;

    /// Like `read`, when it is the last one. A stream that holds sound back gives it up here.
    fn read_rest(&mut self) -> Result<Batch, CaptureError> {
        self.read()
    }
}

pub struct Inputs {
    pub mic: Box<dyn Source>,
    pub pc: Box<dyn Source>,
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("{}", words::because(words::CANNOT_MAKE_FOLDER, .0))]
    Folder(#[from] std::io::Error),
    #[error("{}", words::because(words::CANNOT_MAKE_FILE, .0))]
    File(#[from] hound::Error),
    #[error("{}", words::cannot_open_input(track, error))]
    Input { track: Track, error: CaptureError },
    #[error("{}", words::NO_ANSWER)]
    Timeout,
}

#[derive(Debug, thiserror::Error)]
pub enum StopError {
    #[error("{}", words::because(words::CANNOT_WRITE_FILE, .0))]
    Write(#[from] hound::Error),
    #[error("{}", words::RECORDING_FAILED)]
    Crashed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Health {
    Good,
    /// The device went away. A take gets silence until it is back.
    Reconnecting(String),
}

pub struct TrackStatus {
    pub track: Track,
    /// The loudest sample since the last call, from 0 to 1.
    pub peak: f32,
    pub health: Health,
}

struct Shared {
    track: Track,
    peak: AtomicU32,
    health: Mutex<Health>,
}

impl Shared {
    fn set_health(&self, health: Health) {
        *self.health.lock().unwrap_or_else(PoisonError::into_inner) = health;
    }

    fn hear(&self, batch: &Batch) {
        let peak = batch
            .packets
            .iter()
            .flat_map(|p| p.samples())
            .fold(0.0_f32, |max, s| max.max(s.abs()));
        self.peak
            .fetch_max((peak.min(1.0) * 1e6) as u32, Ordering::Relaxed);
    }
}

enum Message {
    Sound(Track, Batch),
    Begin(Box<Take>),
    End(Tick),
}

/// The threads behind both states. Dropping it lets go of the devices and closes the files.
struct Live {
    clock: Arc<dyn Clock>,
    stop: Arc<AtomicBool>,
    tracks: Vec<Arc<Shared>>,
    inputs: Vec<JoinHandle<()>>,
    messages: Sender<Message>,
    files: Option<JoinHandle<Result<Option<Finished>, hound::Error>>>,
}

impl Live {
    fn status(&self) -> Vec<TrackStatus> {
        self.tracks
            .iter()
            .map(|track| TrackStatus {
                track: track.track,
                peak: track.peak.swap(0, Ordering::Relaxed) as f32 / 1e6,
                health: track
                    .health
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone(),
            })
            .collect()
    }

    fn shut_down(&mut self) -> Option<Result<Option<Finished>, hound::Error>> {
        let files = self.files.take()?;
        let end = self.clock.now();
        self.stop.store(true, Ordering::Relaxed);
        for input in self.inputs.drain(..) {
            input.join().ok();
        }
        self.messages.send(Message::End(end)).ok();
        files.join().ok()
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.shut_down();
    }
}

/// The devices are open and the levels move, but nothing is written anywhere.
pub struct Listening(Live);

impl Listening {
    /// Opens every input, or none.
    pub fn start(clock: Arc<dyn Clock>, inputs: Inputs) -> Result<Self, StartError> {
        let (messages, received) = mpsc::channel();
        let (opened, openings) = mpsc::channel();
        let mut live = Live {
            clock: clock.clone(),
            stop: Arc::new(AtomicBool::new(false)),
            tracks: Vec::new(),
            inputs: Vec::new(),
            messages: messages.clone(),
            files: None,
        };
        for (track, source) in [(Track::Mic, inputs.mic), (Track::Pc, inputs.pc)] {
            let shared = Arc::new(Shared {
                track,
                peak: AtomicU32::new(0),
                health: Mutex::new(Health::Good),
            });
            live.tracks.push(shared.clone());
            let (stop, messages, opened) = (live.stop.clone(), messages.clone(), opened.clone());
            live.inputs.push(std::thread::spawn(move || {
                capture(&*source, &shared, &stop, &messages, &opened);
            }));
        }
        live.files = Some(std::thread::spawn(move || write(&received, &*clock)));

        for _ in Track::ALL {
            match openings.recv_timeout(OPEN_TIMEOUT) {
                Ok((_, Ok(()))) => {}
                Ok((track, Err(error))) => return Err(StartError::Input { track, error }),
                Err(_) => return Err(StartError::Timeout),
            }
        }
        Ok(Self(live))
    }

    pub fn status(&self) -> Vec<TrackStatus> {
        self.0.status()
    }

    /// The take starts at the moment of this call. The devices stay open, so nothing said
    /// while the files are made is lost.
    pub fn record(self, dir: &Path) -> Result<Recording, StartError> {
        let started = self.0.clock.now();
        if let Some(parent) = dir.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::create_dir(dir)?;
        let take = Take::create(dir, started, PART_LENGTH)?;
        self.0.messages.send(Message::Begin(Box::new(take))).ok();
        Ok(Recording {
            live: self.0,
            dir: dir.to_owned(),
            started,
        })
    }
}

/// A recording in progress. `stop` uses it up, so nothing can be stopped twice, and
/// dropping it keeps what was recorded.
pub struct Recording {
    live: Live,
    dir: PathBuf,
    started: Tick,
}

impl Recording {
    /// For callers with nothing to show before the take.
    pub fn start(clock: Arc<dyn Clock>, inputs: Inputs, dir: &Path) -> Result<Self, StartError> {
        Listening::start(clock, inputs)?.record(dir)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn elapsed(&self) -> Duration {
        let frames = self.live.clock.now().frames_since(self.started);
        Frames::new(u64::try_from(frames).unwrap_or(0)).duration()
    }

    /// False once the files can no longer be written, for example on a full disk.
    pub fn is_writing(&self) -> bool {
        let files = self.live.files.as_ref();
        files.is_some_and(|files| !files.is_finished())
    }

    pub fn status(&self) -> Vec<TrackStatus> {
        self.live.status()
    }

    pub fn stop(mut self) -> Result<Finished, StopError> {
        let finished = self.live.shut_down().ok_or(StopError::Crashed)??;
        finished.ok_or(StopError::Crashed)
    }
}

fn capture(
    source: &dyn Source,
    shared: &Shared,
    stop: &AtomicBool,
    sound: &Sender<Message>,
    opened: &Sender<(Track, Result<(), CaptureError>)>,
) {
    let mut stream = match source.open() {
        Ok(stream) => {
            opened.send((shared.track, Ok(()))).ok();
            Some(stream)
        }
        Err(error) => {
            opened.send((shared.track, Err(error))).ok();
            return;
        }
    };
    loop {
        // Read once more after the stop signal, so the last words are in the file.
        let last = stop.load(Ordering::Relaxed);
        let step = match &mut stream {
            Some(open) => if last { open.read_rest() } else { open.read() }.map(|batch| {
                if !batch.packets.is_empty() {
                    shared.hear(&batch);
                    sound.send(Message::Sound(shared.track, batch)).ok();
                }
            }),
            None => source.open().map(|open| {
                shared.set_health(Health::Good);
                stream = Some(open);
            }),
        };
        if last {
            return;
        }
        if let Err(error) = step {
            shared.set_health(Health::Reconnecting(error.to_string()));
            if stream.take().is_none() {
                std::thread::sleep(REOPEN_AFTER);
            }
        }
    }
}

/// Without a take, sound is only kept for `REPLAY`, in memory.
fn write(
    messages: &Receiver<Message>,
    clock: &dyn Clock,
) -> Result<Option<Finished>, hound::Error> {
    let mut take: Option<Box<Take>> = None;
    let mut recent: VecDeque<(Track, Batch)> = VecDeque::new();
    loop {
        match (messages.recv_timeout(IDLE_CHECK), &mut take) {
            (Ok(Message::Sound(track, batch)), Some(take)) => take.push(track, &batch)?,
            (Ok(Message::Sound(track, batch)), None) => {
                while recent
                    .front()
                    .is_some_and(|(_, old)| old.read_at.plus(REPLAY) < batch.read_at)
                {
                    recent.pop_front();
                }
                recent.push_back((track, batch));
            }
            (Ok(Message::Begin(mut new)), _) => {
                // Sound from before the start of the take is cut off by the take itself.
                for (track, batch) in recent.drain(..) {
                    new.push(track, &batch)?;
                }
                take = Some(new);
            }
            (Ok(Message::End(end)), _) => return take.map(|take| take.finish(end)).transpose(),
            (Err(RecvTimeoutError::Timeout), _) => {}
            (Err(RecvTimeoutError::Disconnected), _) => {
                return take.map(|take| take.finish(clock.now())).transpose();
            }
        }
        if let Some(take) = &mut take {
            take.fill_idle(clock.now())?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::Packet;

    struct Stopped(Tick);

    impl Clock for Stopped {
        fn now(&self) -> Tick {
            self.0
        }
    }

    /// The files take three seconds to make, and every packet of that time arrives first.
    #[test]
    fn a_slow_disk_does_not_cost_the_first_words() {
        let dir = std::env::temp_dir().join(format!("recorder-slow-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let at = |millis| Tick::from_hns(5_000_000_000).plus(Duration::from_millis(millis));
        let (sender, receiver) = mpsc::channel();
        for tenth in 0..40 {
            for track in Track::ALL {
                // Loud from the button press at one second on.
                let level = if tenth < 10 { 0.1 } else { 0.5 };
                let samples = vec![level; 4_800 * track.channels().count()];
                let packet = Packet::new(Some(at(tenth * 100)), track.channels(), samples);
                let batch = Batch {
                    read_at: at(tenth * 100 + 100),
                    packets: vec![packet],
                };
                sender.send(Message::Sound(track, batch)).unwrap();
            }
        }
        let take = Take::create(&dir, at(1_000), PART_LENGTH).unwrap();
        sender.send(Message::Begin(Box::new(take))).unwrap();
        sender.send(Message::End(at(4_000))).unwrap();
        let finished = write(&receiver, &Stopped(at(4_000))).unwrap().unwrap();
        assert!((144_000..144_100).contains(&finished.length.get()));
        for path in [&finished.mic[0], &finished.pc[0]] {
            let samples: Vec<i32> = hound::WavReader::open(path)
                .unwrap()
                .samples::<i32>()
                .map(Result::unwrap)
                .collect();
            // The resampler smooths the step over its own width, which is under a millisecond.
            assert!(samples[100..28_000].iter().all(|s| *s > 4_000_000));
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
