//! What reaches the app from outside its window: the notification area, the shortcut key, and
//! the app being started a second time.

use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, OnceLock};

use eframe::egui::{Context, IconData};
use recorder_system::{Desktop, Event, KeepAwake, OnEvent, Picture, Shortcut, Taken, TrayLook};

use crate::places;

const TRAY: &[u8] = include_bytes!("../icon/tray.png");
const TRAY_RECORDING: &[u8] = include_bytes!("../icon/tray-recording.png");
const WINDOW: &[u8] = include_bytes!("../icon/window.png");

/// Exists before the window does, because a second start is noticed before that.
pub struct Doorbell {
    on_event: OnEvent,
    events: Receiver<Event>,
    context: Arc<OnceLock<Context>>,
}

impl Doorbell {
    pub fn new() -> Self {
        let (sender, events) = channel();
        let context = Arc::new(OnceLock::<Context>::new());
        let window = context.clone();
        Self {
            on_event: Arc::new(move |event| {
                sender.send(event).ok();
                // A hidden window looks at nothing until it is told to.
                if let Some(window) = window.get() {
                    window.request_repaint();
                }
            }),
            events,
            context,
        }
    }

    pub fn is_first_instance(&self) -> bool {
        recorder_system::is_first_instance(places::APP, &self.on_event)
    }

    pub fn install(self, context: &Context) -> Outside {
        self.context.set(context.clone()).ok();
        let look = TrayLook {
            name: places::APP.into(),
            idle: picture(TRAY),
            recording: picture(TRAY_RECORDING),
        };
        Outside {
            desktop: Desktop::new(self.on_event, look),
            events: self.events,
            awake: None,
        }
    }
}

pub struct Outside {
    desktop: Desktop,
    events: Receiver<Event>,
    awake: Option<KeepAwake>,
}

impl Outside {
    pub fn next(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }

    pub fn set_shortcut(&mut self, shortcut: Option<Shortcut>) -> Result<(), Taken> {
        self.desktop.set_shortcut(shortcut)
    }

    pub fn set_tray(&mut self, shown: bool) {
        self.desktop.set_tray(shown);
    }

    pub fn has_tray(&self) -> bool {
        self.desktop.has_tray()
    }

    pub fn set_recording(&mut self, recording: bool) {
        self.desktop.set_recording(recording);
        if recording != self.awake.is_some() {
            self.awake = recording.then(KeepAwake::new);
        }
    }
}

pub fn window_icon() -> IconData {
    eframe::icon_data::from_png_bytes(WINDOW).unwrap_or_default()
}

fn picture(png: &[u8]) -> Picture {
    let icon = eframe::icon_data::from_png_bytes(png).unwrap_or_default();
    Picture {
        side: icon.width,
        rgba: icon.rgba,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_picture_can_be_read() {
        assert_eq!(window_icon().width, 256);
        for png in [TRAY, TRAY_RECORDING] {
            let picture = picture(png);
            assert_eq!(picture.side, 32);
            assert_eq!(picture.rgba.len(), 32 * 32 * 4);
        }
    }

    #[test]
    fn what_happens_before_the_window_exists_is_not_lost() {
        let bell = Doorbell::new();
        (bell.on_event)(Event::Show);
        let outside = bell.install(&Context::default());
        assert_eq!(outside.next(), Some(Event::Show));
        assert_eq!(outside.next(), None);
    }
}
