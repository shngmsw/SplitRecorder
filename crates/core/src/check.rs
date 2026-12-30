//! Reads a finished take back from disk and says whether it can be used.

use recorder_words as words;
use std::path::{Path, PathBuf};

use crate::file::{FULL_SCALE, FileError, Files};
use crate::saved::Saved;
use crate::time::Frames;

/// A second at a time.
const BLOCK: usize = 48_000;

pub struct FileReport {
    pub path: PathBuf,
    pub length: Frames,
    pub channels: usize,
    pub peak_db: f32,
}

#[derive(Debug, thiserror::Error)]
pub enum CheckError {
    #[error("{}", words::because(words::CANNOT_OPEN_FOLDER, .0))]
    Folder(#[from] std::io::Error),
    #[error("{}", words::cannot_open(.0.display(), .1))]
    File(PathBuf, FileError),
}

pub fn check(dir: &Path, files: &Files) -> Result<Vec<FileReport>, CheckError> {
    let Some(take) = Saved::read(dir)? else {
        return Ok(Vec::new());
    };
    take.files
        .into_iter()
        .map(|file| {
            let read = || {
                let mut reader = files.open(&file.path, file.format)?;
                let (mut block, mut samples, mut peak) = (Vec::new(), 0, 0);
                loop {
                    block.clear();
                    reader.read(BLOCK, &mut block)?;
                    if block.is_empty() {
                        break;
                    }
                    samples += block.len();
                    peak = block
                        .iter()
                        .map(|s| s.saturating_abs())
                        .fold(peak, i32::max);
                }
                let channels = reader.channels().count();
                Ok((Frames::new((samples / channels) as u64), channels, peak))
            };
            let (length, channels, peak) =
                read().map_err(|error| CheckError::File(file.path.clone(), error))?;
            Ok(FileReport {
                path: file.path,
                length,
                channels,
                peak_db: 20.0 * (peak as f32 / FULL_SCALE as f32).log10(),
            })
        })
        .collect()
}
