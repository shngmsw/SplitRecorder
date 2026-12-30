//! The recorder as the app uses it: real threads, real files, pretend sound cards.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use recorder_core::Track;
use recorder_core::check::check;
use recorder_core::demo::{DemoClock, DemoSource};
use recorder_core::recorder::{
    CaptureError, Health, Inputs, Listening, Recording, Source, StartError, Stream,
};
use recorder_core::sound::{Batch, Channels, Packet};
use recorder_core::time::{Clock, Tick};

fn folder(test: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("recorder-rec-{}", std::process::id()))
        .join(test);
    std::fs::remove_dir_all(&dir).ok();
    dir
}

fn pause(millis: u64) {
    std::thread::sleep(Duration::from_millis(millis));
}

#[test]
fn stopping_leaves_the_mic_and_the_pc_in_two_equally_long_files() {
    let (clock, dir) = (DemoClock::default(), folder("files"));
    let recording = Recording::start(Arc::new(clock), clock.inputs(), &dir).unwrap();
    pause(1_200);
    let peaks: Vec<f32> = recording.status().iter().map(|t| t.peak).collect();
    let length = recording.stop().unwrap().length;

    let files = check(&dir, &recorder_core::file::Files::default()).unwrap();
    let names: Vec<_> = files
        .iter()
        .map(|f| f.path.file_name().unwrap().to_str().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["mic.wav", "pc.wav"]);
    assert!(files.iter().all(|f| f.length == length));
    assert!(length.duration() >= Duration::from_millis(1_150));
    assert!(peaks.iter().all(|p| *p > 0.2), "{peaks:?}");
}

struct Broken;

impl Source for Broken {
    fn open(&self) -> Result<Box<dyn Stream>, CaptureError> {
        Err(CaptureError("no device".into()))
    }
}

#[test]
fn a_missing_device_stops_the_start_and_leaves_no_folder() {
    let (clock, dir) = (DemoClock::default(), folder("missing"));
    let inputs = Inputs {
        mic: Box::new(Broken),
        ..clock.inputs()
    };
    let result = Recording::start(Arc::new(clock), inputs, &dir);
    assert!(matches!(result, Err(StartError::Input { track, .. }) if track == Track::Mic));
    assert!(!dir.exists());
}

