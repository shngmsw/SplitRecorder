//! A take is judged by its files alone. Two sound cards with their own clocks hear the same
//! clicks, and the clicks must land on the same frame of every file.

#![expect(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    reason = "a failed helper is a failed test"
)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use recorder_core::Track;
use recorder_core::sound::{Batch, Packet};
use recorder_core::take::{PART_LENGTH, Take};
use recorder_core::time::{Frames, SAMPLE_RATE, Tick};

const ORIGIN: Tick = Tick::from_hns(987_654_321_000);
const TWO_MS: i64 = SAMPLE_RATE as i64 / 500;

/// A sound card that hears a click every `CLICK` seconds of real time.
struct Card {
    /// How much faster than real time its clock runs, in parts per million.
    ppm: f64,
    stamp: fn(Tick) -> Option<Tick>,
    /// Real time in seconds during which the card delivers nothing.
    silent: std::ops::Range<f64>,
    sent: u64,
}

const CLICK: f64 = 10.0;

impl Card {
    fn new(ppm: f64) -> Self {
        Self {
            ppm,
            stamp: Some,
            silent: 0.0..0.0,
            sent: 0,
        }
    }

    fn read(&mut self, track: Track, now: f64) -> Batch {
        let rate = f64::from(SAMPLE_RATE) * (1.0 + self.ppm / 1e6);
        let ready = (now * rate) as u64;
        let start = self.sent as f64 / rate;
        let samples = (self.sent..ready)
            .flat_map(|n| {
                let since_click = (n as f64 / rate) % CLICK;
                let on = (5.0..5.002).contains(&since_click);
                std::iter::repeat_n(if on { 0.8 } else { 0.0 }, track.channels().count())
            })
            .collect();
        self.sent = ready;
        let packets = if self.silent.contains(&now) {
            Vec::new()
        } else {
            vec![Packet::new(
                (self.stamp)(at(start)),
                track.channels(),
                samples,
            )]
        };
        Batch {
            read_at: at(now),
            packets,
        }
    }
}

fn at(seconds: f64) -> Tick {
    ORIGIN.plus(Duration::from_secs_f64(seconds))
}

struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("recorder-{test}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

struct Cards {
    mic: Card,
    pc: Card,
}

fn run(take: &mut Take, cards: &mut Cards, seconds: std::ops::Range<f64>) {
    let steps = (seconds.start * 100.0) as u32..(seconds.end * 100.0) as u32;
    for step in steps {
        let now = f64::from(step + 1) / 100.0;
        take.push(Track::Mic, &cards.mic.read(Track::Mic, now))
            .unwrap();
        take.push(Track::Pc, &cards.pc.read(Track::Pc, now))
            .unwrap();
        take.fill_idle(at(now)).unwrap();
    }
}

fn record(test: &str, mut cards: Cards, seconds: f64) -> [Vec<f32>; 2] {
    let folder = Folder::new(test);
    let mut take = Take::create(&folder.0, ORIGIN, PART_LENGTH).unwrap();
    run(&mut take, &mut cards, 0.0..seconds);
    let done = take.finish(at(seconds)).unwrap();
    [load(&done.mic[0]), load(&done.pc[0])]
}

/// The first channel.
fn load(path: &Path) -> Vec<f32> {
    let mut reader = hound::WavReader::open(path).unwrap();
    let channels = usize::from(reader.spec().channels);
    reader
        .samples::<i32>()
        .step_by(channels)
        .map(|s| s.unwrap() as f32 / 8_388_607.0)
        .collect()
}

fn clicks(track: &[f32]) -> Vec<i64> {
    let mut found = Vec::new();
    let mut n = 0;
    while n < track.len() {
        if track[n].abs() > 0.4 {
            found.push(n as i64);
            n += SAMPLE_RATE as usize;
        } else {
            n += 1;
        }
    }
    found
}

fn expected_clicks(seconds: f64) -> Vec<i64> {
    (0..)
        .map(|n| f64::from(n) * CLICK + 5.0)
        .take_while(|t| *t < seconds)
        .map(|t| (t * f64::from(SAMPLE_RATE)) as i64)
        .collect()
}

fn assert_on_time(track: &[f32], seconds: f64) {
    let (got, want) = (clicks(track), expected_clicks(seconds));
    assert_eq!(got.len(), want.len(), "{got:?}");
    for (got, want) in got.iter().zip(&want) {
        assert!((got - want).abs() <= TWO_MS, "click at {got}, not {want}");
    }
}

#[test]
fn tracks_stay_lined_up_when_the_sound_cards_disagree_about_time() {
    let tracks = record(
        "drift",
        Cards {
            mic: Card::new(150.0),
            pc: Card::new(-150.0),
        },
        600.0,
    );
    assert_eq!(tracks[0].len(), tracks[1].len());
    assert!((tracks[0].len() as i64 - 600 * i64::from(SAMPLE_RATE)).abs() <= TWO_MS);
    for track in &tracks {
        assert_on_time(track, 600.0);
    }
}

#[test]
fn a_quiet_pc_does_not_shift_what_comes_after() {
    let mut pc = Card::new(20.0);
    pc.silent = 12.0..33.0;
    let tracks = record(
        "quiet",
        Cards {
            mic: Card::new(0.0),
            pc,
        },
        50.0,
    );
    assert_eq!(tracks[0].len(), tracks[1].len());
    let heard = clicks(&tracks[1]);
    let want = expected_clicks(50.0);
    assert_eq!(heard.len(), 3, "{heard:?}");
    for (got, want) in heard.iter().zip([want[0], want[3], want[4]]) {
        assert!((got - want).abs() <= TWO_MS);
    }
}

#[test]
fn nonsense_times_from_a_device_are_not_believed() {
    let stamps: [fn(Tick) -> Option<Tick>; 4] = [
        |_| None,
        |_| Some(Tick::from_hns(0)),
        |_| Some(ORIGIN),
        |t| Some(Tick::from_hns(t.hns() * 3)),
    ];
    for (n, stamp) in stamps.into_iter().enumerate() {
        let mut mic = Card::new(50.0);
        mic.stamp = stamp;
        let pc = Card::new(0.0);
        let tracks = record(&format!("stamps{n}"), Cards { mic, pc }, 60.0);
        assert_on_time(&tracks[0], 60.0);
    }
}

#[test]
fn a_crash_loses_at_most_two_seconds_and_the_tracks_still_line_up() {
    let folder = Folder::new("crash");
    let mut pc = Card::new(0.0);
    pc.silent = 8.0..99.0;
    let mut cards = Cards {
        mic: Card::new(0.0),
        pc,
    };
    let mut take = Take::create(&folder.0, ORIGIN, PART_LENGTH).unwrap();
    run(&mut take, &mut cards, 0.0..12.0);

    // What a dead process leaves behind at any moment: the files as they are, never finished.
    let saved = Folder::new("crash-copy");
    for died_at in 13_u32..=18 {
        run(
            &mut take,
            &mut cards,
            f64::from(died_at - 1)..f64::from(died_at),
        );
        for name in ["mic.wav", "pc.wav"] {
            std::fs::copy(folder.0.join(name), saved.0.join(name)).unwrap();
            let track = load(&saved.0.join(name));
            let kept = track.len() / SAMPLE_RATE as usize;
            assert!(kept as u32 >= died_at - 2, "{name}: {kept} of {died_at} s");
            assert_eq!(clicks(&track)[0], expected_clicks(6.0)[0]);
        }
    }
    drop(take);
}

#[test]
fn a_long_take_splits_every_track_at_the_same_frame() {
    let folder = Folder::new("parts");
    let mut cards = Cards {
        mic: Card::new(100.0),
        pc: Card::new(-100.0),
    };
    let part = Frames::from_millis(7_000);
    let mut take = Take::create(&folder.0, ORIGIN, part).unwrap();
    run(&mut take, &mut cards, 0.0..20.0);
    let done = take.finish(at(20.0)).unwrap();
    for paths in [&done.mic, &done.pc] {
        let parts: Vec<Vec<f32>> = paths.iter().map(|p| load(p)).collect();
        let lengths: Vec<usize> = parts.iter().map(Vec::len).collect();
        assert_eq!(lengths[..2], [336_000, 336_000]);
        assert!((lengths[2] as i64 - 288_000).abs() <= TWO_MS);
        assert_on_time(&parts.concat(), 20.0);
    }
}
