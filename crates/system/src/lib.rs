//! What the app asks of the PC apart from sound: the notification area, a shortcut key that
//! works in every app, staying awake, free space, and choosing a folder.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

mod shortcut;
#[cfg(not(windows))]
#[path = "unsupported.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;

pub use shortcut::{Key, Shortcut};
pub use system::Desktop;

/// Something the user did outside the window. These arrive on any thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    ToggleRecording,
    Show,
    OpenFolder,
    Quit,
}

pub type OnEvent = Arc<dyn Fn(Event) + Send + Sync>;

/// Square, 4 bytes per pixel.
#[derive(Clone)]
pub struct Picture {
    pub side: u32,
    pub rgba: Vec<u8>,
}

pub struct TrayLook {
    pub name: String,
    pub idle: Picture,
    pub recording: Picture,
}

/// Another app already has the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Taken;

/// The PC does not go to sleep by itself while this exists. Drop it on the thread that made it.
pub struct KeepAwake(system::KeepAwake);

impl KeepAwake {
    pub fn new() -> Self {
        Self(system::KeepAwake::new())
    }

    pub fn is_granted(&self) -> bool {
        self.0.is_granted()
    }
}

impl Default for KeepAwake {
    fn default() -> Self {
        Self::new()
    }
}

/// False when the app already runs. The app that runs gets [`Event::Show`] instead.
pub fn is_first_instance(name: &str, on_event: &OnEvent) -> bool {
    system::is_first_instance(name, on_event)
}

/// Waits for the user, so call it on a thread of its own.
pub fn choose_folder(start: &Path) -> Option<PathBuf> {
    system::choose_folder(start)
}

/// For a folder that does not exist yet this is the space where it would be made.
pub fn free_bytes(folder: &Path) -> Option<u64> {
    folder
        .ancestors()
        .find(|folder| folder.exists())
        .and_then(|folder| fs4::available_space(folder).ok())
}

/// A program that works without a window and lets everything else go first.
pub fn background(program: &Path) -> Command {
    let mut command = Command::new(program);
    system::keep_in_background(&mut command);
    command
}

/// Moves a folder to the recycle bin. Where there is none, as on a network drive, the folder
/// stays and this says why.
pub fn recycle(folder: &Path) -> Result<(), String> {
    trash::delete(folder).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_that_does_not_exist_yet_has_the_space_of_its_parent() {
        let here = std::env::temp_dir();
        let missing = here.join("no-such-folder").join("deeper");
        assert!(free_bytes(&missing).unwrap() > 0);
        assert_eq!(free_bytes(Path::new("")), None);
    }

    #[cfg(windows)]
    #[test]
    fn windows_agrees_to_stay_awake() {
        assert!(KeepAwake::new().is_granted());
        assert!(KeepAwake::new().is_granted());
    }

    #[cfg(windows)]
    #[test]
    fn a_second_start_shows_the_first_app_instead() {
        let (sender, events) = std::sync::mpsc::channel();
        let on_event: OnEvent = Arc::new(move |event| sender.send(event).unwrap());
        let name = format!("recorder-test-{}", std::process::id());
        assert!(is_first_instance(&name, &on_event));
        assert!(events.try_recv().is_err());
        assert!(!is_first_instance(&name, &on_event));
        let wait = std::time::Duration::from_secs(5);
        assert_eq!(events.recv_timeout(wait), Ok(Event::Show));
    }

    #[cfg(windows)]
    #[test]
    fn a_shortcut_another_app_has_is_reported() {
        let look = || TrayLook {
            name: "test".into(),
            idle: Picture {
                side: 1,
                rgba: vec![0; 4],
            },
            recording: Picture {
                side: 1,
                rgba: vec![0; 4],
            },
        };
        let on_event: OnEvent = Arc::new(|_| {});
        let (mut first, mut second) = (
            Desktop::new(on_event.clone(), look()),
            Desktop::new(on_event, look()),
        );
        let keys: Option<Shortcut> = "Ctrl+Alt+Shift+F8".parse().ok();
        assert!(keys.is_some());
        assert_eq!(first.set_shortcut(keys), Ok(()));
        assert_eq!(second.set_shortcut(keys), Err(Taken));
        assert_eq!(first.set_shortcut(None), Ok(()));
        assert_eq!(second.set_shortcut(keys), Ok(()));
    }
}
