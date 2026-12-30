//! Converts takes one after the other, while the user goes on with something else.

use recorder_words as words;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;

use recorder_core::convert::{ConvertError, Wanted, Watcher, convert};
use recorder_core::file::Files;

/// Which formats this PC can write. Asking Windows takes a moment, so `main` asks early.
pub fn files() -> &'static Files {
    static FILES: OnceLock<Files> = OnceLock::new();
    FILES.get_or_init(recorder_capture::files)
}

#[derive(Default)]
pub struct Converter {
    waiting: VecDeque<(PathBuf, Wanted)>,
    now: Option<Job>,
    failed: HashMap<PathBuf, String>,
    /// Goes up whenever a take on disk looks different from before.
    finished: usize,
}

struct Job {
    dir: PathBuf,
    /// The bits of an f32 from 0 to 1.
    progress: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    work: JoinHandle<Result<(), ConvertError>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State<'a> {
    Idle,
    Waiting,
    /// From 0 to 1.
    Working(f32),
    /// The recording itself is still there as it was.
    Failed(&'a str),
}

impl Converter {
    pub fn add(&mut self, dir: &Path, wanted: Wanted) {
        self.failed.remove(dir);
        if !wanted.is_what_a_take_has() {
            self.waiting.push_back((dir.to_owned(), wanted));
        }
    }

    pub fn is_busy(&self) -> bool {
        self.now.is_some() || !self.waiting.is_empty()
    }

    pub fn finished(&self) -> usize {
        self.finished
    }

    pub fn state(&self, dir: &Path) -> State<'_> {
        if let Some(job) = self.now.as_ref().filter(|job| job.dir == dir) {
            return State::Working(f32::from_bits(job.progress.load(Ordering::Relaxed)));
        }
        if self.waiting.iter().any(|(waiting, _)| waiting == dir) {
            return State::Waiting;
        }
        self.failed
            .get(dir)
            .map_or(State::Idle, |error| State::Failed(error))
    }

    pub fn poll(&mut self) {
        if self.now.as_ref().is_some_and(|job| job.work.is_finished())
            && let Some(job) = self.now.take()
        {
            self.finished += 1;
            match job.work.join() {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    self.failed.insert(job.dir, error.to_string());
                }
                Err(_) => {
                    self.failed.insert(job.dir, words::CONVERSION_FAILED.into());
                }
            }
        }
        if self.now.is_none()
            && let Some((dir, wanted)) = self.waiting.pop_front()
        {
            let progress = Arc::new(AtomicU32::new(0));
            let stop = Arc::new(AtomicBool::new(false));
            let (theirs, ends, folder) = (progress.clone(), stop.clone(), dir.clone());
            self.now = Some(Job {
                dir,
                progress,
                stop,
                work: std::thread::spawn(move || {
                    let watcher = Watcher {
                        progress: &|part| theirs.store(part.to_bits(), Ordering::Relaxed),
                        stop: &ends,
                    };
                    convert(&folder, wanted, files(), &watcher)
                }),
            });
        }
    }
}

impl Drop for Converter {
    fn drop(&mut self) {
        if let Some(job) = self.now.take() {
            job.stop.store(true, Ordering::Relaxed);
            job.work.join().ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use recorder_core::demo::DemoClock;
    use recorder_core::file::Format;
    use recorder_core::recorder::Recording;

    use super::*;

    #[test]
    fn takes_are_converted_in_order_and_a_failure_does_not_stop_the_rest() {
        let folder = std::env::temp_dir().join(format!("recorder-conv-{}", std::process::id()));
        std::fs::remove_dir_all(&folder).ok();
        let [first, second, missing] = ["a", "b", "missing"].map(|name| folder.join(name));
        for dir in [&first, &second] {
            let clock = DemoClock::default();
            let recording = Recording::start(Arc::new(clock), clock.inputs(), dir).unwrap();
            std::thread::sleep(Duration::from_millis(200));
            recording.stop().unwrap();
        }
        let wanted = Wanted {
            format: Format::Flac,
            mix: true,
        };
        let mut converter = Converter::default();
        assert!(!converter.is_busy());
        for dir in [&missing, &first, &second] {
            converter.add(dir, wanted);
        }
        assert_eq!(converter.state(&second), State::Waiting);
        let started = Instant::now();
        while converter.is_busy() {
            assert!(started.elapsed() < Duration::from_secs(20));
            converter.poll();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(converter.finished(), 3);
        assert!(matches!(converter.state(&missing), State::Failed(_)));
        for dir in [&first, &second] {
            assert_eq!(converter.state(dir), State::Idle);
            for name in ["mic.flac", "pc.flac", "mix.flac"] {
                assert!(dir.join(name).exists(), "{name}");
            }
            assert!(!dir.join("mic.wav").exists());
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
