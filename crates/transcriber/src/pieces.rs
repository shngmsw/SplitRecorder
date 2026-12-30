//! Joins speech that belongs together. The model makes fewer mistakes when it hears a whole
//! sentence with a little silence around it than when it hears a few words.

use std::ops::Range;

use recorder_core::speech::SPEECH_RATE;

const SECOND: u64 = SPEECH_RATE as u64;
/// Memory use and time grow with the length of a piece.
const LONGEST: u64 = 20 * SECOND;
/// A longer silence than this ends a piece.
const PAUSE: u64 = SECOND * 3 / 2;
const AROUND: u64 = SECOND * 3 / 10;
/// The detector tells of speech a moment after it began, so this much is kept in silence.
const KEPT: u64 = 5 * SECOND;

pub struct Piece {
    /// In samples from the beginning of the take.
    pub start: u64,
    pub samples: Vec<f32>,
}

#[derive(Default)]
pub struct Pieces {
    heard: Vec<f32>,
    /// Where `heard` begins.
    from: u64,
    open: Option<Range<u64>>,
}

impl Pieces {
    pub fn hear(&mut self, samples: &[f32]) {
        self.heard.extend_from_slice(samples);
    }

    /// Returns the piece before `speech` when `speech` does not belong to it.
    pub fn add(&mut self, speech: Range<u64>) -> Option<Piece> {
        if let Some(open) = &mut self.open
            && speech.start.saturating_sub(open.end) < PAUSE
            && speech.end.saturating_sub(open.start) <= LONGEST
        {
            open.end = speech.end;
            return None;
        }
        let piece = self.close(speech.start);
        self.open = Some(speech);
        piece
    }

    /// Nobody is speaking right now. Ends the piece after a while, and forgets the silence.
    pub fn quiet(&mut self) -> Option<Piece> {
        let now = self.from + self.heard.len() as u64;
        match &self.open {
            Some(open) if now < open.end + KEPT => None,
            Some(_) => self.close(now),
            None => {
                self.forget(now.saturating_sub(KEPT));
                None
            }
        }
    }

    pub fn end(&mut self) -> Option<Piece> {
        self.close(u64::MAX)
    }

    fn close(&mut self, next: u64) -> Option<Piece> {
        let speech = self.open.take()?;
        self.forget(speech.start.saturating_sub(AROUND));
        let end = (speech.end + AROUND).min(next);
        let length = end.saturating_sub(self.from) as usize;
        let piece = Piece {
            start: self.from,
            samples: self.heard.iter().take(length).copied().collect(),
        };
        self.forget(speech.end);
        Some(piece)
    }

    fn forget(&mut self, until: u64) {
        let old = until.saturating_sub(self.from).min(self.heard.len() as u64);
        self.heard.drain(..old as usize);
        self.from += old;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tenths(range: Range<u64>) -> Range<u64> {
        range.start * SECOND / 10..range.end * SECOND / 10
    }

    /// Every sample is its own position, so a piece shows which sound it holds.
    fn hear(pieces: &mut Pieces, seconds: Range<u64>) {
        let range = seconds.start * SECOND..seconds.end * SECOND;
        let samples: Vec<f32> = range.map(|n| n as f32).collect();
        pieces.hear(&samples);
    }

    fn holds(piece: Option<Piece>, sound: Range<u64>) {
        let (piece, sound) = (piece.unwrap(), tenths(sound));
        assert_eq!(piece.start, sound.start);
        assert_eq!(piece.samples.len() as u64, sound.end - sound.start);
        assert_eq!(piece.samples[0], sound.start as f32);
    }

    #[test]
    fn short_pauses_stay_inside_a_piece_and_long_ones_end_it() {
        let mut pieces = Pieces::default();
        hear(&mut pieces, 0..12);
        assert!(pieces.add(tenths(10..30)).is_none());
        assert!(pieces.add(tenths(40..60)).is_none());
        holds(pieces.add(tenths(90..100)), 7..63);
        holds(pieces.end(), 87..103);
        assert!(pieces.end().is_none());
    }

    #[test]
    fn someone_who_never_pauses_is_cut_without_hearing_anything_twice() {
        let mut pieces = Pieces::default();
        hear(&mut pieces, 0..40);
        assert!(pieces.add(tenths(0..150)).is_none());
        holds(pieces.add(tenths(152..300)), 0..152);
        holds(pieces.end(), 150..303);
    }

    #[test]
    fn hours_of_silence_are_not_kept() {
        let mut pieces = Pieces::default();
        hear(&mut pieces, 0..3);
        assert!(pieces.add(tenths(10..20)).is_none());
        assert!(pieces.quiet().is_none());
        hear(&mut pieces, 3..60);
        holds(pieces.quiet(), 7..23);
        assert!(pieces.quiet().is_none());
        assert_eq!(pieces.heard.len() as u64, KEPT);
        assert!(pieces.add(tenths(580..590)).is_none());
        holds(pieces.end(), 577..593);
    }
}
