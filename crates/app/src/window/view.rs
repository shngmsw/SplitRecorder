//! Draws both forms of the window.

use recorder_words::{self as words, Data, Words};
use std::time::Duration;

use eframe::egui::{self, ComboBox, Frame, Layout, Margin, Ui, vec2};
use recorder_capture::{MicChoice, PcChoice};
use recorder_core::Track;
use recorder_core::recorder::{Health, TrackStatus};

use super::{Click, Form, Window};
use crate::list::Wish;
use crate::look;
use crate::pages::{self, Page, Shown};
use crate::parts::{self, Icon, Paint};
use crate::session::{Last, Session};
use crate::space::{self, Left};
use crate::transcriber::State as Written;
use crate::{list, places};

/// How far a level falls per redraw after a loud moment.
const FALL: f32 = 0.85;
/// Room for the names of the tracks.
const LABELS: f32 = 114.0;
/// Anything above this is sound. Apps that play nothing send exact zeros.
const SOUND: f32 = 1e-5;
/// The rows under the list.
const FOOTER: f32 = 26.0;
const PATIENCE: Duration = Duration::from_secs(15);

impl Window {
    /// The peak falls slowly, or the levels would be too nervous to read.
    fn tracks(&mut self) -> Vec<(TrackStatus, f32)> {
        let status = match &self.session {
            Session::Ready(listening) => listening.status(),
            Session::Recording(recording) => recording.status(),
            Session::Closed(_)
            | Session::Opening(_)
            | Session::Failed(_)
            | Session::Saving(_)
            | Session::Done(_) => Vec::new(),
        };
        let heard = |track: &TrackStatus| track.track == Track::Pc && track.peak > SOUND;
        if status.iter().any(heard) {
            self.silent_since = None;
        }
        status
            .into_iter()
            .zip(&mut self.levels)
            .map(|(track, level)| {
                *level = track.peak.max(*level * FALL);
                (track, *level)
            })
            .collect()
    }

