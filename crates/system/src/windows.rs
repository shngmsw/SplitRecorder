use recorder_words::{self as words, Words};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::{Event, OnEvent, Picture, Shortcut, Taken, TrayLook};

#[path = "calls.rs"]
mod calls;

pub use calls::KeepAwake;

/// Lives on the thread of the window, whose message loop both parts need.
pub struct Desktop {
    keys: Option<GlobalHotKeyManager>,
    shortcut: Option<HotKey>,
    look: TrayLook,
    tray: Option<Tray>,
    recording: bool,
}

struct Tray {
    icon: TrayIcon,
    toggle: MenuItem,
}

const TOGGLE: &str = "toggle";
const SHOW: &str = "show";
const FOLDER: &str = "folder";
const QUIT: &str = "quit";

impl Desktop {
    pub fn new(on_event: OnEvent, look: TrayLook) -> Self {
        let pressed = on_event.clone();
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.state() == HotKeyState::Pressed {
                pressed(Event::ToggleRecording);
            }
        }));
        let chosen = on_event.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            let event = match event.id().0.as_str() {
                TOGGLE => Event::ToggleRecording,
                SHOW => Event::Show,
                FOLDER => Event::OpenFolder,
                QUIT => Event::Quit,
                _ => return,
            };
            chosen(event);
        })));
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                on_event(Event::Show);
            }
        }));
        Self {
            keys: GlobalHotKeyManager::new().ok(),
            shortcut: None,
            look,
            tray: None,
            recording: false,
        }
    }

    /// Replaces the shortcut. On failure there is none.
    pub fn set_shortcut(&mut self, shortcut: Option<Shortcut>) -> Result<(), Taken> {
        let keys = self.keys.as_ref().ok_or(Taken)?;
        if let Some(old) = self.shortcut.take() {
            keys.unregister(old).ok();
        }
        if let Some(shortcut) = shortcut {
            let key: HotKey = shortcut.to_string().parse().map_err(|_| Taken)?;
            keys.register(key).map_err(|_| Taken)?;
            self.shortcut = Some(key);
        }
        Ok(())
    }

    pub fn set_tray(&mut self, shown: bool) {
        if shown != self.tray.is_some() {
            self.tray = if shown { self.make_tray() } else { None };
            self.show_state();
        }
    }

    /// False also when Windows did not take the icon.
    pub fn has_tray(&self) -> bool {
        self.tray.is_some()
    }

    pub fn set_recording(&mut self, recording: bool) {
        if recording != self.recording {
            self.recording = recording;
            self.show_state();
        }
    }

    fn make_tray(&self) -> Option<Tray> {
        let toggle = MenuItem::with_id(TOGGLE, words::START.text(), true, None);
        let menu = Menu::with_items(&[
            &toggle,
            &MenuItem::with_id(SHOW, words::SHOW_WINDOW.text(), true, None),
            &MenuItem::with_id(FOLDER, words::OPEN_SAVE_FOLDER.text(), true, None),
            &PredefinedMenuItem::separator(),
            &MenuItem::with_id(QUIT, words::QUIT.text(), true, None),
        ])
        .ok()?;
        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip(&self.look.name)
            .with_icon(icon(&self.look.idle)?)
            .build()
            .ok()?;
        Some(Tray { icon, toggle })
    }

    fn show_state(&self) {
        let Some(tray) = &self.tray else {
            return;
        };
        let (picture, item, state) = if self.recording {
            let state = format!("（{}）", words::RECORDING);
            (&self.look.recording, words::STOP, state)
        } else {
            (&self.look.idle, words::START, String::new())
        };
        tray.icon.set_icon(icon(picture)).ok();
        let tip = format!("{}{state}", self.look.name);
        tray.icon.set_tooltip(Some(tip)).ok();
        tray.toggle.set_text(item.text());
    }
}

fn icon(picture: &Picture) -> Option<Icon> {
    Icon::from_rgba(picture.rgba.clone(), picture.side, picture.side).ok()
}

pub fn is_first_instance(name: &str, on_event: &OnEvent) -> bool {
    let on_event = on_event.clone();
    calls::claim_name(name, move || on_event(Event::Show))
}

pub fn choose_folder(start: &Path) -> Option<PathBuf> {
    rfd::FileDialog::new().set_directory(start).pick_folder()
}

pub fn keep_in_background(command: &mut Command) {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;
    command.creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS);
}
