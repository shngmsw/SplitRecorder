//! Needs a Windows PC with a microphone and a speaker, which CI does not have. Run it with
//! `cargo test -p recorder-capture -- --ignored` while something is playing.
#![cfg(windows)]
#![expect(clippy::unwrap_used, reason = "a failed helper is a failed test")]

use std::time::Duration;

use recorder_capture::{MicChoice, PcChoice, clock, inputs, sound_settings};
use recorder_core::recorder::Source;

/// Two seconds of sound must be about two seconds long and stamped with our own clock.
/// They count from the first packet, since a headset can take a while to wake up.
fn assert_delivers(source: &dyn Source) {
    let (clock, mut stream) = (clock(), source.open().unwrap());
    let give_up = clock.now().plus(Duration::from_secs(8));
    let mut end = give_up;
    let mut frames = 0;
    let mut late = Vec::new();
    while clock.now() < end {
        let batch = stream.read().unwrap();
        if end == give_up && !batch.packets.is_empty() {
            end = batch.read_at.plus(Duration::from_secs(2));
        }
        for packet in batch.packets {
            frames += packet.frames().get();
            late.extend(packet.device_time().map(|t| batch.read_at.frames_since(t)));
        }
    }
    assert!((90_000..=102_000).contains(&frames), "{frames} frames");
    assert!(late.iter().all(|f| (0..9_600).contains(f)), "{late:?}");
}

#[test]
#[ignore = "needs a microphone"]
fn the_microphone_delivers_sound_on_our_clock() {
    assert_delivers(&*inputs(MicChoice::SystemDefault, PcChoice::Everything).mic);
}

#[test]
#[ignore = "needs a speaker and something playing"]
fn the_pc_delivers_sound_on_our_clock() {
    assert_delivers(&*inputs(MicChoice::SystemDefault, PcChoice::Everything).pc);
}

#[test]
#[ignore = "needs a sound card"]
fn opening_the_devices_changes_no_sound_setting() {
    let before = sound_settings().unwrap();
    let both = inputs(MicChoice::SystemDefault, PcChoice::Everything);
    let open = [both.mic.open().unwrap(), both.pc.open().unwrap()];
    assert_eq!(before, sound_settings().unwrap());
    drop(open);
    assert_eq!(before, sound_settings().unwrap());
}

#[test]
#[ignore = "needs an edition of Windows that comes with MP3"]
fn windows_writes_an_mp3_that_reads_back() {
    use recorder_core::file::{FULL_SCALE, Format};
    use recorder_core::sound::Channels;
    use recorder_core::time::Frames;

    let files = recorder_capture::files();
    assert!(files.can(Format::Mp3));
    for channels in [Channels::Mono, Channels::Stereo] {
        let name = format!("recorder-{}-{}.mp3", std::process::id(), channels.count());
        let path = std::env::temp_dir().join(name);
        // One second of silence, then one second of a tone.
        let tone = |n: usize| ((n as f32 * 0.05).sin() * FULL_SCALE as f32 / 2.0) as i32;
        let samples: Vec<i32> = (0..96_000)
            .map(|n| if n < 48_000 { 0 } else { tone(n) })
            .flat_map(|sample| [sample].repeat(channels.count()))
            .collect();
        let mut writer = files.create(&path, Format::Mp3, channels).unwrap();
        for block in samples.chunks(9_600) {
            writer.write(block).unwrap();
        }
        writer.finish().unwrap();

        let mut reader = files.open(&path, Format::Mp3).unwrap();
        assert_eq!(reader.channels(), channels);
        assert!(reader.length().get().abs_diff(96_000) < 4_800);
        let mut peak = |from: u64| {
            reader.seek(Frames::new(from)).unwrap();
            let mut block = Vec::new();
            reader.read(9_600, &mut block).unwrap();
            assert_eq!(block.len(), 9_600 * channels.count());
            block.iter().map(|s| s.abs()).max().unwrap()
        };
        assert!(peak(72_000) > FULL_SCALE / 3);
        assert!(peak(12_000) < FULL_SCALE / 100);
        drop(reader);
        std::fs::remove_file(path).unwrap();
    }
}
