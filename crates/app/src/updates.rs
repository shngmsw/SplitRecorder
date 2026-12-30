//! Looks for a newer version, and gets it when the user says so.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use recorder_online::update::{Newer, Prepared, Source, UpdateError, Version, check, prepare};
use recorder_online::{Progress, Watcher};

use crate::places;

const CURRENT: &str = env!("CARGO_PKG_VERSION");
/// Written by `cargo xtask new-key`. While it is empty, the app never looks for updates.
const KEY: &str = include_str!("../update.pub");

#[derive(Default)]
pub struct Updates {
    checking: Option<JoinHandle<Result<Option<Newer>, UpdateError>>>,
    newer: Option<Newer>,
    getting: Option<Getting>,
    ready: Option<Prepared>,
    pub error: Option<String>,
}

struct Getting {
    progress: Arc<Mutex<Progress>>,
    stop: Arc<AtomicBool>,
    work: JoinHandle<Result<Prepared, UpdateError>>,
}

pub fn are_possible() -> bool {
    !KEY.trim().is_empty()
}

fn source() -> Source {
    Source {
        repository: places::REPOSITORY.into(),
        key: KEY.into(),
        package: format!("{}-windows-x64.zip", places::APP),
    }
}

impl Updates {
    pub fn check(&mut self) {
        if are_possible() && self.checking.is_none() {
            self.checking = Some(std::thread::spawn(|| check(&source(), CURRENT)));
        }
    }

    pub fn newer(&self) -> Option<&Version> {
        self.newer.as_ref().map(|newer| &newer.version)
    }

    pub fn start(&mut self) {
        self.error = None;
        let (Some(newer), Some(app)) = (self.newer.clone(), places::app_folder()) else {
            return;
        };
        let progress = Arc::new(Mutex::new(Progress::Downloading(0.0)));
        let stop = Arc::new(AtomicBool::new(false));
        let (theirs, ends) = (progress.clone(), stop.clone());
        self.getting = Some(Getting {
            progress,
            stop,
            work: std::thread::spawn(move || {
                let watcher = Watcher {
                    progress: &|now| {
                        if let Ok(mut progress) = theirs.lock() {
                            *progress = now;
                        }
                    },
                    stop: &ends,
                };
                prepare(&newer, &app, places::APP, &watcher)
            }),
        });
    }

    /// What was fetched so far stays for the next time.
    pub fn cancel(&mut self) {
        self.error = None;
        self.ready = None;
        if let Some(getting) = self.getting.take() {
            getting.stop.store(true, Ordering::Relaxed);
        }
    }

    pub fn progress(&self) -> Option<Progress> {
        let getting = self.getting.as_ref()?;
        getting.progress.lock().ok().map(|progress| *progress)
    }

    pub fn poll(&mut self) {
        if let Some(checking) = self.checking.take_if(|work| work.is_finished())
            // Without a connection there is nothing to tell. The next start looks again.
            && let Ok(Ok(newer)) = checking.join()
        {
            self.newer = newer;
        }
        if let Some(getting) = self.getting.take_if(|getting| getting.work.is_finished())
            && let Ok(result) = getting.work.join()
        {
            match result {
                Ok(ready) => self.ready = Some(ready),
                Err(error) => self.error = Some(error.to_string()),
            }
        }
    }

    pub fn is_ready(&self) -> bool {
        self.ready.is_some()
    }

    /// True when the next start is the new version.
    pub fn install(&mut self) -> bool {
        let Some(ready) = self.ready.take() else {
            return false;
        };
        match ready.install() {
            Ok(()) => true,
            Err(error) => {
                self.error = Some(error.to_string());
                false
            }
        }
    }
}

/// Starts the app that is now in the place of this one.
pub fn start_new(exe: Option<PathBuf>) {
    if let Some(exe) = exe {
        std::process::Command::new(exe)
            .arg(places::AFTER_UPDATE)
            .spawn()
            .ok();
    }
}

#[cfg(test)]
mod tests {
    use recorder_online::update::signed_by;

    use super::*;

    /// Signed with a key that was thrown away.
    const TEXT: &str = "version 0.2.0\n\
        bytes 13730599\n\
        sha256 b132ebc8be0b30b5be51cec5bcc29e2d4e6fa088fa337d8315fd87093b2ef90f\n";
    const SIGNATURE: &str = "untrusted comment: signature from rsign secret key\n\
        RUQyf5LkefaSWCoy4uZZ8ZQb93hxcOLIi+hjr884VqQLL2ZMPgYOYTCkizY1N4MrMM+LPNk0ewJmZCq5Zc4rwq3E0zj3NM0m5gM=\n\
        trusted comment: timestamp:1798597874\n\
        +VcBg7znW6VxPV9ZIVraZxKnaS1mgSDecYj7MCmsiWayAzxouQtmn497kvWXuxknurMIBtr/A6lu/iC4v63nCA==\n";
    const ITS_KEY: &str = "untrusted comment: minisign public key: 5892F679E4927F32\n\
        RWQyf5LkefaSWEHcY0NS6xfIdoSMGdJYajPUGoeGDlIo3rV8tfmczQxN\n";

    #[test]
    fn the_app_can_read_its_key_and_refuses_what_another_key_signed() {
        assert_eq!(signed_by(ITS_KEY, TEXT, SIGNATURE), Some(true));
        assert!(are_possible());
        assert_eq!(signed_by(KEY, TEXT, SIGNATURE), Some(false));
    }

    #[test]
    fn this_version_can_be_compared_with_a_newer_one() {
        assert!(Version::parse(CURRENT).unwrap() < Version::new(999, 0, 0));
    }
}
