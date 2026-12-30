//! The settings and the two questions, which the full window shows in place of the levels.

use recorder_words::{self as words, Button, Data, Label, Words};
use std::path::{Path, PathBuf};

use eframe::egui::{self, ComboBox, Key, Modifiers, Ui, vec2};
use recorder_core::file::Format;
use recorder_core::speed::{Processor, Speed};
use recorder_online::Progress;
use recorder_online::model::Model;
use recorder_system::Shortcut;

use crate::converter::files;
use crate::parts::{self, Paint};
use crate::settings::OnClose;
use crate::updates::{self, Updates};
use crate::{list, look};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Page {
    Main,
    Settings,
    /// The close button was pressed for the first time.
    AskClose,
    /// The app was told to end during a take.
    AskStop,
    /// A transcript of this take needs the model first.
    AskModel(PathBuf),
    Update,
}

/// What a click on a page asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Back,
    ChooseFolder,
    OpenFolder,
    AskForShortcut,
    CancelShortcut,
    SetShortcut(Option<Shortcut>),
    Format(Format),
    Mix(bool),
    Processor(Option<Processor>),
    OnClose(OnClose),
    CloseNow(OnClose),
    StopAndQuit,
    CheckForUpdates(bool),
    FetchModel(PathBuf),
    CancelUpdate,
}

