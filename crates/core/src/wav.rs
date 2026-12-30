use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use crate::Track;
use crate::file::{FULL_SCALE, Format};
use crate::saved::Voice;
use crate::sound::Channels;
use crate::time::{Frames, SAMPLE_RATE};

/// How much can be lost when the app or the PC dies.
const SAVE_EVERY: Frames = Frames::from_millis(1_000);

pub const BYTES_PER_SAMPLE: u16 = 3;

/// One track on disk. A WAV file cannot pass 4 GB, so a long track continues in `mic-2.wav`.
/// Every track splits at the same frame, which keeps the parts lined up too.
pub struct TrackFile {
    dir: PathBuf,
    track: Track,
    part_length: Frames,
    paths: Vec<PathBuf>,
    writer: hound::WavWriter<BufWriter<File>>,
    in_part: u64,
    unsaved: u64,
}

impl TrackFile {
    pub fn create(dir: &Path, track: Track, part_length: Frames) -> Result<Self, hound::Error> {
        let path = dir.join(file_name(track, 1));
        Ok(Self {
            dir: dir.to_owned(),
            track,
            part_length,
            writer: open_writer(&path, track.channels())?,
            paths: vec![path],
            in_part: 0,
            unsaved: 0,
        })
    }

    pub fn write(&mut self, samples: &[f32]) -> Result<(), hound::Error> {
        for frame in samples.chunks_exact(self.track.channels().count()) {
            if self.in_part == self.part_length.get() {
                self.next_part()?;
            }
            for sample in frame {
                let scaled = (sample.clamp(-1.0, 1.0) * FULL_SCALE as f32).round();
                self.writer.write_sample(scaled as i32)?;
            }
            self.in_part += 1;
            self.unsaved += 1;
        }
        if self.unsaved >= SAVE_EVERY.get() {
            self.writer.flush()?;
            self.unsaved = 0;
        }
        Ok(())
    }

    fn next_part(&mut self) -> Result<(), hound::Error> {
        let path = self.dir.join(file_name(self.track, self.paths.len() + 1));
        let next = open_writer(&path, self.track.channels())?;
        let full = std::mem::replace(&mut self.writer, next);
        full.finalize()?;
        self.paths.push(path);
        self.in_part = 0;
        Ok(())
    }

    pub fn finish(self) -> Result<Vec<PathBuf>, hound::Error> {
        self.writer.finalize()?;
        Ok(self.paths)
    }
}

fn file_name(track: Track, part: usize) -> String {
    Voice::Track(track).file_name(part, Format::Wav)
}

pub fn open_writer(
    path: &Path,
    channels: Channels,
) -> Result<hound::WavWriter<BufWriter<File>>, hound::Error> {
    let spec = hound::WavSpec {
        channels: channels.count() as u16,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: BYTES_PER_SAMPLE * 8,
        sample_format: hound::SampleFormat::Int,
    };
    let file = File::create_new(path)?;
    let mut writer = hound::WavWriter::new(BufWriter::new(file), spec)?;
    writer.flush()?;
    Ok(writer)
}
