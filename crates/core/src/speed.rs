//! Whether the CPU or the GPU of this PC turns speech into text faster. The program that does it
//! writes this beside the model, and the app shows it.

use std::path::Path;

const FILE_NAME: &str = "speed.txt";
/// A GPU that is only a little faster is not worth what can go wrong with it.
const CLEARLY: f64 = 1.2;
/// Both make small mistakes of their own. A broken driver makes something else entirely.
const ALIKE: f64 = 0.8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Processor {
    Cpu,
    Gpu,
}

impl Processor {
    pub const ALL: [Self; 2] = [Self::Gpu, Self::Cpu];

    pub fn id(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Gpu => "gpu",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|processor| processor.id() == id)
    }
}

/// What one processor made of the same speech.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub seconds: f64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Speed {
    pub gpu: String,
    pub cpu_seconds: Option<f64>,
    /// Nothing when the GPU failed or was given up on.
    pub gpu_seconds: Option<f64>,
    pub recommended: Processor,
}

impl Speed {
    pub fn compare(gpu: &str, on_cpu: &Run, on_gpu: Option<&Run>) -> Self {
        let is_better = on_gpu.is_some_and(|on_gpu| {
            on_gpu.seconds * CLEARLY <= on_cpu.seconds
                && likeness(&on_cpu.text, &on_gpu.text) >= ALIKE
        });
        Self {
            gpu: gpu.to_owned(),
            cpu_seconds: Some(on_cpu.seconds),
            gpu_seconds: on_gpu.map(|run| run.seconds),
            recommended: if is_better {
                Processor::Gpu
            } else {
                Processor::Cpu
            },
        }
    }

    pub fn failed(gpu: &str) -> Self {
        Self {
            gpu: gpu.to_owned(),
            cpu_seconds: None,
            gpu_seconds: None,
            recommended: Processor::Cpu,
        }
    }

    /// Nothing when it was measured by another version of the app.
    pub fn read(model: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(model.join(FILE_NAME)).ok()?;
        let value = |key: &str| {
            let mut lines = text.lines().filter_map(|line| line.split_once('='));
            lines.find(|(name, _)| *name == key).map(|(_, value)| value)
        };
        let seconds = |key: &str| value(key)?.parse().ok();
        (value("version")? == env!("CARGO_PKG_VERSION")).then_some(())?;
        Some(Self {
            gpu: value("gpu")?.to_owned(),
            cpu_seconds: seconds("cpu-seconds"),
            gpu_seconds: seconds("gpu-seconds"),
            recommended: Processor::from_id(value("recommended")?)?,
        })
    }

    pub fn save(&self, model: &Path) -> std::io::Result<()> {
        let seconds = |seconds: Option<f64>| {
            seconds.map_or_else(|| "none".into(), |seconds| format!("{seconds:.2}"))
        };
        let text = format!(
            "version={}\ngpu={}\ncpu-seconds={}\ngpu-seconds={}\nrecommended={}\n",
            env!("CARGO_PKG_VERSION"),
            self.gpu.replace(['\r', '\n'], " "),
            seconds(self.cpu_seconds),
            seconds(self.gpu_seconds),
            self.recommended.id(),
        );
        std::fs::write(model.join(FILE_NAME), text)
    }
}

/// From 0 to 1: how much of the letters stays when one text is turned into the other.
pub fn likeness(one: &str, other: &str) -> f64 {
    let letters =
        |text: &str| -> Vec<char> { text.chars().filter(|c| c.is_alphanumeric()).collect() };
    let (one, other) = (letters(one), letters(other));
    let longest = one.len().max(other.len());
    if longest == 0 {
        return 1.0;
    }
    let mut costs: Vec<usize> = (0..=other.len()).collect();
    for (n, a) in one.iter().enumerate() {
        let mut diagonal = n;
        let mut left = n + 1;
        for (cost, b) in costs.iter_mut().skip(1).zip(&other) {
            let up = *cost;
            left = (diagonal + usize::from(a != b)).min(up + 1).min(left + 1);
            diagonal = up;
            *cost = left;
        }
        if let Some(first) = costs.first_mut() {
            *first = n + 1;
        }
    }
    let changed = costs.last().copied().unwrap_or(longest);
    1.0 - changed as f64 / longest as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(seconds: f64, text: &str) -> Run {
        Run {
            seconds,
            text: text.into(),
        }
    }

    #[test]
    fn the_gpu_is_recommended_only_when_it_is_faster_and_right() {
        let cpu = run(6.0, "今日の会議を始めます。");
        let choose = |gpu: Option<Run>| Speed::compare("GPU", &cpu, gpu.as_ref()).recommended;
        assert_eq!(
            choose(Some(run(1.0, "今日の会議をはじめます。"))),
            Processor::Gpu
        );
        assert_eq!(
            choose(Some(run(5.0, "今日の会議を始めます。"))),
            Processor::Gpu
        );
        assert_eq!(
            choose(Some(run(5.1, "今日の会議を始めます。"))),
            Processor::Cpu
        );
        assert_eq!(
            choose(Some(run(1.0, "ああああああああああ"))),
            Processor::Cpu
        );
        assert_eq!(choose(Some(run(1.0, ""))), Processor::Cpu);
        assert_eq!(choose(None), Processor::Cpu);
    }

    #[test]
    fn likeness_counts_the_letters_that_have_to_change() {
        assert_eq!(likeness("", "。"), 1.0);
        assert_eq!(likeness("あいうえ", "あいうえ。"), 1.0);
        assert_eq!(likeness("あいうえ", "あいえ"), 0.75);
        assert_eq!(likeness("あい", "かきくけ"), 0.0);
    }

    #[test]
    fn a_speed_comes_back_as_it_was_written() {
        let folder = std::env::temp_dir().join(format!("recorder-speed-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(Speed::read(&folder), None);
        let measured = Speed::compare("Some GPU = 2", &run(6.0, "はい"), Some(&run(1.5, "はい")));
        for speed in [measured, Speed::failed("Other GPU")] {
            speed.save(&folder).unwrap();
            assert_eq!(Speed::read(&folder), Some(speed));
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
