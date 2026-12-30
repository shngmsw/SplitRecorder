//! Has takes written down, one after the other. The work itself is done by a program of its own.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use recorder_core::speed::{Processor, Speed};
use recorder_core::transcript;
use recorder_online::model::Model;
use recorder_online::{FetchError, Progress, Watcher};
use recorder_words as words;

use crate::places;

pub struct Transcriber {
    program: Option<PathBuf>,
    model: PathBuf,
    waiting: VecDeque<PathBuf>,
    fetching: Option<Fetching>,
    writing: Option<Writing>,
    failed: HashMap<PathBuf, String>,
    /// Nobody spoke in these.
    silent: HashSet<PathBuf>,
    gpu: Gpu,
    speed: Option<Speed>,
    /// What made the transcripts since the app was opened, and how long it took.
    done: HashMap<PathBuf, Done>,
    /// Goes up whenever a transcript was written or could not be.
    finished: usize,
}

/// Asking for the GPU loads its driver, which takes a moment.
enum Gpu {
    NotAsked,
    Asked(JoinHandle<Option<String>>),
    Is(Option<String>),
}

struct Fetching {
    progress: Arc<Mutex<Progress>>,
    stop: Arc<AtomicBool>,
    work: JoinHandle<Result<(), FetchError>>,
}

struct Writing {
    dir: PathBuf,
    child: Child,
    progress: Arc<Mutex<At>>,
    heard: JoinHandle<()>,
    complaint: JoinHandle<String>,
}

/// How far the work is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct At {
    /// From 0 to 1.
    pub part: f32,
    /// What does the work, and since when. Not known while both are measured.
    pub by: Option<(Processor, Instant)>,
    /// Nobody spoke in this take.
    pub no_speech: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Done {
    pub by: Processor,
    pub took: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State<'a> {
    Idle,
    Waiting,
    Fetching(Progress),
    Writing(At),
    Failed(&'a str),
    /// All went well, but nobody spoke.
    NoSpeech,
}

impl State<'_> {
    /// Nothing is being done with the take.
    pub fn is_still(&self) -> bool {
        match self {
            State::Idle | State::Failed(_) | State::NoSpeech => true,
            State::Waiting | State::Fetching(_) | State::Writing(_) => false,
        }
    }
}

impl Default for Transcriber {
    fn default() -> Self {
        Self::new(places::transcriber(), places::model())
    }
}

impl Transcriber {
    pub fn new(program: Option<PathBuf>, model: PathBuf) -> Self {
        Self {
            program,
            model,
            waiting: VecDeque::new(),
            fetching: None,
            writing: None,
            failed: HashMap::new(),
            silent: HashSet::new(),
            gpu: Gpu::NotAsked,
            speed: None,
            done: HashMap::new(),
            finished: 0,
        }
    }

    pub fn has_model(&self) -> bool {
        Model::is_ready(&self.model)
    }

    /// Fetches the model first when it is not there, so ask before that.
    pub fn add(&mut self, dir: &Path) {
        self.failed.remove(dir);
        self.silent.remove(dir);
        self.waiting.push_back(dir.to_owned());
    }

    pub fn cancel(&mut self, dir: &Path) {
        self.waiting.retain(|waiting| waiting != dir);
        if self.waiting.is_empty()
            && let Some(fetching) = &self.fetching
        {
            fetching.stop.store(true, Ordering::Relaxed);
        }
        if let Some(mut writing) = self.writing.take_if(|writing| writing.dir == dir) {
            end(&mut writing.child);
        }
    }

    /// A download can go on another day, so it does not count.
    pub fn is_busy(&self) -> bool {
        self.writing.is_some() || (self.has_model() && !self.waiting.is_empty())
    }

    pub fn finished(&self) -> usize {
        self.finished
    }

