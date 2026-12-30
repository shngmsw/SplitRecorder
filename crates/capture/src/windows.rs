use recorder_words::{self as words, Message};
use std::collections::VecDeque;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use recorder_core::Track;
use recorder_core::apps::copies;
use recorder_core::file::Files;
use recorder_core::mix::Mix;
use recorder_core::recorder::{CaptureError, Inputs, Source, Stream};
use recorder_core::sound::{Batch, Packet};
use recorder_core::time::{Clock, SAMPLE_RATE, Tick};
use wasapi::{
    AudioCaptureClient, AudioClient, BufferFlags, Device, DeviceEnumerator, Direction, Role,
    SampleType, SessionState, StreamMode, WasapiError, WaveFormat,
};

use crate::{Mic, MicChoice, MicId, PcChoice};

/// Room for a busy PC to be late in, in 100 ns units.
const BUFFER_HNS: i64 = 2_000_000;
const READ_EVERY: Duration = Duration::from_millis(10);
const CHECK_DEFAULT_EVERY: Duration = Duration::from_secs(1);
const LOOK_FOR_PLAYERS_EVERY: Duration = Duration::from_millis(500);

#[path = "apps.rs"]
mod apps;
#[path = "counter.rs"]
mod counter;
#[path = "mp3.rs"]
mod mp3;
#[path = "speaker.rs"]
mod speaker;

pub use apps::apps;
pub use speaker::speaker;

pub fn files() -> Files {
    mp3::load().map_or_else(Files::default, |mp3| Files::with_mp3(Arc::new(mp3)))
}

trait Explain<T> {
    fn explain(self, what: Message) -> Result<T, CaptureError>;
}

impl<T> Explain<T> for Result<T, WasapiError> {
    fn explain(self, what: Message) -> Result<T, CaptureError> {
        self.map_err(|error| CaptureError(words::because(what, error).into()))
    }
}

/// The performance counter, which is what WASAPI stamps packets with.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Tick {
        static FREQUENCY: OnceLock<i64> = OnceLock::new();
        let frequency =
            *FREQUENCY.get_or_init(|| counter::read(counter::QueryPerformanceFrequency));
        let ticks = i128::from(counter::read(counter::QueryPerformanceCounter));
        let hns = ticks * 10_000_000 / i128::from(frequency.max(1));
        Tick::from_hns(u64::try_from(hns).unwrap_or(0))
    }
}

fn devices() -> Result<DeviceEnumerator, CaptureError> {
    windows_core::init_mta()
        .map_err(|error| CaptureError(words::because(words::NO_SOUND_SYSTEM, error).into()))?;
    DeviceEnumerator::new().explain(words::NO_DEVICES)
}

pub fn mics() -> Result<Vec<Mic>, CaptureError> {
    list(&devices()?, Direction::Capture)
}

fn list(devices: &DeviceEnumerator, direction: Direction) -> Result<Vec<Mic>, CaptureError> {
    let found = devices
        .get_device_collection(direction)
        .explain(words::CANNOT_LIST_DEVICES)?;
    (0..found
        .get_nbr_devices()
        .explain(words::CANNOT_LIST_DEVICES)?)
        .map(|n| {
            let device = found
                .get_device_at_index(n)
                .explain(words::CANNOT_LIST_DEVICES)?;
            Ok(Mic {
                id: MicId(device.get_id().explain(words::CANNOT_LIST_DEVICES)?),
                name: device
                    .get_friendlyname()
                    .explain(words::CANNOT_LIST_DEVICES)?,
            })
        })
        .collect()
}

pub fn sound_settings() -> Result<Vec<String>, CaptureError> {
    let devices = devices()?;
    let mut settings = Vec::new();
    for direction in [Direction::Render, Direction::Capture] {
        for device in list(&devices, direction)? {
            settings.push(format!("{direction:?} {}", device.id.as_str()));
        }
        for role in [Role::Console, Role::Multimedia, Role::Communications] {
            let id = devices
                .get_default_device_for_role(direction, role)
                .and_then(|device| device.get_id())
                .unwrap_or_default();
            settings.push(format!("{direction:?} {role:?} default {id}"));
        }
    }
    Ok(settings)
}

pub fn inputs(mic: MicChoice, pc: PcChoice) -> Inputs {
    Inputs {
        mic: Box::new(MicSource(mic)),
        pc: Box::new(PcSource(pc)),
    }
}

struct MicSource(MicChoice);

impl Source for MicSource {
    fn open(&self) -> Result<Box<dyn Stream>, CaptureError> {
        let devices = devices()?;
        match &self.0 {
            MicChoice::SystemDefault => open_default(devices, Direction::Capture, Track::Mic),
            MicChoice::Device(id) => {
                let device = devices
                    .get_device(id.as_str())
                    .explain(words::MIC_NOT_FOUND)?;
                Ok(Box::new(OpenStream::start(
                    device_client(&device)?,
                    Track::Mic,
                    None,
                )?))
            }
        }
    }
}