pub struct Shown {
    pub folder: PathBuf,
    pub choosing_folder: bool,
    pub shortcut: ShortcutState,
    pub format: Format,
    pub mix: bool,
    /// There is nothing to choose without one.
    pub gpu: Option<String>,
    pub processor: Option<Processor>,
    /// Both of them on the same speech.
    pub speed: Option<Speed>,
    pub on_close: OnClose,
    pub check_for_updates: bool,
    pub save_error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortcutState {
    Off,
    On(Shortcut),
    /// Another app has the key, so it does nothing here.
    Taken(Shortcut),
    WaitingForKeys,
}

const SMALL: egui::Vec2 = vec2(56.0, 26.0);
/// Between the label of a setting and the setting itself.
const CLOSE: f32 = 6.0;

/// Scrolls where the screen is low, with the way back always in sight.
pub fn settings(ui: &mut Ui, shown: &Shown, lowest: f32) -> Option<Choice> {
    parts::text(ui, words::SETTINGS, look::bold(15.0), look::TEXT);
    let wide = vec2(ui.available_width(), 34.0);
    let below = look::GAP + wide.y + f32::from(look::MARGIN);
    let height = lowest - ui.cursor().top() - below;
    let mut choice = parts::scrolling(ui, "settings", height, false, |ui| all_settings(ui, shown));
    if parts::button(ui, words::BACK, wide, look::body(13.0), Paint::Plain) {
        choice = Some(Choice::Back);
    }
    choice
}

fn all_settings(ui: &mut Ui, shown: &Shown) -> Option<Choice> {
    let mut choice = None;
    setting(ui, words::SAVE_FOLDER, |ui| {
        two_buttons(
            ui,
            |ui, width| parts::path(ui, &shown.folder, width),
            |ui| {
                ui.add_enabled_ui(!shown.choosing_folder, |ui| {
                    if small(ui, words::CHANGE) {
                        choice = Some(Choice::ChooseFolder);
                    }
                });
                if small(ui, words::OPEN) {
                    choice = Some(Choice::OpenFolder);
                }
            },
        );
    });

    setting(ui, words::FORMAT, |ui| {
        let mut picked = shown.format;
        ComboBox::from_id_salt("format")
            .width(ui.available_width())
            .selected_text(picked.to_string())
            .show_ui(ui, |ui| {
                for format in Format::ALL.into_iter().filter(|f| files().can(*f)) {
                    ui.selectable_value(&mut picked, format, format.to_string());
                }
            });
        if picked != shown.format {
            choice = Some(Choice::Format(picked));
        }
        let mut mix = shown.mix;
        if ui.checkbox(&mut mix, words::ALSO_MIX.text()).changed() {
            choice = Some(Choice::Mix(mix));
        }
    });

    setting(ui, words::SHORTCUT, |ui| {
        let (text, color) = match shown.shortcut {
            ShortcutState::Off => (Data::from(words::NONE), look::QUIET_TEXT),
            ShortcutState::On(shortcut) => (Data::new(shortcut), look::TEXT),
            ShortcutState::Taken(shortcut) => (Data::new(shortcut), look::RED),
            ShortcutState::WaitingForKeys => (words::PRESS_KEYS.into(), look::GREEN),
        };
        let label = |ui: &mut Ui, _| parts::text(ui, text, look::body(13.0), color);
        two_buttons(ui, label, |ui| match shown.shortcut {
            ShortcutState::WaitingForKeys => {
                let both = vec2(2.0 * SMALL.x + 6.0, SMALL.y);
                if parts::button(ui, words::CANCEL, both, look::body(12.0), Paint::Plain) {
                    choice = Some(Choice::CancelShortcut);
                }
            }
            ShortcutState::Off | ShortcutState::On(_) | ShortcutState::Taken(_) => {
                if small(ui, words::CHANGE) {
                    choice = Some(Choice::AskForShortcut);
                }
                ui.add_enabled_ui(shown.shortcut != ShortcutState::Off, |ui| {
                    if small(ui, words::CLEAR) {
                        choice = Some(Choice::SetShortcut(None));
                    }
                });
            }
        });
        if let ShortcutState::Taken(_) = shown.shortcut {
            parts::sentence(ui, words::KEYS_ARE_TAKEN, look::RED);
        }
    });
    if shown.shortcut == ShortcutState::WaitingForKeys {
        choice = choice.or(pressed(ui));
    }

    if let Some(gpu) = &shown.gpu {
        setting(ui, words::TRANSCRIPT, |ui| {
            let recommended = shown.speed.as_ref().map(|speed| speed.recommended);
            let named = |processor| processor_name(processor, recommended);
            let mut picked = shown.processor;
            ComboBox::from_id_salt("processor")
                .width(ui.available_width())
                .selected_text(named(picked).text())
                .show_ui(ui, |ui| {
                    for option in [None, Some(Processor::Gpu), Some(Processor::Cpu)] {
                        ui.selectable_value(&mut picked, option, named(option).text());
                    }
                });
            if picked != shown.processor {
                choice = Some(Choice::Processor(picked));
            }
            parts::text(ui, Data::new(gpu), look::body(12.0), look::QUIET_TEXT);
            if let Some(measured) = shown.speed.as_ref().and_then(measured) {
                parts::text(ui, measured, look::body(12.0), look::QUIET_TEXT);
            }
        });
    }

    setting(ui, words::ON_CLOSE, |ui| {
        let mut picked = shown.on_close;
        ComboBox::from_id_salt("on-close")
            .width(ui.available_width())
            .selected_text(name(picked).text())
            .show_ui(ui, |ui| {
                for option in [OnClose::Ask, OnClose::StayInTray, OnClose::Quit] {
                    ui.selectable_value(&mut picked, option, name(option).text());
                }
            });
        if picked != shown.on_close {
            choice = Some(Choice::OnClose(picked));
        }
    });

    setting(ui, words::UPDATES, |ui| {
        let version = words::version(env!("CARGO_PKG_VERSION"));
        parts::text(ui, version, look::body(13.0), look::TEXT);
        let mut check = shown.check_for_updates;
        let label = words::CHECK_FOR_UPDATES;
        if updates::are_possible() && ui.checkbox(&mut check, label.text()).changed() {
            choice = Some(Choice::CheckForUpdates(check));
        }
    });

    if let Some(error) = &shown.save_error {
        parts::sentence(
            ui,
            words::because(words::CANNOT_SAVE_SETTINGS, error),
            look::RED,
        );
    }
    choice
}

pub fn ask_close(ui: &mut Ui) -> Option<Choice> {
    parts::text(ui, words::ON_CLOSE, look::bold(15.0), look::TEXT);
    let wide = vec2(ui.available_width(), 38.0);
    let mut choice = None;
    for (on_close, paint) in [
        (OnClose::StayInTray, Paint::Green),
        (OnClose::Quit, Paint::Plain),
    ] {
        if parts::button(ui, name(on_close), wide, look::bold(14.0), paint) {
            choice = Some(Choice::CloseNow(on_close));
        }
    }
    cancel(ui).or(choice)
}

pub fn ask_stop(ui: &mut Ui) -> Option<Choice> {
    let question = words::STOP_AND_QUIT_QUESTION;
    parts::text(ui, question, look::bold(15.0), look::TEXT);
    let wide = vec2(ui.available_width(), 38.0);
    let stop = parts::button(ui, words::STOP_AND_QUIT, wide, look::bold(14.0), Paint::Red);
    cancel(ui).or(stop.then_some(Choice::StopAndQuit))
}

pub fn ask_model(ui: &mut Ui, take: &Path) -> Option<Choice> {
    parts::text(ui, words::MODEL_NEEDED, look::bold(15.0), look::TEXT);
    let size = words::megabytes(Model::new().megabytes());
    parts::text(ui, size, look::body(13.0), look::TEXT);
    let wide = vec2(ui.available_width(), 38.0);
    let font = look::bold(14.0);
    let fetch = parts::button(ui, words::DOWNLOAD, wide, font, Paint::Green);
    cancel(ui).or(fetch.then(|| Choice::FetchModel(take.to_owned())))
}

pub fn update(ui: &mut Ui, updates: &Updates) -> Option<Choice> {
    if let Some(version) = updates.newer() {
        let title = words::version(version);
        parts::text(ui, title, look::bold(15.0), look::TEXT);
    }
    if let Some(error) = &updates.error {
        let why = words::because(words::CANNOT_UPDATE, error);
        parts::sentence(ui, why, look::RED);
    } else {
        let now = match updates.progress() {
            Some(Progress::Downloading(part)) => words::downloading_update(words::percent(part)),
            Some(Progress::Unpacking(_)) | None => words::INSTALLING,
        };
        parts::text(ui, now, look::body(13.0), look::TEXT);
    }
    cancel(ui).map(|_| Choice::CancelUpdate)
}

fn cancel(ui: &mut Ui) -> Option<Choice> {
    let wide = vec2(ui.available_width(), 30.0);
    parts::button(ui, words::CANCEL, wide, look::body(13.0), Paint::Plain).then_some(Choice::Back)
}

fn name(on_close: OnClose) -> Button {
    match on_close {
        OnClose::Ask => words::ASK_EVERY_TIME,
        OnClose::StayInTray => words::STAY_IN_TRAY,
        OnClose::Quit => words::QUIT,
    }
}

fn processor_name(processor: Option<Processor>, recommended: Option<Processor>) -> Button {
    let Some(known) = processor else {
        return words::AUTOMATIC;
    };
    let name = list::processor(known);
    if processor == recommended {
        words::recommended(name)
    } else {
        name
    }
}

/// How long each of them took, as far as it came to an end.
fn measured(speed: &Speed) -> Option<Data> {
    let each = [
        (Processor::Gpu, speed.gpu_seconds),
        (Processor::Cpu, speed.cpu_seconds),
    ];
    let each: Vec<String> = each
        .into_iter()
        .filter_map(|(processor, seconds)| {
            let seconds = format!("{:.1}", seconds?);
            Some(words::seconds(list::processor(processor), seconds).to_string())
        })
        .collect();
    (!each.is_empty()).then(|| Data::new(each.join("\u{3000}")))
}

fn setting(ui: &mut Ui, label: Label, content: impl FnOnce(&mut Ui)) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = CLOSE;
        parts::text(ui, label, look::body(12.0), look::QUIET_TEXT);
        content(ui);
    });
}

