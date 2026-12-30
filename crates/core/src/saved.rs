//! Takes as they lie on disk: which ones there are, and how their files are called.

use recorder_words as words;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::Track;
use crate::file::{Files, Format};
use crate::time::Frames;

/// What a file of a take holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Voice {
    Track(Track),
    /// Both tracks in one, for sharing.
    Mix,
}

impl Voice {
    pub const ALL: [Voice; 3] = [
        Voice::Track(Track::Mic),
        Voice::Track(Track::Pc),
        Voice::Mix,
    ];

    const fn stem(self) -> &'static str {
        match self {
            Voice::Track(Track::Mic) => "mic",
            Voice::Track(Track::Pc) => "pc",
            Voice::Mix => "mix",
        }
    }

    /// `mic.wav`, then `mic-2.wav` for the part after it.
    pub fn file_name(self, part: usize, format: Format) -> String {
        let (stem, extension) = (self.stem(), format.extension());
        match part {
            0 | 1 => format!("{stem}.{extension}"),
            _ => format!("{stem}-{part}.{extension}"),
        }
    }

    fn parse(name: &str) -> Option<(Voice, usize, Format)> {
        let (stem, extension) = name.rsplit_once('.')?;
        let format = Format::ALL
            .into_iter()
            .find(|format| format.extension() == extension)?;
        let (stem, part) = match stem.split_once('-') {
            Some((stem, part)) => (stem, part.parse().ok().filter(|part| *part > 1)?),
            None => (stem, 1),
        };
        let voice = Voice::ALL.into_iter().find(|voice| voice.stem() == stem)?;
        Some((voice, part, format))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedFile {
    pub path: PathBuf,
    pub voice: Voice,
    pub part: usize,
    pub format: Format,
    pub bytes: u64,
}

/// One folder that holds a take.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    pub dir: PathBuf,
    pub made: SystemTime,
    /// Sorted by what they hold and then by part.
    pub files: Vec<SavedFile>,
}

impl Saved {
    /// Nothing when the folder holds no take, so nobody else's folder is ever touched.
    pub fn read(dir: &Path) -> io::Result<Option<Self>> {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let found = entry.file_name().to_str().and_then(Voice::parse);
            if let Some((voice, part, format)) = found {
                files.push(SavedFile {
                    path: entry.path(),
                    voice,
                    part,
                    format,
                    bytes: entry.metadata()?.len(),
                });
            }
        }
        files.sort_by_key(|file| (file.voice, file.part, file.format != Format::Wav));
        if !files.iter().any(|file| file.voice != Voice::Mix) {
            return Ok(None);
        }
        let folder = std::fs::metadata(dir)?;
        Ok(Some(Self {
            dir: dir.to_owned(),
            made: folder.created().or_else(|_| folder.modified())?,
            files,
        }))
    }

    pub fn name(&self) -> String {
        self.dir
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|file| file.bytes).sum()
    }

    /// The format of the tracks, once every one of them has it.
    pub fn format(&self) -> Format {
        let mut formats = self.files.iter().map(|file| file.format);
        let first = formats.next().unwrap_or(Format::Wav);
        if formats.all(|format| format == first) {
            first
        } else {
            Format::Wav
        }
    }

    /// The parts of one voice in order, one file for each.
    pub fn parts(&self, voice: Voice) -> Vec<&SavedFile> {
        let mut parts: Vec<&SavedFile> = Vec::new();
        for file in self.files.iter().filter(|file| file.voice == voice) {
            if parts.last().is_none_or(|last| last.part != file.part) {
                parts.push(file);
            }
        }
        parts
    }

    /// The length of the take. A file that cannot be read counts as empty.
    pub fn length(&self, files: &Files) -> Frames {
        let voices = Voice::ALL.map(|voice| {
            let parts = self.parts(voice);
            let lengths = parts.iter().map(|file| {
                let reader = files.open(&file.path, file.format);
                reader.map_or(0, |reader| reader.length().get())
            });
            lengths.sum()
        });
        Frames::new(voices.into_iter().max().unwrap_or(0))
    }
}

/// Every take in `folder`, the newest first.
pub fn list(folder: &Path) -> io::Result<Vec<Saved>> {
    let entries = match std::fs::read_dir(folder) {
        // Before the first take there is no folder yet.
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut takes: Vec<Saved> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| Saved::read(&entry.path()).ok().flatten())
        .collect();
    takes.sort_by(|a, b| b.made.cmp(&a.made).then_with(|| b.dir.cmp(&a.dir)));
    Ok(takes)
}

#[derive(Debug, thiserror::Error)]
pub enum RenameError {
    #[error("{}", words::BAD_NAME)]
    BadName,
    #[error("{}", words::NAME_EXISTS)]
    Exists,
    #[error("{}", words::because(words::CANNOT_RENAME, .0))]
    Io(#[from] io::Error),
}

/// Gives the folder of a take another name and returns its new path.
pub fn rename(dir: &Path, name: &str) -> Result<PathBuf, RenameError> {
    let name = name.trim();
    if !works_on_windows(name) {
        return Err(RenameError::BadName);
    }
    let target = dir.with_file_name(name);
    if target == dir {
        return Ok(target);
    }
    // Another spelling of the same name, like `Radio` for `radio`, is not in its own way.
    let same = target
        .canonicalize()
        .ok()
        .is_some_and(|found| dir.canonicalize().is_ok_and(|now| now == found));
    if target.exists() && !same {
        return Err(RenameError::Exists);
    }
    std::fs::rename(dir, &target)?;
    Ok(target)
}

fn works_on_windows(name: &str) -> bool {
    let device = name.split('.').next().unwrap_or_default().trim_end();
    let device = device.to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&device.as_str())
        || ["COM", "LPT"].iter().any(|port| {
            device
                .strip_prefix(port)
                .is_some_and(|n| n.chars().count() == 1 && n.chars().all(char::is_numeric))
        });
    !name.is_empty()
        && name.chars().count() <= 100
        && !name.ends_with('.')
        && !reserved
        && !name
            .chars()
            .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
}
