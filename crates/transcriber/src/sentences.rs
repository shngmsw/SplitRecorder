//! Cuts what was heard into sentences and finds out when each of them began.

pub struct Word<'a> {
    /// In seconds.
    pub at: f64,
    pub text: &'a str,
}

/// The words come without the marks between them, and there may be none at all. Then the place
/// of a sentence in the text tells about when it was said.
pub fn sentences(text: &str, words: &[Word<'_>], length: f64) -> Vec<(f64, String)> {
    let all = letters(text).max(1);
    let mut before = 0;
    let mut from = 0.0_f64;
    let mut found = Vec::new();
    for sentence in split(text) {
        let mut heard = 0;
        let first = words.iter().find(|word| {
            heard += letters(word.text);
            heard > before
        });
        let at = first.map_or(length * before as f64 / all as f64, |word| word.at);
        from = at.clamp(from, length.max(from));
        before += letters(sentence);
        found.push((from, sentence.trim().to_owned()));
    }
    found
}

fn letters(text: &str) -> usize {
    text.chars().filter(|c| c.is_alphanumeric()).count()
}

/// A mark, and a bracket that closes after it, belong to the sentence they end.
fn split(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut start = 0;
    let mut ended = false;
    for (n, c) in text.char_indices() {
        let is_end = matches!(c, '。' | '？' | '！' | '?' | '!');
        if ended && !is_end && !matches!(c, '」' | '』' | '）' | ')') {
            found.push(text.get(start..n).unwrap_or_default());
            start = n;
            ended = false;
        }
        ended |= is_end;
    }
    found.push(text.get(start..).unwrap_or_default());
    found.retain(|sentence| letters(sentence) > 0);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_line_begins_after_the_end_of_a_sentence() {
        let word = |at, text| Word { at, text };
        let words = [
            word(0.2, "はい"),
            word(1.5, "では"),
            word(1.8, "始め"),
            word(2.0, "ます"),
        ];
        let got = sentences(" はい。では始めます", &words, 3.0);
        assert_eq!(got, [(0.2, "はい。".into()), (1.5, "では始めます".into())]);
        assert_eq!(sentences(" 。", &words, 3.0), []);
    }

    #[test]
    fn marks_and_brackets_stay_with_their_sentence() {
        let got = split("「本当？！」と言った。３つ！以上");
        assert_eq!(got, ["「本当？！」", "と言った。", "３つ！", "以上"]);
    }

    #[test]
    fn without_words_the_place_in_the_text_tells_the_time() {
        let got = sentences("あいうえ。かきくけ。", &[], 10.0);
        assert_eq!(
            got,
            [(0.0, "あいうえ。".into()), (5.0, "かきくけ。".into())]
        );
    }

    #[test]
    fn a_missing_word_moves_no_sentence_back_in_time() {
        let words = [
            Word {
                at: 4.0,
                text: "あ",
            },
            Word {
                at: 2.0,
                text: "い",
            },
        ];
        let got = sentences("あ。い。う。", &words, 6.0);
        let at: Vec<f64> = got.iter().map(|(at, _)| *at).collect();
        assert_eq!(at, [4.0, 4.0, 4.0]);
    }
}