    fn mic_picker(&mut self, ui: &mut Ui) -> Option<Click> {
        let read = self.choices.now.mics.as_ref();
        let mics = read.and_then(|mics| mics.as_deref().ok());
        let selected = match &self.mic {
            MicChoice::SystemDefault => words::DEFAULT_MIC.into(),
            MicChoice::Device(id) => mics.map_or(Data::new(""), |mics| {
                mics.iter()
                    .find(|mic| mic.id == *id)
                    .map_or(words::MISSING_MIC.into(), |mic| Data::new(&mic.name))
            }),
        };
        let mut picked = self.mic.clone();
        let list = ComboBox::from_id_salt("mic")
            .width(ui.available_width())
            .truncate()
            .selected_text(selected.text())
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut picked,
                    MicChoice::SystemDefault,
                    words::DEFAULT_MIC.text(),
                );
                for mic in mics.unwrap_or_default() {
                    let choice = MicChoice::Device(mic.id.clone());
                    ui.selectable_value(&mut picked, choice, &mic.name);
                }
            });
        self.list_is_open |= list.inner.is_some();
        if let Some(Err(error)) = read {
            parts::sentence(ui, Data::new(error), look::RED);
        }
        if picked == self.mic {
            return None;
        }
        self.mic = picked;
        self.settings.set_mic(&self.mic);
        self.save();
        Some(Click::Listen)
    }

    fn app_picker(&mut self, ui: &mut Ui) -> Option<Click> {
        let read = self.choices.now.apps.as_ref();
        let apps = read.and_then(|apps| apps.as_deref().ok());
        let selected = match &self.pc {
            PcChoice::Everything => words::DESKTOP.into(),
            PcChoice::App(app) => Data::new(&app.name),
        };
        let mut picked = self.pc.clone();
        let list = ComboBox::from_id_salt("app")
            .width(ui.available_width())
            .truncate()
            .selected_text(selected.text())
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut picked, PcChoice::Everything, words::DESKTOP.text());
                for app in apps.unwrap_or_default() {
                    ui.selectable_value(&mut picked, PcChoice::App(app.clone()), &app.name);
                }
            });
        self.list_is_open |= list.inner.is_some();
        if let Some(Err(error)) = read {
            parts::sentence(ui, Data::new(error), look::RED);
        }
        if let PcChoice::App(app) = &self.pc
            && app.hides_its_calls()
        {
            let warning = words::calls_may_be_missing(&app.name);
            parts::sentence(ui, warning, look::RED);
        }
        if picked == self.pc {
            return None;
        }
        self.pc = picked;
        self.settings.set_pc(&self.pc);
        self.save();
        Some(Click::Listen)
    }

    /// Nothing came for a while from the app that was picked. Everything the PC plays may well
    /// be nothing, but whoever picks an app waits for its sound.
    fn app_is_silent(&self) -> bool {
        matches!(self.pc, PcChoice::App(_))
            && self
                .silent_since
                .is_some_and(|since| since.elapsed() > PATIENCE)
    }

    fn level(&self, ui: &mut Ui, track: &TrackStatus, peak: f32, width: f32) {
        let recording = matches!(self.session, Session::Recording(_));
        let missing = recording && track.track == Track::Pc && self.app_is_silent();
        if missing || matches!(track.health, Health::Reconnecting(_)) {
            parts::silent(ui, width);
        } else {
            parts::level(ui, peak, width);
        }
    }

    pub(super) fn full(&mut self, ui: &mut Ui) -> Option<Click> {
        let mut click = None;
        let recording = matches!(self.session, Session::Recording(_));
        let (bar, _) = ui.allocate_exact_size(
            vec2(ui.available_width(), look::TITLE_HEIGHT),
            egui::Sense::hover(),
        );
        parts::drag_window(ui, bar);
        parts::title(ui, bar, places::APP);
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(bar.shrink2(vec2(6.0, 0.0)))
                .layout(Layout::right_to_left(egui::Align::Center)),
            |ui| {
                if parts::icon(ui, Icon::Close, words::CLOSE) {
                    click = Some(Click::Close);
                }
                if parts::icon(ui, Icon::Minimize, words::MINIMIZE) {
                    click = Some(Click::Minimize);
                }
                if recording && parts::icon(ui, Icon::Shrink, words::COMPACT_VIEW) {
                    click = Some(Click::Show(Form::Strip));
                }
                if self.is_home() && parts::icon(ui, Icon::Settings, words::SETTINGS) {
                    click = Some(Click::Settings);
                }
            },
        );
        Frame::new()
            .inner_margin(Margin::same(look::MARGIN))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = look::GAP;
                let choice = match &self.page {
                    Page::Main => {
                        return click.or(self.main_page(ui));
                    }
                    Page::Settings => pages::settings(ui, &self.shown(), self.lowest),
                    Page::AskClose => pages::ask_close(ui),
                    Page::AskStop => pages::ask_stop(ui),
                    Page::AskModel(take) => pages::ask_model(ui, take),
                    Page::Update => pages::update(ui, &self.updates),
                };
                click.or(choice.map(Click::Chose))
            })
            .inner
    }

    fn shown(&self) -> Shown {
        Shown {
            folder: self.settings.folder(),
            choosing_folder: self.choosing_folder.is_some(),
            shortcut: self.shortcut,
            format: self.wanted().format,
            mix: self.settings.mix,
            gpu: self.transcriber.gpu().map(str::to_owned),
            processor: self.settings.processor(),
            speed: self.transcriber.speed().cloned(),
            on_close: self.settings.on_close,
            check_for_updates: self.settings.check_for_updates,
            save_error: self.save_error.clone(),
        }
    }

    fn main_page(&mut self, ui: &mut Ui) -> Option<Click> {
        let mut click = None;
        let tracks = self.tracks();
        let left = self.space.left(&self.settings.folder());
        let wide = vec2(ui.available_width(), 42.0);
        let main =
            |ui: &mut Ui, label, paint| parts::button(ui, label, wide, look::bold(15.0), paint);
        match &self.session {
            Session::Closed(_) | Session::Opening(_) | Session::Ready(_) | Session::Failed(_) => {
                self.list_is_open = false;
                click = self.mic_picker(ui);
                click = self.app_picker(ui).or(click);
            }
            Session::Recording(recording) => {
                let time = recording.elapsed();
                parts::row(ui, 38.0, |ui| {
                    parts::dot(ui);
                    parts::text(ui, words::RECORDING, look::bold(13.0), look::RED);
                    parts::time(ui, time, 26.0);
                });
            }
            Session::Saving(_) | Session::Done(_) => {}
        }
        for (track, peak) in &tracks {
            parts::row(ui, 18.0, |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let name = self.name(track.track, words::DESKTOP);
                let width = LABELS - 10.0;
                parts::short_text(ui, name, look::body(13.0), look::TEXT, width);
                let start = ui.min_rect().left() + LABELS;
                ui.add_space(start - ui.cursor().left());
                self.level(ui, track, *peak, ui.available_width());
            });
        }
        for (track, _) in &tracks {
            if let Health::Reconnecting(why) = &track.health {
                let silent = words::reconnecting(why);
                parts::sentence(ui, silent, look::RED);
            }
        }
        match &self.session {
            Session::Closed(_) | Session::Opening(_) => {
                parts::sentence(ui, words::PREPARING, look::QUIET_TEXT);
                ui.add_enabled_ui(false, |ui| main(ui, words::START, Paint::Green));
            }
            Session::Ready(_) => {
                if main(ui, words::START, Paint::Green) {
                    click = Some(Click::Record);
                }
            }
            Session::Failed(error) => {
                parts::sentence(ui, Data::new(error), look::RED);
                if main(ui, words::RETRY, Paint::Green) {
                    click = Some(Click::Listen);
                }
            }
            Session::Recording(recording) => {
                if !recording.is_writing() {
                    let full = words::CANNOT_WRITE;
                    parts::sentence(ui, full, look::RED);
                }
                if let Left::Time(time) = left
                    && time < space::SHORT_DURING
                {
                    let short = words::short_of_room(space::describe(time));
                    parts::sentence(ui, short, look::RED);
                }
                if main(ui, words::STOP, Paint::Red) {
                    click = Some(Click::Stop);
                }
            }
            Session::Saving(_) => {
                parts::sentence(ui, words::SAVING, look::QUIET_TEXT);
            }
            // The strip shows it, or the devices already open again.
            Session::Done(_) => {}
        }
        if matches!(
            self.session,
            Session::Closed(_) | Session::Opening(_) | Session::Ready(_) | Session::Failed(_)
        ) {
            click = click.or(self.list(ui));
            click = click.or(self.footer(ui, left));
            click = click.or(self.update_notice(ui));
        }
        click
    }

    fn list(&mut self, ui: &mut Ui) -> Option<Click> {
        let mut below = FOOTER + look::GAP + f32::from(look::MARGIN);
        if self.updates.newer().is_some() {
            below += FOOTER + look::GAP;
        }
        let lowest = self.lowest - below;
        let format = self.wanted().format;
        let work = list::Work {
            format,
            converter: &self.converter,
            transcriber: &self.transcriber,
            newest: self.newest.as_deref(),
        };
        let cut_short = self.cut_short.as_deref();
        list::list(ui, &mut self.takes, work, cut_short, lowest).map(Click::Wished)
    }

    /// What a level bar shows: the app by its name when only one is recorded.
    fn name(&self, track: Track, everything: words::Label) -> Data {
        match (track, &self.pc) {
            (Track::Mic, _) => words::MIC.into(),
            (Track::Pc, PcChoice::Everything) => everything.into(),
            (Track::Pc, PcChoice::App(app)) => Data::new(&app.name),
        }
    }

    fn update_notice(&self, ui: &mut Ui) -> Option<Click> {
        let version = self.updates.newer()?;
        let mut click = None;
        parts::row(ui, FOOTER, |ui| {
            let text = words::new_version(version);
            parts::text(ui, text, look::body(12.0), look::GREEN);
            let size = vec2(82.0, 26.0);
            ui.add_space(ui.available_width() - size.x);
            if parts::button(ui, words::UPDATE, size, look::body(12.0), Paint::Plain) {
                click = Some(Click::Update);
            }
        });
        click
    }

    fn footer(&self, ui: &mut Ui, left: Left) -> Option<Click> {
        let mut click = None;
        parts::row(ui, FOOTER, |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let small = |ui: &mut Ui, label, width| {
                let size = vec2(width, 26.0);
                parts::button(ui, label, size, look::body(12.0), Paint::Plain)
            };
            if small(ui, words::FOLDER, 90.0) {
                click = Some(Click::OpenFolder(self.settings.folder()));
            }
            let (text, color): (Data, _) = match left {
                Left::NotKnownYet => return,
                Left::NoFolder => (words::NO_FOLDER.into(), look::RED),
                Left::Time(time) => (
                    words::room(space::describe(time)).into(),
                    if time < space::SHORT_BEFORE {
                        look::RED
                    } else {
                        look::QUIET_TEXT
                    },
                ),
            };
            parts::text_at_end(ui, text, look::body(12.0), color);
        });
        click
    }

    pub(super) fn strip(&mut self, ui: &mut Ui) -> Option<Click> {
        let mut click = None;
        parts::drag_window(ui, ui.max_rect());
        let tracks = self.tracks();
        let left = self.space.left(&self.settings.folder());
        let small = |ui: &mut Ui, label, width, paint| {
            parts::button(ui, label, vec2(width, 26.0), look::bold(12.0), paint)
        };
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 9.0;
            ui.add_space(16.0);
            match &self.session {
                Session::Recording(recording) => {
                    parts::dot(ui);
                    let state = if recording.is_writing() {
                        words::RECORDING
                    } else {
                        words::WRITE_ERROR
                    };
                    parts::text(ui, state, look::bold(13.0), look::RED);
                    parts::time(ui, recording.elapsed(), 18.0);
                    for (track, peak) in &tracks {
                        let name = self.name(track.track, words::DESKTOP_SHORT);
                        parts::short_text(ui, name, look::body(12.0), look::TEXT, 92.0);
                        self.level(ui, track, *peak, 46.0);
                    }
                    if let Left::Time(time) = left
                        && time < space::SHORT_DURING
                    {
                        let short = words::room(space::describe(time));
                        parts::text(ui, short, look::bold(12.0), look::RED);
                    }
                    if small(ui, words::STOP_SHORT, 58.0, Paint::Red) {
                        click = Some(Click::Stop);
                    }
                    if parts::icon(ui, Icon::Expand, words::FULL_VIEW) {
                        click = Some(Click::Show(Form::Full));
                    }
                }
                // Only a take that was started from the notification area ends here.
                Session::Done(Last::Saved { dir, length }) => {
                    let written = self.transcriber.state(dir);
                    let (text, color) = list::progress(self.converter.state(dir), written)
                        .or_else(|| Some((list::done(dir, &self.transcriber)?, look::TEXT)))
                        .unwrap_or_else(|| (words::SAVED.into(), look::TEXT));
                    parts::short_text(ui, text, look::body(13.0), color, 230.0);
                    // Beside the time a transcript takes, this one would be mistaken for it.
                    let is_next_to_another = matches!(written, Written::Writing(_))
                        || self.transcriber.done(dir).is_some();
                    if !is_next_to_another {
                        parts::time(ui, *length, 18.0);
                    }
                    if let Some(transcript) = self.takes.transcript(dir) {
                        if small(ui, words::OPEN_TRANSCRIPT, 122.0, Paint::Green) {
                            click = Some(Click::Wished(Wish::Open(transcript.to_owned())));
                        }
                    } else if written.is_still() {
                        let paint = if written == Written::NoSpeech {
                            Paint::Plain
                        } else {
                            Paint::Green
                        };
                        if small(ui, words::TRANSCRIBE_NOW, 84.0, paint) {
                            click = Some(Click::Wished(Wish::Transcribe(dir.clone())));
                        }
                    }
                    if small(ui, words::OPEN_FOLDER, 122.0, Paint::Plain) {
                        click = Some(Click::OpenFolder(dir.clone()));
                    }
                    if parts::icon(ui, Icon::Close, words::CLOSE) {
                        click = Some(Click::Finish);
                    }
                }
                Session::Saving(_)
                | Session::Closed(_)
                | Session::Opening(_)
                | Session::Ready(_)
                | Session::Failed(_)
                | Session::Done(Last::Damaged { .. }) => {
                    parts::text(ui, words::SAVING, look::body(13.0), look::TEXT);
                }
            }
            ui.add_space(3.0);
        });
        click
    }
}
