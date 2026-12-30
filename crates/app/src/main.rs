#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod choices;
mod converter;
mod list;
mod look;
mod outside;
mod pages;
mod parts;
mod places;
mod session;
mod settings;
mod space;
mod takes;
mod transcriber;
mod updates;
mod window;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use recorder_core::demo::DemoClock;
use session::Sound;

/// `--demo` records made-up tones, to try the window without a sound card.
fn main() -> eframe::Result {
    let sound = if std::env::args().any(|arg| arg == "--demo") {
        Sound::Demo(DemoClock::default())
    } else {
        Sound::Real
    };
    let bell = outside::Doorbell::new();
    if matches!(sound, Sound::Real) && !is_alone(&bell) {
        return Ok(());
    }
    if let Some(folder) = places::app_folder() {
        recorder_online::update::tidy(&folder, places::APP);
    }
    // An update changes what this would say later.
    let exe = std::env::current_exe().ok();
    let updated = Arc::new(AtomicBool::new(false));
    let restart = updated.clone();
    std::thread::spawn(converter::files);
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_icon(outside::window_icon())
            .with_inner_size(window::FIRST_SIZE)
            .with_resizable(false)
            // The app draws its own frame, so that it can shrink into a strip.
            .with_decorations(false)
            .with_transparent(true),
        ..Default::default()
    };
    let ended = eframe::run_native(
        places::APP,
        options,
        Box::new(move |context| {
            #[cfg(windows)]
            leave_frame_to_us(context);
            Ok(Box::new(window::Window::new(
                &context.egui_ctx,
                sound,
                bell,
                updated,
            )))
        }),
    );
    if restart.load(Ordering::Relaxed) {
        updates::start_new(exe);
    }
    ended
}

/// False when the app already runs, which then shows itself.
fn is_alone(bell: &outside::Doorbell) -> bool {
    let tries = if std::env::args().any(|arg| arg == places::AFTER_UPDATE) {
        40
    } else {
        1
    };
    (0..tries).any(|n| {
        if n > 0 {
            std::thread::sleep(Duration::from_millis(250));
        }
        bell.is_first_instance()
    })
}

/// Windows would draw a shadow, a line, and corners around the full rectangle, outside the
/// round corners of the app.
#[cfg(windows)]
fn leave_frame_to_us(context: &eframe::CreationContext<'_>) {
    use winit::platform::windows::{CornerPreference, WindowExtWindows};
    if let Some(window) = context.winit_window() {
        window.set_undecorated_shadow(false);
        window.set_corner_preference(CornerPreference::DoNotRound);
    }
}