#[test]
fn an_existing_take_is_never_overwritten() {
    let (clock, dir) = (DemoClock::default(), folder("existing"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("mic.wav"), "precious").unwrap();
    assert!(Recording::start(Arc::new(clock), clock.inputs(), &dir).is_err());
    assert_eq!(std::fs::read(dir.join("mic.wav")).unwrap(), b"precious");
}

/// Goes away once after half a second and refuses to open twice.
struct Unplugged {
    inner: DemoSource,
    opens: Arc<AtomicUsize>,
}

struct UnpluggedStream {
    inner: Box<dyn Stream>,
    reads_left: usize,
}

impl Source for Unplugged {
    fn open(&self) -> Result<Box<dyn Stream>, CaptureError> {
        let n = self.opens.fetch_add(1, Ordering::Relaxed);
        if n == 1 || n == 2 {
            return Err(CaptureError("unplugged".into()));
        }
        Ok(Box::new(UnpluggedStream {
            inner: self.inner.open()?,
            reads_left: if n == 0 { 40 } else { usize::MAX },
        }))
    }
}

impl Stream for UnpluggedStream {
    fn read(&mut self) -> Result<Batch, CaptureError> {
        self.reads_left -= 1;
        if self.reads_left == 0 {
            return Err(CaptureError("unplugged".into()));
        }
        self.inner.read()
    }
}

#[test]
fn an_unplugged_headset_comes_back_into_the_same_file() {
    let (clock, dir) = (DemoClock::default(), folder("unplugged"));
    let inputs = Inputs {
        mic: Box::new(Unplugged {
            inner: DemoSource {
                clock,
                channels: Channels::Mono,
                hz: 440.0,
            },
            opens: Arc::default(),
        }),
        ..clock.inputs()
    };
    let recording = Recording::start(Arc::new(clock), inputs, &dir).unwrap();
    pause(900);
    assert!(matches!(
        recording.status()[0].health,
        Health::Reconnecting(_)
    ));
    pause(1_600);
    let mic = &recording.status()[0];
    assert_eq!(mic.health, Health::Good);
    assert!(mic.peak > 0.0);
    recording.stop().unwrap();
    let files = check(&dir, &recorder_core::file::Files::default()).unwrap();
    assert_eq!(files[0].length, files[1].length);
}

#[test]
fn closing_the_app_keeps_the_recording() {
    let (clock, dir) = (DemoClock::default(), folder("closed"));
    let recording = Recording::start(Arc::new(clock), clock.inputs(), &dir).unwrap();
    pause(300);
    drop(recording);
    assert!(
        check(&dir, &recorder_core::file::Files::default()).unwrap()[0]
            .length
            .duration()
            >= Duration::from_millis(250)
    );
}

/// Every sample says when it was captured, so a file shows what was lost or moved.
struct Dated(DemoClock, Channels);

struct DatedStream {
    clock: DemoClock,
    channels: Channels,
    sent: Tick,
}

const RAMP: i64 = 48_000;

fn dated(tick: Tick) -> f32 {
    let frame = tick.frames_since(Tick::from_hns(0)).rem_euclid(RAMP);
    0.25 + 0.5 * frame as f32 / RAMP as f32
}

impl Source for Dated {
    fn open(&self) -> Result<Box<dyn Stream>, CaptureError> {
        Ok(Box::new(DatedStream {
            clock: self.0,
            channels: self.1,
            sent: self.0.now(),
        }))
    }
}

impl Stream for DatedStream {
    fn read(&mut self) -> Result<Batch, CaptureError> {
        pause(10);
        let read_at = self.clock.now();
        let start = self.sent;
        let mut samples = Vec::new();
        // One frame is 208.33 ticks. Whole packets of 48 frames keep the tick exact.
        while self.sent.plus(Duration::from_millis(1)) <= read_at {
            for n in 0..48 {
                let level = dated(
                    self.sent
                        .plus(Duration::from_nanos(n * 1_000_000 / 48 + 100)),
                );
                samples.extend(std::iter::repeat_n(level, self.channels.count()));
            }
            self.sent = self.sent.plus(Duration::from_millis(1));
        }
        Ok(Batch {
            read_at,
            packets: vec![Packet::new(Some(start), self.channels, samples)],
        })
    }
}

#[test]
fn only_what_is_heard_after_the_button_is_in_the_files() {
    let (clock, dir) = (DemoClock::default(), folder("listening"));
    let inputs = Inputs {
        mic: Box::new(Dated(clock, Channels::Mono)),
        pc: Box::new(Dated(clock, Channels::Stereo)),
    };
    let listening = Listening::start(Arc::new(clock), inputs).unwrap();
    pause(400);
    assert!(listening.status().iter().all(|t| t.peak > 0.2));
    assert!(!dir.exists(), "listening wrote something");

    let pressed = clock.now();
    let recording = listening.record(&dir).unwrap();
    pause(400);
    recording.stop().unwrap();
    let load = |name: &str| -> Vec<f32> {
        let mut reader = hound::WavReader::open(dir.join(name)).unwrap();
        let channels = usize::from(reader.spec().channels);
        let samples = reader.samples::<i32>().step_by(channels);
        samples.map(|s| s.unwrap() as f32 / 8_388_607.0).collect()
    };
    for track in [load("mic.wav"), load("pc.wav")] {
        // The files run on from the press with nothing missing, to within two milliseconds.
        for (n, sample) in track.iter().enumerate().take(16_000).skip(48) {
            let at = pressed.plus(Duration::from_nanos(n as u64 * 1_000_000 / 48));
            let off = (sample - dated(at)).abs();
            assert!(off < 0.5 * 96.0 / RAMP as f32 || off > 0.49, "{n}: {off}");
        }
    }
}

/// Counts how many of its streams are open.
struct Counted(DemoSource, Arc<AtomicUsize>);

struct CountedStream(Box<dyn Stream>, Arc<AtomicUsize>);

impl Source for Counted {
    fn open(&self) -> Result<Box<dyn Stream>, CaptureError> {
        let stream = self.0.open()?;
        self.1.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(CountedStream(stream, self.1.clone())))
    }
}

impl Stream for CountedStream {
    fn read(&mut self) -> Result<Batch, CaptureError> {
        self.0.read()
    }
}

impl Drop for CountedStream {
    fn drop(&mut self) {
        self.1.fetch_sub(1, Ordering::SeqCst);
    }
}

#[test]
fn closing_the_app_or_stopping_lets_go_of_the_devices() {
    let (clock, dir) = (DemoClock::default(), folder("released"));
    let open = Arc::new(AtomicUsize::new(0));
    let counted = |channels| {
        let hz = 440.0;
        let source = DemoSource {
            clock,
            channels,
            hz,
        };
        Box::new(Counted(source, open.clone()))
    };
    let listen = || {
        let inputs = Inputs {
            mic: counted(Channels::Mono),
            pc: counted(Channels::Stereo),
        };
        Listening::start(Arc::new(clock), inputs).unwrap()
    };
    let listening = listen();
    assert_eq!(open.load(Ordering::SeqCst), 2);
    drop(listening);
    assert_eq!(open.load(Ordering::SeqCst), 0);

    // The same streams go on into the take: nothing is opened twice.
    let recording = listen().record(&dir).unwrap();
    assert_eq!(open.load(Ordering::SeqCst), 2);
    recording.stop().unwrap();
    assert_eq!(open.load(Ordering::SeqCst), 0);
}
