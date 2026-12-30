//! Drives the same recorder as the app, for scripts and for checking a build.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use recorder_capture::{App, MicChoice, PcChoice};
use recorder_core::check::check;
use recorder_core::convert::{Wanted, Watcher, convert};
use recorder_core::demo::DemoClock;
use recorder_core::file::Format;
use recorder_core::play::Playback;
use recorder_core::player::{OpenReader, Player};
use recorder_core::recorder::{Health, Recording};
use recorder_core::saved::Saved;

const USAGE: &str = "usage:
  recorder-cli mics                               list the microphones
  recorder-cli apps                               list the apps that can be recorded alone
  recorder-cli record <seconds> <folder> [number of the microphone]
  recorder-cli record-app <seconds> <folder> <name of the exe>
  recorder-cli demo <seconds> <folder>            record made-up tones
  recorder-cli check <folder>                     read every file of a take
  recorder-cli convert <flac|mp3|wav> <folder>    convert a take and add the mix
  recorder-cli play <folder>                      play a take";

type Outcome = Result<(), Box<dyn std::error::Error>>;

enum Command {
    Mics,
    Record {
        length: Duration,
        dir: PathBuf,
        mic: Option<usize>,
        pc: PcChoice,
    },
    Apps,
    Demo {
        length: Duration,
        dir: PathBuf,
    },
    Check(PathBuf),
    Convert(Format, PathBuf),
    Play(PathBuf),
}

fn parse(args: &[String]) -> Option<Command> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let seconds = |text: &str| text.parse().ok().map(Duration::from_secs);
    Some(match args.as_slice() {
        ["mics"] => Command::Mics,
        ["apps"] => Command::Apps,
        ["record", length, dir] => Command::Record {
            length: seconds(length)?,
            dir: dir.into(),
            mic: None,
            pc: PcChoice::Everything,
        },
        ["record-app", length, dir, exe] => Command::Record {
            length: seconds(length)?,
            dir: dir.into(),
            mic: None,
            pc: PcChoice::App(App {
                exe: (*exe).into(),
                name: (*exe).into(),
            }),
        },
        ["record", length, dir, mic] => Command::Record {
            length: seconds(length)?,
            dir: dir.into(),
            mic: Some(mic.parse().ok()?),
            pc: PcChoice::Everything,
        },
        ["demo", length, dir] => Command::Demo {
            length: seconds(length)?,
            dir: dir.into(),
        },
        ["check", dir] => Command::Check(dir.into()),
        ["convert", format, dir] => Command::Convert(
            Format::ALL.into_iter().find(|f| f.extension() == *format)?,
            dir.into(),
        ),
        ["play", dir] => Command::Play(dir.into()),
        _ => return None,
    })
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = parse(&args) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match run(command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command) -> Outcome {
    match command {
        Command::Mics => {
            for (n, mic) in recorder_capture::mics()?.iter().enumerate() {
                println!("{} {}", n + 1, mic.name);
            }
            Ok(())
        }
        Command::Apps => {
            for app in recorder_capture::apps()? {
                println!("{}  {}", app.exe, app.name);
            }
            Ok(())
        }
        Command::Record {
            length,
            dir,
            mic,
            pc,
        } => record_real(length, &dir, mic, pc),
        Command::Demo { length, dir } => {
            let clock = DemoClock::default();
            let recording = Recording::start(Arc::new(clock), clock.inputs(), &dir)?;
            wait_and_stop(recording, length)
        }
        Command::Check(dir) => report(&dir),
        Command::Convert(format, dir) => {
            let watcher = Watcher {
                progress: &|_| {},
                stop: &AtomicBool::new(false),
            };
            let started = Instant::now();
            let wanted = Wanted { format, mix: true };
            convert(&dir, wanted, &recorder_capture::files(), &watcher)?;
            println!("converted in {:.1} s", started.elapsed().as_secs_f64());
            report(&dir)
        }
        Command::Play(dir) => play(&dir),
    }
}

fn record_real(length: Duration, dir: &Path, mic: Option<usize>, pc: PcChoice) -> Outcome {
    let before = recorder_capture::sound_settings()?;
    let mic = match mic {
        None => MicChoice::SystemDefault,
        Some(n) => {
            let mics = recorder_capture::mics()?;
            let mic = n.checked_sub(1).and_then(|n| mics.get(n));
            MicChoice::Device(mic.ok_or("there is no such microphone")?.id.clone())
        }
    };
    let clock = recorder_capture::clock();
    let recording = Recording::start(clock, recorder_capture::inputs(mic, pc), dir)?;
    let during = recorder_capture::sound_settings()?;
    wait_and_stop(recording, length)?;
    if before == during && before == recorder_capture::sound_settings()? {
        println!("sound settings: unchanged");
        Ok(())
    } else {
        Err("the sound settings changed during the recording".into())
    }
}

fn wait_and_stop(recording: Recording, length: Duration) -> Outcome {
    let dir = recording.dir().to_owned();
    while recording.elapsed() < length && recording.is_writing() {
        std::thread::sleep(Duration::from_millis(500));
        for track in recording.status() {
            if let Health::Reconnecting(why) = track.health {
                println!("{:?}: reconnecting ({why})", track.track);
            }
        }
    }
    recording.stop()?;
    report(&dir)
}

fn play(dir: &Path) -> Outcome {
    let take = Saved::read(dir)?.ok_or("no recording in this folder")?;
    let files = recorder_capture::files();
    let open: OpenReader = Box::new(move || Ok(Box::new(Playback::open(&take, &files)?)));
    let player = Player::start(open, recorder_capture::speaker());
    loop {
        std::thread::sleep(Duration::from_millis(500));
        if let Some(end) = player.end() {
            return Ok(end?);
        }
        println!("{:.1} s", player.position().duration().as_secs_f64());
    }
}

fn report(dir: &Path) -> Outcome {
    let files = check(dir, &recorder_capture::files())?;
    for file in &files {
        println!(
            "{}  {:.3} s  {} ch  peak {:.1} dB",
            file.path.display(),
            file.length.duration().as_secs_f64(),
            file.channels,
            file.peak_db
        );
    }
    if files.is_empty() {
        return Err("no recording in this folder".into());
    }
    Ok(())
}
