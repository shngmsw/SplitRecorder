//! Keeps invented or explaining words off the screen without anyone having to notice them.
//!
//! A text passes only when it can be put together from the terms in `terms.tsv`, each of which
//! other software really uses, and when it has the shape of its kind.

use std::process::Command;

use recorder_words::{ALL, Entry, Kind};

use crate::repo::{Repo, TextFile};

const WORDS_FILE: &str = "crates/words/src/lib.rs";
const TERMS_FILE: &str = "crates/words/terms.tsv";

/// Nouns are joined with these. Two nouns in a row are a new word, which needs its own term.
const JOINTS: &[&str] = &[
    "の", "は", "を", "に", "が", "で", "も", "では", "と", "して",
];
const BREAKS: &str = "。、？（）／:%";

/// Counting things in pieces, telling what goes on, and saying what is not yet so.
const NEVER: &[&str] = &["だけ", "まだ", "ています", "ている", "ましょう"];
const ALLOWED_ONGOING: &[&str] = &["使用されています", "不足しています", "破損しています"];
const COUNTERS: &str = "本個つ";

pub struct Term {
    word: String,
    kind: TermKind,
    quote: String,
    source: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TermKind {
    Noun,
    Modifier,
    Predicate,
    /// Makes another noun of the noun before it.
    Suffix,
    /// Makes a sentence of the noun before it.
    Ending,
}

pub fn words_live_in_one_file(repo: &Repo) -> Vec<String> {
    repo.files
        .iter()
        .filter(|file| file.path.starts_with("crates/") && file.path.ends_with(".rs"))
        .filter(|file| file.path != WORDS_FILE && !file.path.contains("/tests/"))
        .flat_map(|file| {
            // Tests stand at the end of a file and may say what they like.
            let code = file.text.split("#[cfg(test)]").next().unwrap_or_default();
            code.lines()
                .enumerate()
                .filter(|(_, line)| !line.trim_start().starts_with("//"))
                .filter(|(_, line)| line.chars().any(is_japanese))
                .map(|(n, _)| {
                    format!(
                        "{}:{} has Japanese in the code. Words for the screen are made in \
                         {WORDS_FILE}.",
                        file.path,
                        n + 1
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

pub fn words_are_real(repo: &Repo) -> Vec<String> {
    let (terms, mut problems) = match find(repo, TERMS_FILE) {
        Some(file) => read_terms(&file.text),
        None => return vec![format!("{TERMS_FILE} is missing.")],
    };
    for entry in ALL {
        let found = problems_with(entry.kind, entry.text, &terms);
        problems.extend(found.into_iter().map(|p| format!("{}: {p}", entry.name)));
    }
    problems.extend(unused(&terms));
    if let Some(readme) = find(repo, "README.md") {
        problems.extend(readme_problems(&readme.text, ALL));
    }
    problems
}

fn find<'a>(repo: &'a Repo, path: &str) -> Option<&'a TextFile> {
    repo.files.iter().find(|file| file.path == path)
}

fn read_terms(text: &str) -> (Vec<Term>, Vec<String>) {
    let mut problems = Vec::new();
    let mut terms: Vec<Term> = Vec::new();
    for line in text.lines().skip(1).filter(|line| !line.is_empty()) {
        let cells: Vec<&str> = line.trim_end_matches('\r').split('\t').collect();
        let &[word, kind, software, quote, source] = cells.as_slice() else {
            problems.push(format!("{TERMS_FILE}: `{line}` needs five cells."));
            continue;
        };
        let kind = match kind {
            "noun" => TermKind::Noun,
            "modifier" => TermKind::Modifier,
            "predicate" => TermKind::Predicate,
            "suffix" => TermKind::Suffix,
            "ending" => TermKind::Ending,
            other => {
                problems.push(format!("{TERMS_FILE}: {word} is a `{other}`?"));
                continue;
            }
        };
        if software.is_empty() || !quote.contains(word) || word.is_empty() {
            problems.push(format!(
                "{TERMS_FILE}: {word} needs the name of a program and what it says with {word} in it."
            ));
        }
        if place(source).is_none() {
            problems.push(format!(
                "{TERMS_FILE}: {word} needs a permanent link to the program's own Japanese text."
            ));
        }
        if terms
            .iter()
            .any(|term| term.word == word && term.kind == kind)
        {
            problems.push(format!("{TERMS_FILE}: {word} is there twice."));
        }
        terms.push(Term {
            word: word.into(),
            kind,
            quote: quote.into(),
            source: source.into(),
        });
    }
    (terms, problems)
}

/// Repository, commit, and path of a permanent link to a file on GitHub.
fn place(link: &str) -> Option<(String, &str, &str)> {
    let mut parts = link.strip_prefix("https://github.com/")?.splitn(5, '/');
    let (owner, name) = (parts.next()?, parts.next()?);
    let (blob, commit, path) = (parts.next()?, parts.next()?, parts.next()?);
    let is_commit = commit.len() == 40 && commit.chars().all(|c| c.is_ascii_hexdigit());
    (blob == "blob" && is_commit)
        .then(|| (format!("https://github.com/{owner}/{name}"), commit, path))
}

fn is_japanese(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{9FFF}')
}

fn problems_with(kind: Kind, text: &str, terms: &[Term]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut say = |what: String| problems.push(format!("「{text}」 {what}"));

    let read = Reader { terms }.read(text);
    if let Err(rest) = &read {
        say(format!(
            "has something no other program says, at 「{rest}」. Use a word from {TERMS_FILE}, \
             or add one with the program that uses it."
        ));
    }

    let mut plain = text.to_owned();
    for phrase in ALLOWED_ONGOING {
        plain = plain.replace(phrase, "");
    }
    if let Some(phrase) = NEVER.iter().find(|phrase| plain.contains(**phrase)) {
        say(format!("explains instead of naming, with 「{phrase}」."));
    }
    let counts = |(number, unit): (char, char)| {
        (number.is_numeric() || "一二三".contains(number)) && COUNTERS.contains(unit)
    };
    if text.chars().zip(text.chars().skip(1)).any(counts) {
        say("counts things in pieces.".into());
    }

    let longest = match kind {
        Kind::Button => 12,
        Kind::Label => 18,
        Kind::State => 20,
        Kind::Message => 40,
    };
    let length = without_gaps(text).chars().count();
    if length > longest {
        say(format!(
            "has {length} letters, and {longest} are the most here."
        ));
    }
    let is_sentence = text.contains(['。', '？']);
    let ends = |endings: &[&str]| {
        let end = text.split(['（', ':']).next().unwrap_or_default();
        endings
            .iter()
            .any(|e| end.trim_end_matches(['。', '？']).ends_with(e))
    };
    let polite = &[
        "ません",
        "ませんでした",
        "ました",
        "です",
        "ます",
        "ください",
        "ますか",
    ];
    if text.ends_with('。') && text.matches('。').count() == 1 {
        say("is one sentence and needs no 「。」 at its end.".into());
    }
    if ["（{error}）", "（{why}）"]
        .iter()
        .any(|gap| text.contains(gap))
    {
        say("puts an error in brackets, which may hold brackets itself. Use 「: 」.".into());
    }
    match kind {
        Kind::Button | Kind::Label if is_sentence || ends(polite) => {
            say("is a sentence. It has to be a name or 「〜を作成」.".into());
        }
        Kind::State if is_sentence || (ends(polite) && !ends(&["しました"])) => {
            say("is a sentence. It has to be a word like 「録音中」.".into());
        }
        Kind::Message if !text.starts_with('{') && !ends(polite) => {
            say("does not end like a sentence.".into());
        }
        Kind::Button | Kind::Label | Kind::State | Kind::Message => {}
    }
    problems
}

fn without_gaps(text: &str) -> String {
    let parts = text.split('{').enumerate();
    parts
        .map(|(n, part)| match (n, part.split_once('}')) {
            (1.., Some((_, rest))) => rest,
            _ => part,
        })
        .collect()
}

/// What stands before the place that is being read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Before {
    /// The beginning, a break, a gap, or a word in Latin letters.
    Open,
    Noun,
    /// Something has to follow.
    Joint,
    End,
}

struct Reader<'a> {
    terms: &'a [Term],
}

impl Reader<'_> {
    /// The furthest place that cannot be read, when the text is not made of terms.
    fn read(&self, text: &str) -> Result<(), String> {
        let mut furthest = text;
        if self.goes_on(text, Before::Open, &mut furthest) {
            Ok(())
        } else {
            Err(furthest.to_owned())
        }
    }

    fn goes_on<'t>(&self, rest: &'t str, before: Before, furthest: &mut &'t str) -> bool {
        if rest.len() < furthest.len() {
            *furthest = rest;
        }
        let Some(first) = rest.chars().next() else {
            return before != Before::Joint;
        };
        if first == '{' {
            let after = rest.split_once('}').map_or("", |(_, after)| after);
            return self.goes_on(after, Before::Open, furthest);
        }
        if BREAKS.contains(first) {
            let after = &rest[first.len_utf8()..];
            return before != Before::Joint && self.goes_on(after, Before::Open, furthest);
        }
        if first.is_ascii() {
            let after = rest.trim_start_matches(|c: char| c.is_ascii() && c != '{');
            return self.goes_on(after, Before::Open, furthest);
        }
        let joined = before != Before::Joint && before != Before::End;
        let by_joint = joined
            && JOINTS.iter().any(|joint| {
                rest.strip_prefix(joint)
                    .is_some_and(|after| self.goes_on(after, Before::Joint, furthest))
            });
        by_joint
            || self.terms.iter().any(|term| {
                let fits = match term.kind {
                    TermKind::Suffix | TermKind::Ending => before == Before::Noun,
                    TermKind::Noun | TermKind::Modifier => {
                        matches!(before, Before::Open | Before::Joint)
                    }
                    TermKind::Predicate => before != Before::End && before != Before::Noun,
                };
                let next = match term.kind {
                    TermKind::Noun | TermKind::Suffix => Before::Noun,
                    TermKind::Modifier => Before::Joint,
                    TermKind::Predicate | TermKind::Ending => Before::End,
                };
                fits && rest
                    .strip_prefix(term.word.as_str())
                    .is_some_and(|after| self.goes_on(after, next, furthest))
            })
    }
}

/// A term nobody uses is a door left open.
fn unused(terms: &[Term]) -> Vec<String> {
    terms
        .iter()
        .filter(|term| !ALL.iter().any(|entry| entry.text.contains(&term.word)))
        .map(|term| {
            format!(
                "{TERMS_FILE}: nothing uses {} any more. Drop it.",
                term.word
            )
        })
        .collect()
}

/// README.md is prose, so only what it quotes from the screen must be on the screen.
fn readme_problems(readme: &str, words: &[Entry]) -> Vec<String> {
    let quoted = readme
        .split('「')
        .skip(1)
        .filter_map(|r| r.split_once('」'));
    let unknown = quoted
        .map(|(quote, _)| quote)
        .filter(|quote| !words.iter().any(|entry| entry.text == *quote))
        .map(|quote| format!("README.md quotes 「{quote}」, which is not on the screen."));
    let counted = readme.lines().filter(|line| {
        let pairs = line.chars().zip(line.chars().skip(1));
        pairs
            .into_iter()
            .any(|(n, unit)| n.is_numeric() && unit == '本')
    });
    unknown
        .chain(counted.map(|line| format!("README.md counts things in pieces: {line}")))
        .collect()
}

/// Looks every quote up in the file it is said to come from. Needs the network.
pub fn check_sources() -> Result<(), String> {
    let repo = Repo::load()?;
    let file = find(&repo, TERMS_FILE).ok_or("no terms")?;
    let (terms, problems) = read_terms(&file.text);
    if !problems.is_empty() {
        return Err(problems.join("\n"));
    }
    let folder = std::env::temp_dir().join(format!("terms-{}", std::process::id()));
    let mut sources: Vec<&str> = terms.iter().map(|term| term.source.as_str()).collect();
    sources.sort_unstable();
    sources.dedup();
    let mut missing = Vec::new();
    for (n, source) in sources.iter().enumerate() {
        let (repository, commit, path) = place(source).ok_or("not a permanent link")?;
        let there = folder.join(n.to_string());
        std::fs::create_dir_all(&there).map_err(|error| error.to_string())?;
        let git = |args: &[&str]| {
            let output = Command::new("git").current_dir(&there).args(args).output();
            let output = output.map_err(|error| error.to_string())?;
            if output.status.success() {
                Ok(String::from_utf8_lossy(&output.stdout).into_owned())
            } else {
                Err(String::from_utf8_lossy(&output.stderr).into_owned())
            }
        };
        git(&["init", "--quiet"])?;
        git(&["remote", "add", "origin", &repository])?;
        let only_this = [
            "fetch",
            "--quiet",
            "--depth=1",
            "--filter=blob:none",
            "origin",
            commit,
        ];
        git(&only_this)?;
        let text = git(&["show", &format!("{commit}:{path}")])?;
        let theirs: Vec<&Term> = terms.iter().filter(|term| term.source == *source).collect();
        eprintln!("{repository}: {} terms", theirs.len());
        for term in theirs.iter().filter(|term| !text.contains(&term.quote)) {
            missing.push(format!("{source} does not say 「{}」", term.quote));
        }
    }
    std::fs::remove_dir_all(&folder).ok();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(missing.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [Kind; 4] = [Kind::Button, Kind::Label, Kind::State, Kind::Message];

    fn terms() -> Vec<Term> {
        let (terms, problems) = read_terms(include_str!("../../crates/words/terms.tsv"));
        assert_eq!(problems, Vec::<String>::new());
        terms
    }

    /// What the owner of this app had to point out by hand, before this check was here.
    #[test]
    fn every_wording_that_was_ever_sent_back_is_refused() {
        let sent_back = [
            "音量を見ているだけで、まだ録音していません",
            "止める",
            "小さな帯にする",
            "窓に戻す",
            "混ぜた1本を作成",
            "2本を混ぜた1本も保存",
            "Microsoft Teams の音はまだありません。",
            "他のアプリで使用中です。",
            "録音が中断されました（{error}）",
        ];
        for text in sent_back {
            for kind in KINDS {
                let problems = problems_with(kind, text, &terms());
                assert!(!problems.is_empty(), "{kind:?} {text}");
            }
        }
    }

    #[test]
    fn what_replaced_them_is_accepted() {
        for (kind, text) in [
            (Kind::Button, "停止"),
            (Kind::Button, "録音停止"),
            (Kind::Button, "コンパクト表示"),
            (Kind::Button, "元のサイズに戻す"),
            (Kind::Button, "ミックスを作成"),
            (Kind::Label, "ミックスも保存"),
            (Kind::State, "無音"),
        ] {
            assert_eq!(problems_with(kind, text, &terms()), Vec::<String>::new());
        }
    }

    #[test]
    fn known_words_do_not_make_a_new_one() {
        let refused = |kind, text| !problems_with(kind, text, &terms()).is_empty();
        assert!(refused(Kind::Button, "録音フォルダー保存"));
        assert!(refused(Kind::Button, "録音を"));
        assert!(refused(Kind::Button, "録音を開始しました"));
        assert!(refused(Kind::Button, "フォルダーを開けません"));
        assert!(refused(Kind::State, "録音中です。"));
        assert!(refused(Kind::Message, "録音の開始"));
        assert!(refused(Kind::Button, "音声認識モデルの更新を確認"));
    }

    #[test]
    fn a_term_needs_someone_who_says_it() {
        let link = format!("https://github.com/a/b/blob/{}/ja.po", "0".repeat(40));
        let table = |row: &str| read_terms(&format!("head\n{row}\n")).1.len();
        assert_eq!(table(&format!("録音\tnoun\tA\t録音する\t{link}")), 0);
        assert_eq!(table(&format!("録音\tnoun\tA\t保存する\t{link}")), 1);
        assert_eq!(
            table("録音\tnoun\tA\t録音する\thttps://github.com/a/b/blob/main/ja.po"),
            1
        );
        assert_eq!(table("録音\tnoun\tA\t録音する\t"), 1);
        assert_eq!(table("録音\tnoun"), 1);
    }

    #[test]
    fn words_outside_their_file_are_found() {
        let repo = |path: &str, text: &str| Repo {
            files: vec![TextFile {
                path: path.into(),
                text: text.into(),
            }],
            ..Repo::default()
        };
        let line = "let label = \"止める\";";
        assert_eq!(
            words_live_in_one_file(&repo("crates/app/src/a.rs", line)).len(),
            1
        );
        assert!(words_live_in_one_file(&repo(WORDS_FILE, line)).is_empty());
        let test = format!("#[cfg(test)]\n{line}");
        assert!(words_live_in_one_file(&repo("crates/app/src/a.rs", &test)).is_empty());
        assert!(words_live_in_one_file(&repo("crates/app/src/a.rs", "// 止める")).is_empty());
    }

    #[test]
    fn the_readme_quotes_what_is_on_the_screen() {
        let words = [Entry {
            kind: Kind::Button,
            name: "START",
            text: "録音開始",
        }];
        assert!(readme_problems("「録音開始」を押します。", &words).is_empty());
        assert_eq!(readme_problems("「録音する」を押します。", &words).len(), 1);
        assert_eq!(readme_problems("2本のファイル", &words).len(), 1);
    }
}
