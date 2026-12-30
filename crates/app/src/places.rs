//! Where takes, the settings, and the fonts live on this PC.

use std::path::{Path, PathBuf};

pub const APP: &str = env!("CARGO_BIN_NAME");

/// Where new versions come from.
pub const REPOSITORY: &str = concat!("https://github.com/shngmsw/", env!("CARGO_BIN_NAME"));

/// Tells a start right after an update to wait until the old app has ended.
pub const AFTER_UPDATE: &str = "--after-update";

/// How the folder of a new take is called. The list turns it back into a date.
pub const TAKE_NAME: &str = "%Y-%m-%d_%H-%M-%S";

pub fn new_take(folder: &Path) -> PathBuf {
    folder.join(chrono::Local::now().format(TAKE_NAME).to_string())
}

/// Where takes go until the user chooses a folder.
pub fn first_folder() -> PathBuf {
    dirs::audio_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_default()
        .join(APP)
}

pub fn settings() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_default()
        .join(APP)
        .join("settings.json")
}

/// The model for transcripts, which is not a setting and too large to move between PCs.
pub fn model() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_default()
        .join(APP)
        .join(recorder_online::model::FOLDER)
}

pub fn app_folder() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.to_owned())
}

/// In a folder of its own beside the app, or right beside it after `cargo build`.
pub fn transcriber() -> Option<PathBuf> {
    let app = app_folder()?;
    let name = format!("transcribe{}", std::env::consts::EXE_SUFFIX);
    [app.join("transcribe").join(&name), app.join(&name)]
        .into_iter()
        .find(|program| program.is_file())
}

/// A font of Windows by its file name. `RECORDER_FONTS` names another folder, for trying the
/// window where Windows is not.
pub fn font(file: &str) -> Option<Vec<u8>> {
    let folder = std::env::var_os("RECORDER_FONTS").or_else(|| {
        Some(
            PathBuf::from(std::env::var_os("WINDIR")?)
                .join("Fonts")
                .into(),
        )
    })?;
    std::fs::read(PathBuf::from(folder).join(file)).ok()
}

/// Explorer shows another folder when the one it is given does not exist, so it is made.
pub fn open(folder: &Path) {
    std::fs::create_dir_all(folder).ok();
    let program = if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program).arg(folder).spawn().ok();
}
