//! Turns the WAV files of a finished take into the format the user chose, and adds the mix.
//! A WAV file goes away only after what replaces it was read back.

use recorder_words as words;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::file::{FileError, Files, Format, Reader};
use crate::play::Mixed;
use crate::saved::{Saved, SavedFile, Voice};
use crate::time::SAMPLE_RATE;

/// About a third of a second at a time.
const BLOCK: usize = 16_384;
/// An encoder may add a little silence at either end of an MP3 file.
const MP3_SLACK: u64 = SAMPLE_RATE as u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub format: Format,
    pub mix: bool,
}

impl Wanted {
    /// The take is already in this form when it is saved.
    pub fn is_what_a_take_has(self) -> bool {
        self.format == Format::Wav && !self.mix
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConvertError {
    #[error("{0}")]
    File(#[from] FileError),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{}", words::differs(.0))]
    Differs(String),
    #[error("{}", words::CANCELLED)]
    Stopped,
}

/// What others see of the work while it goes on.
pub struct Watcher<'a> {
    /// From 0 to 1.
    pub progress: &'a dyn Fn(f32),
    pub stop: &'a AtomicBool,
}

/// Does nothing for what is already there, so it can also finish what was interrupted.
pub fn convert(
    dir: &Path,
    wanted: Wanted,
    files: &Files,
    watcher: &Watcher<'_>,
) -> Result<(), ConvertError> {
    let Some(take) = Saved::read(dir)? else {
        return Ok(());
    };
    let tracks: Vec<&SavedFile> = take
        .files
        .iter()
        .filter(|file| file.format == Format::Wav && wanted.format != Format::Wav)
        .collect();
    let mixes = if wanted.mix && take.parts(Voice::Mix).is_empty() {
        let last = take.files.iter().map(|file| file.part).max();
        (1..=last.unwrap_or(0)).collect()
    } else {
        Vec::new()
    };
    // Reading a mix to find its loudest moment, writing it, and reading any file back.
    let steps = tracks.len() * 2 + mixes.len() * 3;
    let done = std::cell::Cell::new(0);
    let step = |part: f32| (watcher.progress)((done.get() as f32 + part) / steps.max(1) as f32);
    let work = Work {
        files,
        stop: watcher.stop,
        step: &step,
        next: &|| done.set(done.get() + 1),
    };

    let mut loudest = 0;
    for part in &mixes {
        let mut mix = Mixed::of_part(&take, *part, files)?;
        work.each_block(&mut mix, |block| {
            loudest = block
                .iter()
                .map(|s| s.saturating_abs())
                .fold(loudest, i32::max);
            Ok(())
        })?;
    }
    for part in &mixes {
        let mut mix = Mixed::of_part(&take, *part, files)?;
        mix.quieten(loudest);
        let target = dir.join(Voice::Mix.file_name(*part, wanted.format));
        work.write(&mut mix, &target, wanted.format)?;
    }
    for track in tracks {
        let mut reader = files.open(&track.path, track.format)?;
        let target = dir.join(track.voice.file_name(track.part, wanted.format));
        work.write(&mut *reader, &target, wanted.format)?;
        drop(reader);
        std::fs::remove_file(&track.path)?;
    }
    Ok(())
}

struct Work<'a> {
    files: &'a Files,
    stop: &'a AtomicBool,
    step: &'a dyn Fn(f32),
    next: &'a dyn Fn(),
}

impl Work<'_> {
    fn each_block(
        &self,
        reader: &mut dyn Reader,
        mut each: impl FnMut(&[i32]) -> Result<(), FileError>,
    ) -> Result<(), ConvertError> {
        let length = reader.length().get().max(1) as f32;
        let (mut block, mut read) = (Vec::new(), 0);
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return Err(ConvertError::Stopped);
            }
            block.clear();
            reader.read(BLOCK, &mut block)?;
            if block.is_empty() {
                break;
            }
            each(&block)?;
            read += block.len() / reader.channels().count();
            (self.step)((read as f32 / length).min(1.0));
        }
        (self.next)();
        Ok(())
    }

    /// The file appears under its name only when it is complete and was read back.
    fn write(
        &self,
        reader: &mut dyn Reader,
        target: &Path,
        format: Format,
    ) -> Result<(), ConvertError> {
        let unfinished = unfinished(target);
        // The app or the PC may have died in the middle of an earlier try.
        std::fs::remove_file(&unfinished).ok();
        let written = self.write_and_check(reader, &unfinished, format);
        if written.is_err() {
            std::fs::remove_file(&unfinished).ok();
            return written;
        }
        Ok(std::fs::rename(&unfinished, target)?)
    }

    fn write_and_check(
        &self,
        reader: &mut dyn Reader,
        path: &Path,
        format: Format,
    ) -> Result<(), ConvertError> {
        let mut writer = self.files.create(path, format, reader.channels())?;
        let mut sent = Sum::default();
        self.each_block(reader, |block| {
            sent.add(block);
            writer.write(block)
        })?;
        writer.finish()?;

        let differs = || {
            let name = path.file_name().unwrap_or_default();
            ConvertError::Differs(name.to_string_lossy().replace(".unfinished", ""))
        };
        let mut back = self.files.open(path, format)?;
        if back.channels() != reader.channels() {
            return Err(differs());
        }
        let mut found = Sum::default();
        self.each_block(&mut *back, |block| {
            found.add(block);
            Ok(())
        })?;
        let same = match format {
            Format::Wav | Format::Flac => found == sent,
            // This format is not meant to keep every sample.
            Format::Mp3 => {
                let slack = MP3_SLACK * reader.channels().count() as u64;
                found.samples.abs_diff(sent.samples) <= slack
            }
        };
        if same { Ok(()) } else { Err(differs()) }
    }
}

/// `mic.unfinished.mp3`: the last part of the name still says which format it is.
fn unfinished(target: &Path) -> PathBuf {
    let format = target.extension().unwrap_or_default().to_string_lossy();
    target.with_extension(format!("unfinished.{format}"))
}

/// Enough to notice any change to a file. It is not meant to stop anyone who does it on purpose.
#[derive(Debug, PartialEq, Eq)]
struct Sum {
    samples: u64,
    hash: u64,
}

impl Default for Sum {
    fn default() -> Self {
        Self {
            samples: 0,
            hash: 0xcbf2_9ce4_8422_2325,
        }
    }
}

impl Sum {
    fn add(&mut self, block: &[i32]) {
        self.samples += block.len() as u64;
        for sample in block {
            self.hash =
                (self.hash ^ u64::from(sample.cast_unsigned())).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}