struct PcSource(PcChoice);

impl Source for PcSource {
    fn open(&self) -> Result<Box<dyn Stream>, CaptureError> {
        let mut players = Players {
            devices: devices()?,
            choice: self.0.clone(),
            opened: Vec::new(),
            mix: Mix::new(Track::Pc.channels(), SystemClock.now()),
            checked: Instant::now(),
        };
        players.look()?;
        Ok(Box::new(players))
    }
}

/// Everything the PC plays, or everything one app plays.
struct Players {
    devices: DeviceEnumerator,
    choice: PcChoice,
    /// In the order of the parts of `mix`.
    opened: Vec<(Place, OpenStream)>,
    mix: Mix,
    checked: Instant,
}

/// Something that can be listened to.
#[derive(Clone, PartialEq, Eq)]
enum Place {
    /// A speaker or a headset, by its id.
    Device(String),
    /// An app with all its helpers, by its process.
    App(u32),
}

impl Players {
    /// Windows can hand over every other app's sound without naming a device, but leaves out
    /// what apps mark as a call. Teams does that, so the other people would be missing.
    /// Everything is therefore read from each device that is in use.
    fn wanted(&self) -> Vec<Place> {
        match &self.choice {
            PcChoice::Everything => in_use(&self.devices)
                .into_iter()
                .map(Place::Device)
                .collect(),
            PcChoice::App(app) => copies(&apps::processes(), &app.exe)
                .into_iter()
                .map(|process| Place::App(process.id))
                .collect(),
        }
    }

    fn open(&self, place: &Place) -> Result<OpenStream, CaptureError> {
        let client = match place {
            Place::Device(id) => {
                let device = self.devices.get_device(id);
                device_client(&device.explain(words::CANNOT_OPEN_DEVICE)?)?
            }
            Place::App(process) => AudioClient::new_application_loopback_client(*process, true)
                .join()
                .explain(words::CANNOT_RECORD_APP)?,
        };
        OpenStream::start(client, Track::Pc, None)
    }

    /// Opens what is new. One place that does not open is no reason to lose the others.
    fn look(&mut self) -> Result<(), CaptureError> {
        self.checked = Instant::now();
        let wanted = self.wanted();
        let is_app = matches!(self.choice, PcChoice::App(_));
        if is_app {
            // An app that has ended never says so. A device does.
            while let Some(n) = self.opened.iter().position(|(p, _)| !wanted.contains(p)) {
                self.close(n);
            }
        }
        let mut failed = None;
        for place in &wanted {
            if self.opened.iter().any(|(opened, _)| opened == place) {
                continue;
            }
            match self.open(place) {
                Ok(stream) => {
                    self.opened.push((place.clone(), stream));
                    self.mix.add();
                }
                Err(error) => failed = Some(error),
            }
        }
        match failed {
            Some(error) if self.opened.is_empty() => Err(error),
            // The app can be started later, also in the middle of a take.
            None if self.opened.is_empty() && !is_app => Err(CaptureError(words::NO_OUTPUT.into())),
            _ => Ok(()),
        }
    }

    fn close(&mut self, n: usize) {
        self.opened.remove(n);
        self.mix.remove(n);
    }

    fn collect(&mut self) -> Result<(), CaptureError> {
        let mut n = 0;
        while let Some((_, stream)) = self.opened.get_mut(n) {
            if let Ok(batch) = stream.read_ready() {
                self.mix.push(n, &batch);
                n += 1;
            } else {
                self.close(n);
            }
        }
        if self.checked.elapsed() >= LOOK_FOR_PLAYERS_EVERY {
            self.look()?;
        }
        Ok(())
    }
}

impl Stream for Players {
    fn read(&mut self) -> Result<Batch, CaptureError> {
        std::thread::sleep(READ_EVERY);
        self.collect()?;
        Ok(self.mix.take(SystemClock.now()))
    }

    fn read_rest(&mut self) -> Result<Batch, CaptureError> {
        self.collect()?;
        Ok(self.mix.take_rest(SystemClock.now()))
    }
}

/// The default devices, also before anything plays, and every other one that plays.
fn in_use(devices: &DeviceEnumerator) -> Vec<String> {
    let default = [Role::Console, Role::Communications]
        .into_iter()
        .filter_map(|role| {
            devices
                .get_default_device_for_role(Direction::Render, role)
                .ok()
        });
    let playing = devices
        .get_device_collection(Direction::Render)
        .into_iter()
        .flat_map(|all| {
            (0..all.get_nbr_devices().unwrap_or(0))
                .filter_map(|n| all.get_device_at_index(n).ok())
                .filter(|device| is_playing(device).unwrap_or(false))
                .collect::<Vec<_>>()
        });
    let mut found: Vec<String> = Vec::new();
    for id in default.chain(playing).flat_map(|device| device.get_id()) {
        if !found.contains(&id) {
            found.push(id);
        }
    }
    found
}