    pub fn state(&self, dir: &Path) -> State<'_> {
        if let Some(writing) = self.writing.as_ref().filter(|writing| writing.dir == dir) {
            return State::Writing(
                writing
                    .progress
                    .lock()
                    .map_or_else(|_| At::default(), |at| *at),
            );
        }
        if self.waiting.iter().any(|waiting| waiting == dir) {
            let progress = self.fetching.as_ref().and_then(|f| f.progress.lock().ok());
            return progress.map_or(State::Waiting, |progress| State::Fetching(*progress));
        }
        if self.silent.contains(dir) {
            return State::NoSpeech;
        }
        self.failed
            .get(dir)
            .map_or(State::Idle, |error| State::Failed(error))
    }

    /// Finds out what the settings show.
    pub fn look_at_processors(&mut self) {
        self.speed = Speed::read(&self.model);
        if let (Gpu::NotAsked, Some(program)) = (&self.gpu, &self.program) {
            let mut program = recorder_system::background(program);
            self.gpu = Gpu::Asked(std::thread::spawn(move || {
                let output = program.arg("gpus").stdin(Stdio::null()).output().ok()?;
                let names = String::from_utf8(output.stdout).ok()?;
                names.lines().next().map(str::to_owned)
            }));
        }
    }

    /// Its name, once it is known that there is one.
    pub fn gpu(&self) -> Option<&str> {
        match &self.gpu {
            Gpu::Is(name) => name.as_deref(),
            Gpu::NotAsked | Gpu::Asked(_) => None,
        }
    }

    /// Nothing until both were measured, which happens at the first transcript.
    pub fn speed(&self) -> Option<&Speed> {
        self.speed.as_ref()
    }

    pub fn done(&self, dir: &Path) -> Option<Done> {
        self.done.get(dir).copied()
    }

    pub fn renamed(&mut self, from: &Path, to: &Path) {
        if let Some(done) = self.done.remove(from) {
            self.done.insert(to.to_owned(), done);
        }
        if self.silent.remove(from) {
            self.silent.insert(to.to_owned());
        }
    }

    /// Nothing new begins while a take is recorded, because the PC has enough to do then.
    /// Without a wish, whatever was found to be faster does the work. A take whose files are
    /// just being replaced has to wait.
    pub fn poll(
        &mut self,
        recording: bool,
        wanted: Option<Processor>,
        is_changing: impl Fn(&Path) -> bool,
    ) {
        if let Gpu::Asked(answer) = &self.gpu
            && answer.is_finished()
            && let Gpu::Asked(answer) = std::mem::replace(&mut self.gpu, Gpu::Is(None))
        {
            self.gpu = Gpu::Is(answer.join().unwrap_or_default());
        }
        if let Some(fetching) = self.fetching.take_if(|f| f.work.is_finished()) {
            let stopped = fetching.stop.load(Ordering::Relaxed);
            if let Ok(Err(error)) = fetching.work.join()
                && !stopped
            {
                for dir in std::mem::take(&mut self.waiting) {
                    self.fail(dir, error.to_string());
                }
            }
        }
        let ended = self
            .writing
            .as_mut()
            .map(|writing| writing.child.try_wait());
        if let Some(Ok(Some(status))) = ended
            && let Some(writing) = self.writing.take()
        {
            self.speed = Speed::read(&self.model);
            if status.success() {
                self.finished += 1;
                writing.heard.join().ok();
                let at = writing
                    .progress
                    .lock()
                    .map_or_else(|_| At::default(), |at| *at);
                if at.no_speech {
                    self.silent.insert(writing.dir);
                } else if let Some((by, since)) = at.by {
                    let took = since.elapsed();
                    self.done.insert(writing.dir, Done { by, took });
                }
            } else {
                let complaint = writing.complaint.join().unwrap_or_default();
                self.fail(writing.dir, complaint);
            }
        }
        if self.waiting.is_empty() || self.writing.is_some() || self.fetching.is_some() {
            return;
        }
        if !self.has_model() {
            self.fetch();
        } else if !recording
            && let Some(next) = self.waiting.iter().position(|dir| !is_changing(dir))
            && let Some(dir) = self.waiting.remove(next)
        {
            match self.write(&dir, wanted) {
                Ok(writing) => self.writing = Some(writing),
                Err(error) => self.fail(dir, error),
            }
        }
    }

    fn fail(&mut self, dir: PathBuf, why: String) {
        self.finished += 1;
        self.failed.insert(dir, why);
    }

    fn fetch(&mut self) {
        let progress = Arc::new(Mutex::new(Progress::Downloading(0.0)));
        let stop = Arc::new(AtomicBool::new(false));
        let (theirs, ends, folder) = (progress.clone(), stop.clone(), self.model.clone());
        self.fetching = Some(Fetching {
            progress,
            stop,
            work: std::thread::spawn(move || {
                let watcher = Watcher {
                    progress: &|now| {
                        if let Ok(mut progress) = theirs.lock() {
                            *progress = now;
                        }
                    },
                    stop: &ends,
                };
                if let Some(parent) = folder.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                Model::new().install(&folder, &watcher)
            }),
        });
    }

    fn write(&self, dir: &Path, wanted: Option<Processor>) -> Result<Writing, String> {
        let program = self.program.as_ref();
        let program = program.ok_or_else(|| words::NO_TRANSCRIBER.to_string())?;
        let mut child = recorder_system::background(program)
            .arg(&self.model)
            .arg(dir)
            .arg(wanted.map_or("auto", Processor::id))
            // It ends when this closes, even when this app dies.
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| error.to_string())?;
        let progress = Arc::new(Mutex::new(At::default()));
        let theirs = progress.clone();
        let (out, mut err) = (child.stdout.take(), child.stderr.take());
        let heard = std::thread::spawn(move || {
            let lines = out.map(|out| BufReader::new(out).lines());
            for part in lines.into_iter().flatten().map_while(Result::ok) {
                let Ok(mut at) = theirs.lock() else {
                    return;
                };
                // When the GPU fails, the CPU begins again.
                if let Some(processor) = Processor::from_id(&part) {
                    at.by = Some((processor, Instant::now()));
                    at.no_speech = false;
                } else if part == transcript::NO_SPEECH {
                    at.no_speech = true;
                } else if let Ok(part) = part.parse() {
                    at.part = part;
                }
            }
        });
        let complaint = std::thread::spawn(move || {
            let mut all = Vec::new();
            if let Some(err) = &mut err {
                err.read_to_end(&mut all).ok();
            }
            // The libraries may have talked before.
            let all = String::from_utf8_lossy(&all);
            all.lines().last().unwrap_or_default().to_owned()
        });
        Ok(Writing {
            dir: dir.to_owned(),
            child,
            progress,
            heard,
            complaint,
        })
    }
}