fn small(ui: &mut Ui, label: Button) -> bool {
    parts::button(ui, label, SMALL, look::body(12.0), Paint::Plain)
}

fn two_buttons(ui: &mut Ui, text: impl FnOnce(&mut Ui, f32), buttons: impl FnOnce(&mut Ui)) {
    parts::row(ui, SMALL.y, |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let edge = ui.max_rect().right() - 2.0 * SMALL.x - 6.0;
        text(ui, edge - 10.0 - ui.cursor().left());
        ui.add_space(edge - ui.cursor().left());
        buttons(ui);
    });
}

/// The first usable keys that were pressed together, or Esc.
fn pressed(ui: &Ui) -> Option<Choice> {
    ui.input(|input| {
        input.events.iter().find_map(|event| {
            let egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = event
            else {
                return None;
            };
            if *key == Key::Escape {
                return Some(Choice::CancelShortcut);
            }
            shortcut(*key, *modifiers).map(|keys| Choice::SetShortcut(Some(keys)))
        })
    })
}

fn shortcut(key: Key, held: Modifiers) -> Option<Shortcut> {
    let mut text = String::new();
    for (held, name) in [
        (held.ctrl, "Ctrl+"),
        (held.alt, "Alt+"),
        (held.shift, "Shift+"),
    ] {
        if held {
            text.push_str(name);
        }
    }
    text.push_str(key.name());
    text.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressed_keys_become_a_shortcut() {
        let held = Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::NONE
        };
        let text = |key, held| shortcut(key, held).map(|keys| keys.to_string());
        assert_eq!(text(Key::F, held).as_deref(), Some("Ctrl+Shift+F"));
        assert_eq!(text(Key::Num5, held).as_deref(), Some("Ctrl+Shift+5"));
        assert_eq!(text(Key::F9, Modifiers::NONE).as_deref(), Some("F9"));
        assert_eq!(text(Key::R, Modifiers::NONE), None);
        assert_eq!(text(Key::Space, held), None);
    }
}