fn is_playing(device: &Device) -> Result<bool, WasapiError> {
    let sessions = device
        .get_iaudiosessionmanager()?
        .get_audiosessionenumerator()?;
    Ok((0..sessions.get_count()?).any(|n| {
        let state = sessions.get_session(n).and_then(|one| one.get_state());
        matches!(state, Ok(SessionState::Active))
    }))
}

fn open_default(
    devices: DeviceEnumerator,
    direction: Direction,
    track: Track,
) -> Result<Box<dyn Stream>, CaptureError> {
    let device = devices
        .get_default_device(direction)
        .explain(words::NO_DEFAULT_DEVICE)?;
    let follow = FollowDefault {
        id: device.get_id().explain(words::CANNOT_READ_DEVICE)?,
        devices,
        direction,
        checked: Instant::now(),
    };
    let client = device_client(&device)?;
    Ok(Box::new(OpenStream::start(client, track, Some(follow))?))
}

fn device_client(device: &Device) -> Result<AudioClient, CaptureError> {
    device.get_iaudioclient().explain(words::CANNOT_OPEN_DEVICE)
}

struct FollowDefault {
    devices: DeviceEnumerator,
    direction: Direction,
    id: String,
    checked: Instant,
}

impl FollowDefault {
    fn check(&mut self) -> Result<(), CaptureError> {
        if self.checked.elapsed() < CHECK_DEFAULT_EVERY {
            return Ok(());
        }
        self.checked = Instant::now();
        let now = self
            .devices
            .get_default_device(self.direction)
            .and_then(|device| device.get_id())
            .explain(words::NO_DEFAULT_DEVICE)?;
        if now == self.id {
            Ok(())
        } else {
            Err(CaptureError(words::DEFAULT_CHANGED.into()))
        }
    }
}

struct OpenStream {
    client: AudioClient,
    capture: AudioCaptureClient,
    track: Track,
    follow: Option<FollowDefault>,
    bytes: VecDeque<u8>,
}

impl OpenStream {
    fn start(
        mut client: AudioClient,
        track: Track,
        follow: Option<FollowDefault>,
    ) -> Result<Self, CaptureError> {
        let format = WaveFormat::new(
            32,
            32,
            SampleType::Float,
            SAMPLE_RATE as usize,
            track.channels().count(),
            None,
        );
        let mode = StreamMode::PollingShared {
            autoconvert: true,
            buffer_duration_hns: BUFFER_HNS,
        };
        client
            .initialize_client(&format, Direction::Capture, mode, None)
            .explain(words::CANNOT_OPEN_DEVICE)?;
        let capture = client
            .get_audiocaptureclient()
            .explain(words::CANNOT_START)?;
        client.start_stream().explain(words::CANNOT_START)?;
        Ok(Self {
            client,
            capture,
            track,
            follow,
            bytes: VecDeque::new(),
        })
    }

    fn packet(&mut self, flags: BufferFlags, timestamp: u64) -> Packet {
        let (four_bytes, _) = self.bytes.make_contiguous().as_chunks::<4>();
        let samples = four_bytes
            .iter()
            // Windows leaves the bytes of a silent packet undefined.
            .map(|bytes| {
                if flags.silent {
                    0.0
                } else {
                    f32::from_le_bytes(*bytes)
                }
            })
            .map(|sample| if sample.is_finite() { sample } else { 0.0 })
            .collect();
        self.bytes.clear();
        let stamp = (!flags.timestamp_error).then(|| Tick::from_hns(timestamp));
        Packet::new(stamp, self.track.channels(), samples)
    }

    fn read_ready(&mut self) -> Result<Batch, CaptureError> {
        let mut packets = Vec::new();
        while self
            .capture
            .get_next_packet_size()
            .explain(words::DEVICE_LOST)?
            .is_some_and(|frames| frames > 0)
        {
            let info = self
                .capture
                .read_from_device_to_deque(&mut self.bytes)
                .explain(words::DEVICE_LOST)?;
            packets.push(self.packet(info.flags, info.timestamp));
        }
        Ok(Batch {
            read_at: SystemClock.now(),
            packets,
        })
    }
}

impl Stream for OpenStream {
    fn read(&mut self) -> Result<Batch, CaptureError> {
        std::thread::sleep(READ_EVERY);
        if let Some(follow) = &mut self.follow {
            follow.check()?;
        }
        self.read_ready()
    }
}

impl Drop for OpenStream {
    fn drop(&mut self) {
        self.client.stop_stream().ok();
    }
}