fn end(child: &mut Child) {
    child.kill().ok();
    child.wait().ok();
}

impl Drop for Transcriber {
    fn drop(&mut self) {
        if let Some(fetching) = &self.fetching {
            fetching.stop.store(true, Ordering::Relaxed);
        }
        if let Some(writing) = &mut self.writing {
            end(&mut writing.child);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    use super::*;

    /// Stands in for the real program: `good` succeeds, `bad` complains, `slow` never ends.
    const PROGRAM: &str = "#!/bin/sh
if [ $1 = gpus ]; then echo 'Fast GPU'; echo 'Slow GPU'; exit; fi
echo recommended=$3 > \"$1/asked\"
echo gpu
echo 0.5
case $2 in
*bad) echo 'a library talks' >&2; echo 'no sound' >&2; exit 1 ;;
*slow) exec sleep 60 ;;
*silent) echo no-speech; echo cpu; echo 1.0; echo no-speech; exit ;;
*quiet) echo no-speech ;;
esac
echo cpu
echo 1.0
echo done > \"$2/transcript.txt\"
";

    fn is_half_way(state: State<'_>) -> bool {
        matches!(
            state,
            State::Writing(At {
                part: 0.5,
                no_speech: false,
                by: Some((Processor::Gpu, _))
            })
        )
    }

    #[test]
    fn takes_are_written_down_in_order_and_only_after_the_recording() {
        let folder = std::env::temp_dir().join(format!("recorder-write-{}", std::process::id()));
        std::fs::remove_dir_all(&folder).ok();
        let names = ["good", "bad", "slow", "silent", "quiet", "model"];
        let [good, bad, slow, silent, quiet, model] = names.map(|n| folder.join(n));
        for dir in [&good, &bad, &slow, &silent, &quiet, &model] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let program = folder.join("program");
        std::fs::write(&program, PROGRAM).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();

        let mut transcriber = Transcriber::new(Some(program), model.clone());
        assert!(!transcriber.is_busy());
        for dir in [&bad, &good, &slow] {
            transcriber.add(dir);
        }
        transcriber.poll(true, None, |_| false);
        assert_eq!(transcriber.state(&bad), State::Waiting);
        let started = Instant::now();
        while !is_half_way(transcriber.state(&slow)) {
            assert!(started.elapsed() < Duration::from_secs(20));
            transcriber.poll(false, Some(Processor::Cpu), |_| false);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(transcriber.finished(), 2);
        assert_eq!(transcriber.state(&bad), State::Failed("no sound"));
        assert_eq!(transcriber.state(&good), State::Idle);
        assert!(good.join("transcript.txt").exists());
        let asked = std::fs::read_to_string(model.join("asked")).unwrap();
        assert_eq!(asked, "recommended=cpu\n");
        // The GPU gave up on it, so it was the CPU that did it.
        assert_eq!(transcriber.done(&good).unwrap().by, Processor::Cpu);
        assert_eq!(transcriber.done(&bad), None);
        transcriber.cancel(&slow);
        assert_eq!(transcriber.state(&slow), State::Idle);
        assert!(!transcriber.is_busy());

        assert_eq!(transcriber.gpu(), None);
        transcriber.look_at_processors();
        while transcriber.gpu().is_none() {
            assert!(started.elapsed() < Duration::from_secs(20));
            transcriber.poll(true, None, |_| false);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(transcriber.gpu(), Some("Fast GPU"));

        // Nobody spoke, which is no failure. The CPU has the last word on that.
        transcriber.cancel(&slow);
        for dir in [&silent, &quiet] {
            transcriber.add(dir);
        }
        while transcriber.is_busy() {
            assert!(started.elapsed() < Duration::from_secs(20));
            transcriber.poll(false, None, |_| false);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(transcriber.state(&silent), State::NoSpeech);
        assert_eq!(transcriber.done(&silent), None);
        assert_eq!(transcriber.state(&quiet), State::Idle);
        assert_eq!(transcriber.done(&quiet).unwrap().by, Processor::Cpu);

        transcriber.add(&bad);
        transcriber.add(&good);
        transcriber.poll(false, None, |dir| dir == bad);
        assert_eq!(transcriber.state(&bad), State::Waiting);
        assert!(matches!(transcriber.state(&good), State::Writing(_)));
        transcriber.cancel(&good);

        let mut without = Transcriber::new(None, model);
        without.add(&good);
        without.poll(false, None, |_| false);
        assert!(matches!(without.state(&good), State::Failed(_)));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
