//! Every take in the folder, below the button that records.

use recorder_words::{self as words, Button, Data, Words};
use std::path::{Path, PathBuf};

use eframe::egui::{Align, Color32, Key, Layout, Popup, TextEdit, Ui, vec2};
use recorder_core::convert::Wanted;
use recorder_core::file::Format;
use recorder_core::speed::Processor;
use recorder_online::Progress;

use crate::converter::{Converter, State};
use crate::look;
use crate::parts::{self, Icon, Paint};
use crate::takes::{Item, Takes, clock, size};
use crate::transcriber::{State as Written, Transcriber};

/// What a click on a take asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    PlayOrPause(PathBuf),
    /// From 0 to 1.
    Seek(PathBuf, f32),
    StartRenaming(PathBuf),
    FinishRenaming,
    CancelRenaming,
    Open(PathBuf),
    Convert(PathBuf, Wanted),
    Transcribe(PathBuf),
    CancelTranscript(PathBuf),
    Recycle(PathBuf),
}

/// Three takes, and the edge of a fourth, which says that there are more below.
const HEIGHT: f32 = 172.0;
const ROW: f32 = 42.0;

/// What is being done with the takes, and what they become.
#[derive(Clone, Copy)]
pub struct Work<'a> {
    pub converter: &'a Converter,
    pub transcriber: &'a Transcriber,
    pub format: Format,
    /// The take of a moment ago.
    pub newest: Option<&'a Path>,
}

/// Nothing is drawn while there is no take, so a new app shows only what it needs.
pub fn list(
    ui: &mut Ui,
    takes: &mut Takes,
    work: Work<'_>,
    cut_short: Option<&str>,
    lowest: f32,
) -> Option<Wish> {
    let is_empty = takes.items.as_ref().is_none_or(Vec::is_empty);
    if is_empty && cut_short.is_none() && takes.error.is_none() {
        return None;
    }
    let mut wish = None;
    parts::text(ui, words::TAKES, look::bold(15.0), look::TEXT);
    for error in cut_short.into_iter().chain(takes.error.as_deref()) {
        parts::sentence(ui, Data::new(error), look::RED);
    }
    if is_empty {
        return None;
    }
    let height = (lowest - ui.cursor().top()).clamp(ROW, HEIGHT);
    let to_top = std::mem::take(&mut takes.to_top);
    parts::scrolling(ui, "takes", height, to_top, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        let items = takes.items.take();
        for item in items.iter().flatten() {
            parts::line(ui);
            wish = match (wish.take(), row(ui, item, takes, work)) {
                // A click elsewhere ends the typing too, and is what was meant.
                (None | Some(Wish::FinishRenaming), Some(other)) => Some(other),
                (first, _) => first,
            };
        }
        takes.items = items;
    });
    wish
}

fn row(ui: &mut Ui, item: &Item, takes: &mut Takes, work: Work<'_>) -> Option<Wish> {
    let mut wish = None;
    let state = work.converter.state(&item.dir);
    let written = work.transcriber.state(&item.dir);
    let playing = takes.player(&item.dir).is_some_and(|p| !p.is_paused());
    let renaming = takes.renaming.as_ref().is_some_and(|r| r.dir == item.dir);
    let act = act(item, written).filter(|_| !renaming);
    parts::row(ui, ROW, |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (icon, label) = if playing {
            (Icon::Pause, words::PAUSE)
        } else {
            (Icon::Play, words::PLAY)
        };
        if parts::icon(ui, icon, label) {
            wish = Some(Wish::PlayOrPause(item.dir.clone()));
        }
        let gap = ui.spacing().item_spacing.x;
        let buttons = act.as_ref().map_or(0.0, |(_, _, width)| width + gap);
        let width = ui.available_width() - buttons - 24.0 - gap;
        ui.allocate_ui_with_layout(vec2(width, 36.0), Layout::top_down(Align::Min), |ui| {
            ui.set_min_width(width);
            ui.spacing_mut().item_spacing.y = 2.0;
            if let Some(renaming) = takes.renaming.as_mut().filter(|r| r.dir == item.dir) {
                let field = ui.add(TextEdit::singleline(&mut renaming.text).desired_width(width));
                if std::mem::take(&mut renaming.is_new) {
                    field.request_focus();
                } else if field.lost_focus() {
                    let given_up = ui.input(|input| input.key_pressed(Key::Escape));
                    wish = Some(if given_up {
                        Wish::CancelRenaming
                    } else {
                        Wish::FinishRenaming
                    });
                }
            } else {
                parts::short_text(
                    ui,
                    Data::new(&item.title),
                    look::bold(13.0),
                    look::TEXT,
                    width,
                );
                let (about, color) = about(item, state, written, work.transcriber);
                parts::short_text(ui, about, look::body(11.5), color, width);
            }
        });
        if let Some((label, wanted, width)) = act {
            let is_newest = work.newest == Some(&item.dir)
                && item.transcript.is_none()
                && written != Written::NoSpeech;
            let paint = if is_newest {
                Paint::Green
            } else {
                Paint::Plain
            };
            if parts::button(ui, label, vec2(width, 26.0), look::body(12.0), paint) {
                wish = Some(wanted);
            }
        }
        if !renaming {
            wish = wish.take().or(menu(ui, item, state, written, work.format));
        }
    });
    // What went wrong is read as a whole, so it gets lines of its own.
    if let Some((error, look::RED)) = progress(state, written) {
        parts::sentence(ui, error, look::RED);
    }
    if let Some(player) = takes.player(&item.dir) {
        let (at, length) = (player.position(), player.length());
        parts::row(ui, 18.0, |ui| {
            parts::text(
                ui,
                Data::new(clock(at.duration())),
                look::body(11.5),
                look::TEXT,
            );
            let end = clock(length.duration());
            let room = ui.available_width() - 48.0;
            let part = at.get() as f32 / length.get().max(1) as f32;
            if let Some(to) = parts::seek_bar(ui, part, room) {
                wish = Some(Wish::Seek(item.dir.clone(), to));
            }
            parts::text_at_end(ui, Data::new(end), look::body(11.5), look::QUIET_TEXT);
        });
    }
    wish
}

