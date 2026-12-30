//! What the app remembers from one start to the next.

use std::path::{Path, PathBuf};

use recorder_capture::{App, MicChoice, MicId, PcChoice};
use recorder_core::file::Format;
use recorder_core::speed::Processor;
use recorder_system::Shortcut;
use serde::{Deserialize, Serialize};

/// Anything a file does not name keeps its first value, so older files stay readable.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    mic: Option<String>,
    /// The only app to record, or none for everything the PC plays.
    app: Option<SavedApp>,
    folder: Option<PathBuf>,
    shortcut: Option<String>,
    pub on_close: OnClose,
    format: String,
    /// Both tracks in one more file.
    pub mix: bool,
    /// What makes transcripts. Without one, whatever is faster.
    processor: Option<String>,
    pub check_for_updates: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct SavedApp {
    exe: String,
    name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OnClose {
    Ask,
    StayInTray,
    Quit,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mic: None,
            app: None,
            folder: None,
            shortcut: Some("Ctrl+Alt+R".into()),
            on_close: OnClose::Ask,
            format: Format::Wav.extension().into(),
            mix: false,
            processor: None,
            check_for_updates: true,
        }
    }
}

impl Settings {
    /// A file that cannot be read counts as none.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Writes beside the old file first, so that a crash leaves one of the two whole.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let new = path.with_extension("new");
        std::fs::write(&new, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(new, path)
    }

    pub fn mic(&self) -> MicChoice {
        self.mic.as_deref().map_or(MicChoice::SystemDefault, |id| {
            MicChoice::Device(MicId::new(id))
        })
    }

    pub fn set_mic(&mut self, mic: &MicChoice) {
        self.mic = match mic {
            MicChoice::SystemDefault => None,
            MicChoice::Device(id) => Some(id.as_str().to_owned()),
        };
    }

    pub fn pc(&self) -> PcChoice {
        self.app.clone().map_or(PcChoice::Everything, |app| {
            PcChoice::App(App {
                exe: app.exe,
                name: app.name,
            })
        })
    }

    pub fn set_pc(&mut self, pc: &PcChoice) {
        self.app = match pc {
            PcChoice::Everything => None,
            PcChoice::App(app) => Some(SavedApp {
                exe: app.exe.clone(),
                name: app.name.clone(),
            }),
        };
    }

    pub fn folder(&self) -> PathBuf {
        self.folder
            .clone()
            .unwrap_or_else(crate::places::first_folder)
    }

    pub fn set_folder(&mut self, folder: PathBuf) {
        self.folder = Some(folder);
    }

    pub fn format(&self) -> Format {
        let known = |format: &Format| format.extension() == self.format;
        Format::ALL.into_iter().find(known).unwrap_or(Format::Wav)
    }

    pub fn set_format(&mut self, format: Format) {
        self.format = format.extension().into();
    }

    pub fn processor(&self) -> Option<Processor> {
        Processor::from_id(self.processor.as_deref()?)
    }

    pub fn set_processor(&mut self, processor: Option<Processor>) {
        self.processor = processor.map(|processor| processor.id().into());
    }

    pub fn shortcut(&self) -> Option<Shortcut> {
        self.shortcut.as_deref()?.parse().ok()
    }

    pub fn set_shortcut(&mut self, shortcut: Option<Shortcut>) {
        self.shortcut = shortcut.map(|shortcut| shortcut.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_come_back_as_they_were_left() {
        let folder = std::env::temp_dir().join(format!("recorder-set-{}", std::process::id()));
        let path = folder.join("deeper").join("settings.json");
        assert_eq!(Settings::load(&path), Settings::default());

        let mut settings = Settings::default();
        settings.set_mic(&MicChoice::Device(MicId::new("{0.0.1}.{あ}")));
        settings.set_pc(&PcChoice::App(App {
            exe: "zoom.exe".into(),
            name: "Zoom Meetings".into(),
        }));
        settings.set_folder(r"D:\録音".into());
        settings.set_shortcut(None);
        settings.on_close = OnClose::StayInTray;
        settings.set_format(Format::Flac);
        settings.mix = true;
        settings.set_processor(Some(Processor::Gpu));
        settings.save(&path).unwrap();
        settings.save(&path).unwrap();
        let loaded = Settings::load(&path);
        assert_eq!(loaded, settings);
        assert_eq!(loaded.shortcut(), None);
        assert_eq!(loaded.format(), Format::Flac);
        assert_eq!(loaded.processor(), Some(Processor::Gpu));

        std::fs::write(&path, r#"{"on_close": "quit"}"#).unwrap();
        let older = Settings::load(&path);
        assert_eq!(older.on_close, OnClose::Quit);
        assert_eq!(older.shortcut(), Settings::default().shortcut());
        assert!(older.shortcut().is_some());
        assert_eq!(older.format(), Format::Wav);
        assert_eq!(older.processor(), None);

        std::fs::write(&path, "{ half a fi").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
    }
}
