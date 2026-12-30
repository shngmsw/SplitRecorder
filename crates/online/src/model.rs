//! The speech recognition model, which is far too large to come with the app.

use std::path::Path;

use crate::Watcher;
use crate::fetch::{Download, FetchError, fetch};

/// Name of the folder the files are kept in. A new model gets a new name.
pub const FOLDER: &str = "cohere-transcribe-2-nano-q8";
/// The commit stands in the address, so nobody can put another file there.
const WRITER: &str = "https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf/resolve/e964315c3683c5c767418452ccce0819f455ac11/cohere-transcribe-2.0-nano-Q8_0.gguf";
const WRITER_BYTES: u64 = 527_797_280;
const DETECTOR: &str =
    "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx";
const DETECTOR_BYTES: u64 = 643_854;

pub struct Model {
    /// Turns speech into text, on the CPU and on the GPU alike.
    writer: Download,
    /// Finds out where someone speaks.
    detector: Download,
}

impl Model {
    pub fn new() -> Self {
        Self {
            writer: Download {
                url: WRITER.into(),
                bytes: WRITER_BYTES,
                sha256: "2afb16bce03e75f2c25aefc3dbc0eaba8734a98a6ddb3bba50147d6b6fcbcd89".into(),
            },
            detector: Download {
                url: DETECTOR.into(),
                bytes: DETECTOR_BYTES,
                sha256: "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6".into(),
            },
        }
    }

    pub fn megabytes(&self) -> u64 {
        (self.writer.bytes + self.detector.bytes).div_ceil(1_000_000)
    }

    /// The folder appears under its name only when everything is in it.
    pub fn is_ready(folder: &Path) -> bool {
        folder.is_dir()
    }

    pub fn install(&self, folder: &Path, watcher: &Watcher<'_>) -> Result<(), FetchError> {
        let new = folder.with_extension("new");
        std::fs::create_dir_all(&new)?;
        // A small file first would make the progress jump back.
        let silent = Watcher {
            progress: &|_| {},
            stop: watcher.stop,
        };
        fetch(&self.detector, &new.join("silero_vad.onnx"), &silent)?;
        fetch(&self.writer, &new.join("model.gguf"), watcher)?;
        std::fs::rename(&new, folder)?;
        Ok(())
    }
}

impl Default for Model {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use sha2::{Digest, Sha256};

    use super::*;
    use crate::fetch::{hex, server::Server};

    #[test]
    fn the_model_is_there_only_when_all_of_it_is() {
        let server = Server::start();
        let known = |path: &str, content: &[u8]| {
            server.put(path, content);
            Download {
                url: format!("{}{path}", server.address),
                bytes: content.len() as u64,
                sha256: hex(&Sha256::digest(content)),
            }
        };
        let model = Model {
            writer: known("/writer", &[7; 5000]),
            detector: known("/detector", b"detector"),
        };
        let dir = std::env::temp_dir().join(format!("recorder-model-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let folder = dir.join(FOLDER);

        let stop = AtomicBool::new(false);
        let watcher = Watcher {
            progress: &|_| stop.store(true, Ordering::Relaxed),
            stop: &stop,
        };
        assert!(model.install(&folder, &watcher).is_err());
        assert!(!Model::is_ready(&folder));

        let watcher = Watcher {
            progress: &|_| {},
            stop: &AtomicBool::new(false),
        };
        model.install(&folder, &watcher).unwrap();
        assert!(Model::is_ready(&folder));
        let mut names: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, ["model.gguf", "silero_vad.onnx"]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
