//! Sound files as the app reads and writes them after a take: whole 24-bit numbers at
//! [`crate::time::SAMPLE_RATE`], in any of the formats.

use recorder_words as words;
use std::fmt;
use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::path::Path;
use std::sync::Arc;

use flac_codec::decode::FlacSampleReader;
use flac_codec::encode::{FlacSampleWriter, Options};
use flac_codec::metadata::Metadata;

use crate::sound::Channels;
use crate::time::{Frames, SAMPLE_RATE};
use crate::wav::{BYTES_PER_SAMPLE, open_writer};

pub const FULL_SCALE: i32 = 8_388_607;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    Wav,
    Flac,
    Mp3,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Wav, Format::Flac, Format::Mp3];

    pub const fn extension(self) -> &'static str {
        match self {
            Format::Wav => "wav",
            Format::Flac => "flac",
            Format::Mp3 => "mp3",
        }
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.extension().to_uppercase())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum FileError {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Wav(#[from] hound::Error),
    #[error("{0}")]
    Flac(#[from] flac_codec::Error),
    #[error("{0}")]
    Mp3(String),
    #[error("{}", words::FOREIGN_FILE)]
    Foreign,
}

/// Samples of all channels take turns, as in [`crate::sound::Packet`].
pub trait Reader {
    fn channels(&self) -> Channels;
    fn length(&self) -> Frames;
    /// Adds up to `frames` to `out`. Nothing is added at the end of the file.
    fn read(&mut self, frames: usize, out: &mut Vec<i32>) -> Result<(), FileError>;
    fn seek(&mut self, to: Frames) -> Result<(), FileError>;
}

pub trait Writer {
    fn write(&mut self, samples: &[i32]) -> Result<(), FileError>;
    /// The file is good only after this.
    fn finish(self: Box<Self>) -> Result<(), FileError>;
}

/// MP3 needs help from the operating system, which this crate does not know.
pub trait Mp3: Send + Sync {
    fn create(&self, path: &Path, channels: Channels) -> Result<Box<dyn Writer>, FileError>;
    fn open(&self, path: &Path) -> Result<Box<dyn Reader>, FileError>;
}

#[derive(Clone, Default)]
pub struct Files {
    mp3: Option<Arc<dyn Mp3>>,
}

impl Files {
    pub fn with_mp3(mp3: Arc<dyn Mp3>) -> Self {
        Self { mp3: Some(mp3) }
    }

    pub fn can(&self, format: Format) -> bool {
        format != Format::Mp3 || self.mp3.is_some()
    }

    fn mp3(&self) -> Result<&dyn Mp3, FileError> {
        self.mp3
            .as_deref()
            .ok_or_else(|| FileError::Mp3(words::NO_MP3.into()))
    }

    pub fn create(
        &self,
        path: &Path,
        format: Format,
        channels: Channels,
    ) -> Result<Box<dyn Writer>, FileError> {
        Ok(match format {
            Format::Wav => Box::new(open_writer(path, channels)?),
            Format::Flac => Box::new(FlacSampleWriter::create(
                path,
                Options::default(),
                SAMPLE_RATE,
                u32::from(BYTES_PER_SAMPLE) * 8,
                channels.count() as u8,
                None,
            )?),
            Format::Mp3 => self.mp3()?.create(path, channels)?,
        })
    }

    pub fn open(&self, path: &Path, format: Format) -> Result<Box<dyn Reader>, FileError> {
        Ok(match format {
            Format::Wav => Box::new(Wav::open(path)?),
            Format::Flac => Box::new(Flac::open(path)?),
            Format::Mp3 => self.mp3()?.open(path)?,
        })
    }
}

/// Only what the app itself writes is accepted.
fn channels(count: u16, rate: u32, bits: u32) -> Result<Channels, FileError> {
    let ours = rate == SAMPLE_RATE && bits == u32::from(BYTES_PER_SAMPLE) * 8;
    match count {
        1 if ours => Ok(Channels::Mono),
        2 if ours => Ok(Channels::Stereo),
        _ => Err(FileError::Foreign),
    }
}

struct Wav {
    reader: hound::WavReader<BufReader<File>>,
    channels: Channels,
}

impl Wav {
    fn open(path: &Path) -> Result<Self, FileError> {
        let reader = hound::WavReader::open(path)?;
        let spec = reader.spec();
        Ok(Self {
            channels: channels(
                spec.channels,
                spec.sample_rate,
                u32::from(spec.bits_per_sample),
            )?,
            reader,
        })
    }
}

impl Reader for Wav {
    fn channels(&self) -> Channels {
        self.channels
    }

    fn length(&self) -> Frames {
        Frames::new(u64::from(self.reader.duration()))
    }

    fn read(&mut self, frames: usize, out: &mut Vec<i32>) -> Result<(), FileError> {
        let count = frames * self.channels.count();
        for sample in self.reader.samples::<i32>().take(count) {
            out.push(sample?);
        }
        Ok(())
    }

    fn seek(&mut self, to: Frames) -> Result<(), FileError> {
        let to = to.get().min(self.length().get());
        Ok(self.reader.seek(u32::try_from(to).unwrap_or(u32::MAX))?)
    }
}

impl Writer for hound::WavWriter<BufWriter<File>> {
    fn write(&mut self, samples: &[i32]) -> Result<(), FileError> {
        for sample in samples {
            self.write_sample(*sample)?;
        }
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<(), FileError> {
        Ok(self.finalize()?)
    }
}

struct Flac {
    reader: FlacSampleReader<BufReader<File>>,
    channels: Channels,
    length: Frames,
}

impl Flac {
    fn open(path: &Path) -> Result<Self, FileError> {
        let reader = FlacSampleReader::new_seekable(BufReader::new(File::open(path)?))?;
        Ok(Self {
            channels: channels(
                u16::from(reader.channel_count()),
                reader.sample_rate(),
                reader.bits_per_sample(),
            )?,
            length: Frames::new(reader.total_samples().unwrap_or(0)),
            reader,
        })
    }
}

impl Reader for Flac {
    fn channels(&self) -> Channels {
        self.channels
    }

    fn length(&self) -> Frames {
        self.length
    }

    fn read(&mut self, frames: usize, out: &mut Vec<i32>) -> Result<(), FileError> {
        let mut missing = frames * self.channels.count();
        while missing > 0 {
            let ready = self.reader.fill_buf()?;
            let count = ready.len().min(missing);
            if count == 0 {
                break;
            }
            out.extend(ready.iter().take(count));
            self.reader.consume(count);
            missing -= count;
        }
        Ok(())
    }

    fn seek(&mut self, to: Frames) -> Result<(), FileError> {
        // The codec refuses the very end, which is only a place with nothing after it.
        let last = self.length.get().saturating_sub(1);
        Ok(self.reader.seek(to.get().min(last))?)
    }
}

impl Writer for FlacSampleWriter<BufWriter<File>> {
    fn write(&mut self, samples: &[i32]) -> Result<(), FileError> {
        Ok(FlacSampleWriter::write(self, samples)?)
    }

    fn finish(self: Box<Self>) -> Result<(), FileError> {
        Ok(self.finalize()?)
    }
}