/// What most takes are kept for, one press away. Everything else is in the menu.
fn act(item: &Item, written: Written<'_>) -> Option<(Button, Wish, f32)> {
    if let Some(transcript) = &item.transcript {
        let open = Wish::Open(transcript.clone());
        return Some((words::OPEN_TRANSCRIPT, open, 104.0));
    }
    written.is_still().then(|| {
        let start = Wish::Transcribe(item.dir.clone());
        (words::TRANSCRIBE_NOW, start, 72.0)
    })
}

/// What is happening to a take right now, or what went wrong with it.
pub fn progress(state: State<'_>, written: Written<'_>) -> Option<(Data, Color32)> {
    let percent = words::percent;
    let converting = match state {
        State::Idle => None,
        State::Waiting => Some((words::WAITING_TO_CONVERT.into(), look::QUIET_TEXT)),
        State::Working(part) => Some((words::converting(percent(part)).into(), look::GREEN)),
        State::Failed(error) => {
            let why = words::because(words::CANNOT_CONVERT, error);
            Some((why.into(), look::RED))
        }
    };
    match written {
        Written::Idle => converting,
        // The transcript begins when the files stay as they are.
        Written::Waiting if matches!(state, State::Waiting | State::Working(_)) => converting,
        Written::Waiting => Some((words::WAITING_TO_TRANSCRIBE.into(), look::QUIET_TEXT)),
        Written::Fetching(Progress::Downloading(part) | Progress::Unpacking(part)) => {
            Some((words::downloading_model(percent(part)).into(), look::GREEN))
        }
        Written::Writing(at) => {
            let mut facts = vec![words::transcribing(percent(at.part)).to_string()];
            if let Some((by, since)) = at.by {
                facts.push(processor(by).to_string());
                facts.push(clock(since.elapsed()));
            }
            Some((Data::new(facts.join("\u{3000}")), look::GREEN))
        }
        Written::NoSpeech => Some((words::NO_SPEECH.into(), look::QUIET_TEXT)),
        Written::Failed(error) => {
            let why = words::because(words::CANNOT_TRANSCRIBE, error);
            Some((why.into(), look::RED))
        }
    }
}

/// How long the transcript took, and what made it.
pub fn done(dir: &Path, transcriber: &Transcriber) -> Option<Data> {
    let done = transcriber.done(dir)?;
    Some(words::transcribed(clock(done.took), processor(done.by)).into())
}

pub fn processor(processor: Processor) -> Button {
    match processor {
        Processor::Gpu => words::GPU,
        Processor::Cpu => words::CPU,
    }
}

fn about(
    item: &Item,
    state: State<'_>,
    written: Written<'_>,
    transcriber: &Transcriber,
) -> (Data, Color32) {
    if let Some(now) = progress(state, written)
        && now.1 != look::RED
    {
        return now;
    }
    if let Some(done) = done(&item.dir, transcriber) {
        return (done, look::QUIET_TEXT);
    }
    let mut facts: Vec<String> = item.date.iter().cloned().collect();
    facts.push(clock(item.length));
    facts.push(item.format.to_string());
    facts.push(size(item.bytes));
    (Data::new(facts.join("\u{3000}")), look::QUIET_TEXT)
}

fn menu(
    ui: &mut Ui,
    item: &Item,
    state: State<'_>,
    written: Written<'_>,
    format: Format,
) -> Option<Wish> {
    let dir = || item.dir.clone();
    let mut wishes = vec![(words::OPEN_FOLDER, Wish::Open(dir()))];
    if let Some(transcript) = &item.transcript {
        wishes.push((words::OPEN_TRANSCRIPT, Wish::Open(transcript.clone())));
    }
    // A take that is being worked on must stay where it is.
    let is_still = written.is_still();
    if !is_still {
        wishes.push((words::CANCEL_TRANSCRIPT, Wish::CancelTranscript(dir())));
    } else if item.transcript.is_none() {
        wishes.push((words::TRANSCRIBE, Wish::Transcribe(dir())));
    }
    if is_still && matches!(state, State::Idle | State::Failed(_)) {
        wishes.push((words::RENAME, Wish::StartRenaming(dir())));
        if item.format == Format::Wav && format != Format::Wav {
            let wanted = Wanted { format, mix: false };
            wishes.push((words::convert_to(format), Wish::Convert(dir(), wanted)));
        }
        if !item.has_mix {
            let wanted = Wanted {
                format: item.format,
                mix: true,
            };
            wishes.push((words::MAKE_MIX, Wish::Convert(dir(), wanted)));
        }
        wishes.push((words::DELETE, Wish::Recycle(dir())));
    }
    let button = parts::icon_response(ui, Icon::More, words::MENU);
    Popup::menu(&button)
        .show(|ui| {
            ui.set_min_width(140.0);
            let picked =
                |(label, wish): (Button, Wish)| ui.button(label.text()).clicked().then_some(wish);
            // All of them are drawn before the picked one is taken.
            let picked: Vec<Wish> = wishes.into_iter().filter_map(picked).collect();
            picked.into_iter().next()
        })?
        .inner
}
