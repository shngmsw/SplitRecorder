//! The two models: one finds out where someone speaks, the other writes it down.

use std::path::Path;
use std::time::Duration;

use recorder_core::Track;
use recorder_core::speech::SPEECH_RATE;
use recorder_core::speed::Processor;
use recorder_core::transcript::Line;
use recorder_words as words;
use sherpa_onnx::{SileroVadModelConfig, VadModelConfig, VoiceActivityDetector};
use transcribe_cpp::{
    Backend, BackendMask, Device, DeviceType, Error, Model, ModelOptions, RunOptions, Session,
    SessionOptions, TimestampKind,
};

use crate::Outcome;
use crate::pieces::Piece;
use crate::sentences::{Word, sentences};

/// The detector looks at this many samples at a time.
pub const WINDOW: usize = 512;
/// The detector looks harder for a pause when someone speaks longer than this.
const LONG_SPEECH: f32 = 15.0;
/// Music may never pause, and the memory the model needs grows with the length.
const LONGEST: usize = 30 * SPEECH_RATE as usize;

pub struct Engine {
    session: Session,
}

/// The names of the GPUs that can do the work, the best one first.
pub fn gpus() -> Outcome<Vec<String>> {
    let found = start(Processor::Gpu).map(|()| found_gpus());
    // A PC without a driver is not an error.
    let found = found.unwrap_or_default();
    Ok(found.into_iter().map(|gpu| gpu.description).collect())
}

/// Only what this processor needs is loaded, so a broken graphics driver cannot hurt the CPU.
fn start(processor: Processor) -> transcribe_cpp::Result<()> {
    transcribe_cpp::disable_logging();
    let mask = BackendMask::for_backend(backend(processor));
    transcribe_cpp::init_backends_with(None::<&Path>, mask)
}

fn backend(processor: Processor) -> Backend {
    match processor {
        Processor::Cpu => Backend::Cpu,
        Processor::Gpu => Backend::Vulkan,
    }
}

/// A graphics card comes before what is part of the CPU, and more memory before less.
fn found_gpus() -> Vec<Device> {
    let is_card = |gpu: &Device| gpu.device_type == DeviceType::Gpu;
    let is_gpu = |gpu: &Device| is_card(gpu) || gpu.device_type == DeviceType::Igpu;
    let mut found: Vec<_> = transcribe_cpp::devices()
        .into_iter()
        .filter(is_gpu)
        .collect();
    found.sort_by_key(|gpu| std::cmp::Reverse((is_card(gpu), gpu.memory_total)));
    found
}

impl Engine {
    pub fn load(folder: &Path, processor: Processor) -> Outcome<Self> {
        start(processor)?;
        let device = match processor {
            Processor::Cpu => None,
            Processor::Gpu => Some(found_gpus().into_iter().next().ok_or("no GPU")?),
        };
        let options = ModelOptions {
            backend: backend(processor),
            device,
            ..ModelOptions::default()
        };
        // Meetings go on while this works, so half of the PC is left alone.
        let cores = std::thread::available_parallelism().map_or(2, usize::from);
        let threads = (cores / 2).clamp(1, 8) as i32;
        let model = Model::load_with(folder.join("model.gguf"), &options);
        let session = model.and_then(|model| {
            model.session_with(&SessionOptions {
                n_threads: threads,
                ..SessionOptions::default()
            })
        });
        let session =
            session.map_err(|error| words::because(words::CANNOT_LOAD_MODEL, error).to_string())?;
        Ok(Self { session })
    }

    /// One line for each sentence, at the moment its first word was said.
    pub fn write_down(&mut self, piece: &Piece, track: Track) -> Outcome<Vec<Line>> {
        let rate = f64::from(SPEECH_RATE);
        let options = RunOptions {
            language: Some("ja".into()),
            timestamps: TimestampKind::Word,
            ..RunOptions::default()
        };
        let mut lines = Vec::new();
        for (n, samples) in piece.samples.chunks(LONGEST).enumerate() {
            let heard = match self.session.run(samples, &options) {
                Ok(heard) => heard,
                // What came before it went wrong is still what was said.
                Err(
                    Error::OutputTruncated { partial, .. }
                    | Error::OutputRepetition { partial, .. },
                ) => partial.map(|partial| *partial).unwrap_or_default(),
                Err(error) => return Err(error.into()),
            };
            let heard_words: Vec<Word<'_>> = heard
                .words
                .iter()
                .map(|word| Word {
                    at: word.t0_ms as f64 / 1000.0,
                    text: &word.text,
                })
                .collect();
            let start = (piece.start as f64 + (n * LONGEST) as f64) / rate;
            let length = samples.len() as f64 / rate;
            lines.extend(
                sentences(&heard.text, &heard_words, length)
                    .into_iter()
                    .map(|(at, text)| Line {
                        at: Duration::from_secs_f64(start + at),
                        track,
                        text,
                    }),
            );
        }
        Ok(lines)
    }
}

/// Tells speech from everything else, one track at a time.
pub fn ears(folder: &Path) -> Outcome<VoiceActivityDetector> {
    let model = folder.join("silero_vad.onnx");
    let config = VadModelConfig {
        silero_vad: SileroVadModelConfig {
            model: Some(model.to_string_lossy().into_owned()),
            threshold: 0.5,
            min_silence_duration: 0.5,
            min_speech_duration: 0.25,
            window_size: WINDOW as i32,
            max_speech_duration: LONG_SPEECH,
        },
        sample_rate: SPEECH_RATE as i32,
        num_threads: 1,
        ..VadModelConfig::default()
    };
    let room = LONG_SPEECH * 2.0;
    Ok(VoiceActivityDetector::create(&config, room).ok_or(words::CANNOT_LOAD_MODEL)?)
}
