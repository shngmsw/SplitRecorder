//! Reads a take as one stereo sound, for listening and for the mix.

use crate::Track;
use crate::file::{FULL_SCALE, FileError, Files, Reader};
use crate::saved::{Saved, Voice};
use crate::sound::Channels;
use crate::time::Frames;

/// Both tracks of one part of a take, added up.
pub struct Mixed {
    tracks: Vec<Box<dyn Reader>>,
    gain: f32,
    scratch: Vec<i32>,
}

impl Mixed {
    pub fn of_part(take: &Saved, part: usize, files: &Files) -> Result<Self, FileError> {
        let open = |voice| {
            let parts = take.parts(voice);
            let file = parts.into_iter().find(|file| file.part == part)?;
            Some(files.open(&file.path, file.format))
        };
        let mut tracks = Track::ALL
            .into_iter()
            .filter_map(|track| open(Voice::Track(track)))
            .collect::<Result<Vec<_>, _>>()?;
        if tracks.is_empty() {
            tracks.push(open(Voice::Mix).ok_or(FileError::Foreign)??);
        }
        Ok(Self {
            tracks,
            gain: 1.0,
            scratch: Vec::new(),
        })
    }

    /// Two loud tracks together can be louder than a file can hold. `loudest` is the largest
    /// sample of the whole take.
    pub fn quieten(&mut self, loudest: i32) {
        self.gain = FULL_SCALE as f32 / loudest.max(FULL_SCALE) as f32;
    }
}

impl Reader for Mixed {
    fn channels(&self) -> Channels {
        Channels::Stereo
    }

    fn length(&self) -> Frames {
        let lengths = self.tracks.iter().map(|track| track.length().get());
        Frames::new(lengths.max().unwrap_or(0))
    }

    fn read(&mut self, frames: usize, out: &mut Vec<i32>) -> Result<(), FileError> {
        let start = out.len();
        for track in &mut self.tracks {
            self.scratch.clear();
            track.read(frames, &mut self.scratch)?;
            let per_frame = track.channels().count();
            let read = self.scratch.len() / per_frame;
            out.resize(out.len().max(start + read * 2), 0);
            let (sums, _) = out
                .get_mut(start..)
                .unwrap_or_default()
                .as_chunks_mut::<2>();
            for (sum, frame) in sums.iter_mut().zip(self.scratch.chunks_exact(per_frame)) {
                // The one channel of the microphone goes to both sides.
                for (sum, sample) in sum.iter_mut().zip(frame.iter().cycle()) {
                    *sum += sample;
                }
            }
        }
        if self.gain < 1.0 {
            for sample in out.iter_mut().skip(start) {
                let quieter = (*sample as f32 * self.gain).round() as i32;
                // Rounding can end one step above the loudest a file can hold.
                *sample = quieter.clamp(-FULL_SCALE, FULL_SCALE);
            }
        }
        Ok(())
    }

    fn seek(&mut self, to: Frames) -> Result<(), FileError> {
        self.tracks.iter_mut().try_for_each(|track| track.seek(to))
    }
}

/// The whole take, one part after the other.
pub struct Playback {
    parts: Vec<Mixed>,
    now: usize,
}

impl Playback {
    pub fn open(take: &Saved, files: &Files) -> Result<Self, FileError> {
        let last = take.files.iter().map(|file| file.part).max().unwrap_or(0);
        Ok(Self {
            parts: (1..=last)
                .map(|part| Mixed::of_part(take, part, files))
                .collect::<Result<_, _>>()?,
            now: 0,
        })
    }
}

impl Reader for Playback {
    fn channels(&self) -> Channels {
        Channels::Stereo
    }

    fn length(&self) -> Frames {
        Frames::new(self.parts.iter().map(|part| part.length().get()).sum())
    }

    fn read(&mut self, frames: usize, out: &mut Vec<i32>) -> Result<(), FileError> {
        let start = out.len();
        while let Some(part) = self.parts.get_mut(self.now) {
            part.read(frames - (out.len() - start) / 2, out)?;
            if out.len() - start >= frames * 2 {
                break;
            }
            self.now += 1;
            if let Some(next) = self.parts.get_mut(self.now) {
                next.seek(Frames::ZERO)?;
            }
        }
        for sample in out.iter_mut().skip(start) {
            *sample = (*sample).clamp(-FULL_SCALE, FULL_SCALE);
        }
        Ok(())
    }

    fn seek(&mut self, to: Frames) -> Result<(), FileError> {
        let mut rest = to.get();
        for (n, part) in self.parts.iter_mut().enumerate() {
            let length = part.length().get();
            if rest < length {
                self.now = n;
                return part.seek(Frames::new(rest));
            }
            rest -= length;
        }
        self.now = self.parts.len();
        Ok(())
    }
}
