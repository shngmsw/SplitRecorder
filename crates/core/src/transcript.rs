//! What was said in a take, as a text file beside its sound.

use recorder_words as words;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::Track;

pub const FILE_NAME: &str = "transcript.txt";
/// What the program that listens says when nobody spoke.
pub const NO_SPEECH: &str = "no-speech";

/// One stretch of speech between two silences.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub at: Duration,
    pub track: Track,
    pub text: String,
}

/// Nothing while the take has no transcript, or one with nothing in it.
pub fn of(dir: &Path) -> Option<PathBuf> {
    let path = dir.join(FILE_NAME);
    let about = std::fs::metadata(&path).ok()?;
    (about.is_file() && about.len() > 0).then_some(path)
}

/// Puts both tracks in the order they were spoken in. The file appears only when it is whole,
/// and not at all when nobody spoke. Then this returns false.
pub fn save(dir: &Path, mut lines: Vec<Line>) -> std::io::Result<bool> {
    if lines.is_empty() {
        return Ok(false);
    }
    lines.sort_by_key(|line| line.at);
    let mut text = String::new();
    for line in &lines {
        let name = match line.track {
            Track::Mic => words::MIC,
            Track::Pc => words::DESKTOP,
        };
        text.push_str(&format!("[{}] {name}: {}\r\n", clock(line.at), line.text));
    }
    let unfinished = dir.join(format!("{FILE_NAME}.unfinished"));
    std::fs::write(&unfinished, text)?;
    std::fs::rename(unfinished, dir.join(FILE_NAME))?;
    Ok(true)
}

fn clock(at: Duration) -> String {
    let seconds = at.as_secs();
    format!(
        "{}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_tracks_become_one_conversation() {
        let dir = std::env::temp_dir().join(format!("recorder-script-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(of(&dir), None);
        let line = |at, track, text: &str| Line {
            at: Duration::from_secs(at),
            track,
            text: text.into(),
        };
        let lines = vec![
            line(2, Track::Mic, "聞こえますか。"),
            line(3_725, Track::Mic, "では、また。"),
            line(5, Track::Pc, "はい。"),
        ];
        assert!(save(&dir, lines).unwrap());
        let text = std::fs::read_to_string(of(&dir).unwrap()).unwrap();
        let expected = "[0:00:02] マイク: 聞こえますか。\r\n\
                        [0:00:05] デスクトップ音声: はい。\r\n\
                        [1:02:05] マイク: では、また。\r\n";
        assert_eq!(text, expected);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_take_without_speech_gets_no_empty_transcript() {
        let dir = std::env::temp_dir().join(format!("recorder-silent-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!save(&dir, Vec::new()).unwrap());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        // An older version of the app left such files.
        std::fs::write(dir.join(FILE_NAME), "").unwrap();
        assert_eq!(of(&dir), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
