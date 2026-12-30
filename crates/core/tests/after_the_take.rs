//! What happens to a take once it is on disk.
#![expect(clippy::unwrap_used, reason = "a failed helper is a failed test")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use recorder_core::Track;
use recorder_core::convert::{ConvertError, Wanted, Watcher, convert};
use recorder_core::file::{FULL_SCALE, Files, Format, Reader};
use recorder_core::play::Playback;
use recorder_core::saved::{RenameError, Saved, Voice, list, rename};
use recorder_core::sound::Channels;
use recorder_core::time::Frames;

const MIC: Voice = Voice::Track(Track::Mic);
const PC: Voice = Voice::Track(Track::Pc);
const SECOND: usize = 48_000;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("recorder-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn take(&self, name: &str) -> PathBuf {
        let dir = self.0.join(name);
        std::fs::create_dir(&dir).unwrap();
        dir
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn channels(voice: Voice) -> Channels {
    if voice == MIC {
        Channels::Mono
    } else {
        Channels::Stereo
    }
}

/// A tone with a little noise, so that nothing about it is easy to compress by accident.
fn tone(frames: usize, step: f32, height: f32, channels: Channels) -> Vec<i32> {
    let mut noise = 1_u32;
    (0..frames)
        .flat_map(|n| {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let hiss = (noise >> 24) as i32;
            let sample = ((n as f32 * step).sin() * height * FULL_SCALE as f32) as i32;
            [sample - hiss, hiss - sample]
                .into_iter()
                .take(channels.count())
        })
        .collect()
}

fn write(dir: &Path, voice: Voice, part: usize, samples: &[i32]) {
    let path = dir.join(voice.file_name(part, Format::Wav));
    let files = Files::default();
    let mut writer = files.create(&path, Format::Wav, channels(voice)).unwrap();
    writer.write(samples).unwrap();
    writer.finish().unwrap();
}

fn read(dir: &Path, voice: Voice, part: usize, format: Format) -> Vec<i32> {
    let path = dir.join(voice.file_name(part, format));
    all(&mut *Files::default().open(&path, format).unwrap())
}

fn all(reader: &mut dyn Reader) -> Vec<i32> {
    let mut out = Vec::new();
    loop {
        let before = out.len();
        reader.read(1_000, &mut out).unwrap();
        if out.len() == before {
            return out;
        }
    }
}

fn run(dir: &Path, format: Format, mix: bool) -> Result<(), ConvertError> {
    let watcher = Watcher {
        progress: &|_| {},
        stop: &AtomicBool::new(false),
    };
    convert(dir, Wanted { format, mix }, &Files::default(), &watcher)
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn flac_keeps_every_sample_and_only_then_replaces_the_wav() {
    let folder = Folder::new("flac");
    let dir = folder.take("a");
    let mic = tone(3 * SECOND + 7, 0.05, 0.7, Channels::Mono);
    let pc = tone(3 * SECOND + 7, 0.02, 0.9, Channels::Stereo);
    std::fs::write(dir.join("mic.unfinished.flac"), "from a crash").unwrap();
    write(&dir, MIC, 1, &mic);
    write(&dir, PC, 1, &pc);

    run(&dir, Format::Flac, false).unwrap();
    assert_eq!(names(&dir), ["mic.flac", "pc.flac"]);
    assert_eq!(read(&dir, MIC, 1, Format::Flac), mic);
    assert_eq!(read(&dir, PC, 1, Format::Flac), pc);
    run(&dir, Format::Flac, false).unwrap();
    assert_eq!(names(&dir), ["mic.flac", "pc.flac"]);
}

#[test]
fn a_conversion_that_fails_or_is_stopped_leaves_the_recording_alone() {
    let folder = Folder::new("failed");
    let dir = folder.take("a");
    let sound = tone(SECOND, 0.05, 0.5, Channels::Mono);
    write(&dir, MIC, 1, &sound);
    // This PC cannot write MP3.
    assert!(run(&dir, Format::Mp3, false).is_err());
    assert_eq!(names(&dir), ["mic.wav"]);

    let seen = AtomicU32::new(0);
    let stop = AtomicBool::new(false);
    let watcher = Watcher {
        progress: &|_| {
            seen.fetch_add(1, Ordering::Relaxed);
            stop.store(true, Ordering::Relaxed);
        },
        stop: &stop,
    };
    let wanted = Wanted {
        format: Format::Flac,
        mix: true,
    };
    let stopped = convert(&dir, wanted, &Files::default(), &watcher);
    assert!(matches!(stopped, Err(ConvertError::Stopped)));
    assert!(seen.load(Ordering::Relaxed) > 0);
    assert_eq!(names(&dir), ["mic.wav"]);
    assert_eq!(read(&dir, MIC, 1, Format::Wav), sound);
}

#[test]
fn the_mix_holds_both_tracks_without_distortion() {
    let folder = Folder::new("mix");
    let dir = folder.take("a");
    // Too loud together in the second part, so both parts become quieter by the same amount.
    let (quiet, loud) = (vec![1_000_000; SECOND], vec![6_000_000; SECOND]);
    let stereo = |left: i32, right: i32| [left, right].repeat(SECOND);
    write(&dir, MIC, 1, &quiet);
    write(&dir, PC, 1, &stereo(500_000, -500_000));
    write(&dir, MIC, 2, &loud);
    write(&dir, PC, 2, &stereo(6_000_000, 0));

    run(&dir, Format::Wav, true).unwrap();
    assert_eq!(
        names(&dir),
        [
            "mic-2.wav",
            "mic.wav",
            "mix-2.wav",
            "mix.wav",
            "pc-2.wav",
            "pc.wav"
        ]
    );
    let gain = FULL_SCALE as f32 / 12_000_000.0;
    let near = |found: &[i32], wanted: [f32; 2]| {
        assert_eq!(found.len(), 2 * SECOND);
        for (sample, wanted) in found.iter().zip(wanted.into_iter().cycle()) {
            assert!((*sample as f32 - wanted * gain).abs() <= 2.0, "{sample}");
        }
    };
    near(
        &read(&dir, Voice::Mix, 1, Format::Wav),
        [1_500_000.0, 500_000.0],
    );
    near(
        &read(&dir, Voice::Mix, 2, Format::Wav),
        [12_000_000.0, 6_000_000.0],
    );
}

#[test]
fn a_take_plays_as_one_sound_from_any_place() {
    let folder = Folder::new("play");
    let dir = folder.take("a");
    let ramp = |from: i32| (from..from + SECOND as i32).collect::<Vec<_>>();
    write(&dir, MIC, 1, &ramp(0));
    write(&dir, MIC, 2, &ramp(SECOND as i32));
    run(&dir, Format::Flac, false).unwrap();
    let take = Saved::read(&dir).unwrap().unwrap();
    assert_eq!(
        take.length(&Files::default()),
        Frames::new(2 * SECOND as u64)
    );

    let mut playback = Playback::open(&take, &Files::default()).unwrap();
    let whole = all(&mut playback);
    let wanted: Vec<i32> = (0..2 * SECOND as i32).flat_map(|n| [n, n]).collect();
    assert_eq!(whole, wanted);
    for start in [0, 10, SECOND - 1, SECOND, SECOND + 4_567] {
        playback.seek(Frames::new(start as u64)).unwrap();
        let mut some = Vec::new();
        playback.read(3, &mut some).unwrap();
        let n = start as i32;
        assert_eq!(some, [n, n, n + 1, n + 1, n + 2, n + 2], "{start}");
    }
    playback.seek(Frames::new(9 * SECOND as u64)).unwrap();
    assert!(all(&mut playback).is_empty());
}

#[test]
fn the_list_has_takes_and_nothing_else() {
    let folder = Folder::new("list");
    assert!(list(&folder.0.join("missing")).unwrap().is_empty());
    let first = folder.take("first");
    write(&first, MIC, 1, &[0; 48]);
    std::fs::write(folder.take("photos").join("mic.jpg"), "x").unwrap();
    std::fs::write(folder.take("songs").join("song-2.wav"), "x").unwrap();
    std::fs::write(folder.0.join("mic.wav"), "x").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    let second = folder.take("second");
    write(&second, PC, 1, &[0; 96]);

    let found = list(&folder.0).unwrap();
    let dirs: Vec<&Path> = found.iter().map(|take| take.dir.as_path()).collect();
    assert_eq!(dirs, [second.as_path(), first.as_path()]);
}

#[test]
fn a_new_name_never_replaces_another_take() {
    let folder = Folder::new("rename");
    let (first, second) = (folder.take("first"), folder.take("second"));
    write(&first, MIC, 1, &[1; 48]);
    write(&second, MIC, 1, &[2; 48]);
    assert!(matches!(rename(&first, "second"), Err(RenameError::Exists)));
    for bad in [
        "", "  ", "a/b", r"..\x", "..", "a:b", "nul", "COM1.txt", "end.",
    ] {
        assert!(
            matches!(rename(&first, bad), Err(RenameError::BadName)),
            "{bad}"
        );
    }
    let renamed = rename(&first, " 定例 10月 ").unwrap();
    assert_eq!(renamed, folder.0.join("定例 10月"));
    assert_eq!(read(&renamed, MIC, 1, Format::Wav), [1; 48]);
    assert_eq!(read(&second, MIC, 1, Format::Wav), [2; 48]);
}
