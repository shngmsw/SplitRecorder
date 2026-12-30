//! Finds a newer version of the app, and puts it in place of this one.
//!
//! The page for downloads says in `latest.txt` which version is the newest and what its package
//! looks like. Only a text that was signed with the owner's key counts, so not even someone who
//! gets into that page can make the app install something else.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use minisign_verify::{PublicKey, Signature};
use recorder_words as words;
pub use semver::Version;

use crate::fetch::{Download, FetchError, fetch, text};
use crate::{Progress, Watcher};

pub const LATEST: &str = "latest.txt";

/// Where new versions are published, and by whom.
#[derive(Clone, Debug)]
pub struct Source {
    pub repository: String,
    /// The public key as minisign writes it. While it is empty, there are no updates.
    pub key: String,
    /// The name of the package among the downloads.
    pub package: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Newer {
    pub version: Version,
    package: Download,
}

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("{0}")]
    Fetch(#[from] FetchError),
    #[error("{}", words::NOT_SIGNED)]
    NotSigned,
    #[error("{}", words::because(words::CANNOT_UNPACK, .0))]
    Unpack(#[from] zip::result::ZipError),
    #[error("{}", words::because(words::CANNOT_REPLACE, .0))]
    Replace(#[from] std::io::Error),
}

/// What the owner signs for a version. `xtask` writes it with this too.
pub fn announcement(version: &str, bytes: u64, sha256: &str) -> String {
    format!("version {version}\nbytes {bytes}\nsha256 {sha256}\n")
}

/// Nothing when `current` is the newest.
pub fn check(source: &Source, current: &str) -> Result<Option<Newer>, UpdateError> {
    let address = format!("{}/releases/latest/download/{LATEST}", source.repository);
    let latest = text(&address)?;
    let signature = text(&format!("{address}.minisig"))?;
    if signed_by(&source.key, &latest, &signature) != Some(true) {
        return Err(UpdateError::NotSigned);
    }

    let line = |name: &str| {
        let mut lines = latest.lines().filter_map(|line| line.split_once(' '));
        lines.find(|(key, _)| *key == name).map(|(_, value)| value)
    };
    let read = || {
        let version = Version::parse(line("version")?).ok()?;
        let package = Download {
            url: format!(
                "{}/releases/download/v{version}/{}",
                source.repository, source.package
            ),
            bytes: line("bytes")?.parse().ok()?,
            sha256: line("sha256")?.to_owned(),
        };
        Some((Version::parse(current).ok()?, Newer { version, package }))
    };
    let (current, newest) = read().ok_or(UpdateError::NotSigned)?;
    Ok((newest.version > current).then_some(newest))
}

/// Nothing when the key cannot be read at all.
pub fn signed_by(key: &str, text: &str, signature: &str) -> Option<bool> {
    let key = PublicKey::decode(key).ok()?;
    let signature = Signature::decode(signature);
    Some(signature.is_ok_and(|signature| key.verify(text.as_bytes(), &signature, false).is_ok()))
}

/// A new version that is ready beside the app but not yet in its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prepared {
    app: PathBuf,
    work: PathBuf,
}

/// The folder for the new and the old files while they change places.
fn work(app: &Path, name: &str) -> PathBuf {
    app.join(format!(".{name}-update"))
}

/// `app` is the folder of the app, and `name` how it is called.
pub fn prepare(
    newer: &Newer,
    app: &Path,
    name: &str,
    watcher: &Watcher<'_>,
) -> Result<Prepared, UpdateError> {
    let work = work(app, name);
    std::fs::create_dir_all(&work)?;
    let package = work.join(format!("{}.zip", newer.version));
    fetch(&newer.package, &package, watcher)?;
    let new = work.join("new");
    if new.exists() {
        std::fs::remove_dir_all(&new)?;
    }
    unpack(&package, &new, watcher)?;
    std::fs::remove_file(package)?;
    Ok(Prepared {
        app: app.to_owned(),
        work,
    })
}

/// Everything in the package is in one folder, which is left out.
fn unpack(package: &Path, to: &Path, watcher: &Watcher<'_>) -> Result<(), UpdateError> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(package)?)?;
    let count = zip.len();
    for n in 0..count {
        if watcher.stop.load(Ordering::Relaxed) {
            return Err(FetchError::Stopped.into());
        }
        let mut file = zip.by_index(n)?;
        // Without `..` and drive letters.
        let inside = file.enclosed_name();
        let inside = inside.map(|path| path.components().skip(1).collect::<PathBuf>());
        let Some(inside) = inside.filter(|path| file.is_file() && path != Path::new("")) else {
            continue;
        };
        let target = to.join(inside);
        if let Some(folder) = target.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let mut content = Vec::new();
        file.read_to_end(&mut content)?;
        std::fs::write(target, content)?;
        (watcher.progress)(Progress::Unpacking((n + 1) as f32 / count as f32));
    }
    Ok(())
}

impl Prepared {
    /// Windows lets a program that runs change its name, but not its content. So the old files
    /// step aside and are thrown away at the next start. When one file fails, all go back.
    pub fn install(&self) -> Result<(), UpdateError> {
        let (new, old) = (self.work.join("new"), self.work.join("old"));
        if old.exists() {
            std::fs::remove_dir_all(&old)?;
        }
        let mut moved: Vec<PathBuf> = Vec::new();
        for file in files(&new)? {
            if let Err(error) = change(&file, &self.app, &new, &old) {
                put_back(&file, &self.app, &old);
                for file in moved.iter().rev() {
                    if !put_back(file, &self.app, &old) {
                        // The old version had no such file.
                        std::fs::remove_file(self.app.join(file)).ok();
                    }
                }
                return Err(error.into());
            }
            moved.push(file);
        }
        Ok(())
    }
}

fn change(file: &Path, app: &Path, new: &Path, old: &Path) -> std::io::Result<()> {
    let (now, aside) = (app.join(file), old.join(file));
    for path in [&now, &aside] {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
    }
    if now.exists() {
        std::fs::rename(&now, aside)?;
    }
    std::fs::rename(new.join(file), now)
}

/// False when there is no old file.
fn put_back(file: &Path, app: &Path, old: &Path) -> bool {
    let aside = old.join(file);
    let is_there = aside.exists();
    if is_there {
        std::fs::rename(aside, app.join(file)).ok();
    }
    is_there
}

/// Every file below `folder`, by its path from there.
fn files(folder: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    let mut folders = vec![PathBuf::new()];
    while let Some(inside) = folders.pop() {
        for entry in std::fs::read_dir(folder.join(&inside))? {
            let entry = entry?;
            let path = inside.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                folders.push(path);
            } else {
                found.push(path);
            }
        }
    }
    Ok(found)
}

/// Throws away what an update left behind. The old app may still be about to end, and then the
/// next start does it.
pub fn tidy(app: &Path, name: &str) {
    std::fs::remove_dir_all(work(app, name)).ok();
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};
    use std::sync::atomic::AtomicBool;

    use minisign::{KeyAlgorithm, KeyPair};
    use sha2::{Digest, Sha256};

    use super::*;
    use crate::fetch::{hex, server::Server};

    fn quietly(newer: &Newer, app: &App) -> Result<Prepared, UpdateError> {
        let watcher = Watcher {
            progress: &|_| {},
            stop: &AtomicBool::new(false),
        };
        prepare(newer, &app.0, "app", &watcher)
    }

    struct Owner {
        keys: KeyPair,
        server: Server,
    }

    impl Owner {
        fn new() -> Self {
            Self {
                keys: KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap(),
                server: Server::start(),
            }
        }

        fn source(&self) -> Source {
            Source {
                repository: self.server.address.clone(),
                key: self.keys.pk.to_box().unwrap().to_string(),
                package: "app.zip".into(),
            }
        }

        fn announce(&self, text: &str) {
            let signed =
                minisign::sign(None, &self.keys.sk, Cursor::new(text), None, None).unwrap();
            let path = "/releases/latest/download/latest.txt";
            self.server.put(path, text.as_bytes());
            self.server
                .put(&format!("{path}.minisig"), signed.to_string().as_bytes());
        }

        fn publish(&self, version: &str, files: &[(&str, &str)]) {
            let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
            let options = zip::write::SimpleFileOptions::default();
            for (name, content) in files {
                zip.start_file(*name, options).unwrap();
                zip.write_all(content.as_bytes()).unwrap();
            }
            let zip = zip.finish().unwrap().into_inner();
            self.server
                .put(&format!("/releases/download/v{version}/app.zip"), &zip);
            let sha256 = hex(&Sha256::digest(&zip));
            self.announce(&announcement(version, zip.len() as u64, &sha256));
        }
    }

    struct App(PathBuf);

    impl App {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("recorder-{name}-{}", std::process::id()));
            std::fs::remove_dir_all(&dir).ok();
            std::fs::create_dir_all(dir.join("transcribe")).unwrap();
            std::fs::write(dir.join("app.exe"), "old app").unwrap();
            std::fs::write(dir.join("transcribe/a.dll"), "old library").unwrap();
            std::fs::write(dir.join("mine.txt"), "mine").unwrap();
            Self(dir)
        }

        fn says(&self, file: &str) -> String {
            std::fs::read_to_string(self.0.join(file)).unwrap()
        }
    }

    impl Drop for App {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    const PACKAGE: [(&str, &str); 4] = [
        ("App/app.exe", "new app"),
        ("App/transcribe/a.dll", "new library"),
        ("App/transcribe/b.dll", "another library"),
        ("App/../../outside.txt", "nobody wants this"),
    ];

    #[test]
    fn a_newer_version_takes_the_place_of_the_old_one() {
        let (owner, app) = (Owner::new(), App::new("update"));
        owner.publish("0.2.0", &PACKAGE);
        let newer = check(&owner.source(), "0.1.9").unwrap().unwrap();
        assert_eq!(newer.version, Version::new(0, 2, 0));
        let ready = quietly(&newer, &app).unwrap();
        // Nothing changes before the user's take has ended and the app installs it.
        assert_eq!(app.says("app.exe"), "old app");
        ready.install().unwrap();
        assert_eq!(app.says("app.exe"), "new app");
        assert_eq!(app.says("transcribe/a.dll"), "new library");
        assert_eq!(app.says("transcribe/b.dll"), "another library");
        assert_eq!(app.says("mine.txt"), "mine");
        assert!(!app.0.join("../outside.txt").exists());
        tidy(&app.0, "app");
        assert_eq!(std::fs::read_dir(&app.0).unwrap().count(), 3);
    }

    #[test]
    fn the_same_or_an_older_version_is_no_update() {
        let owner = Owner::new();
        owner.publish("0.2.0", &PACKAGE);
        assert_eq!(check(&owner.source(), "0.2.0").unwrap(), None);
        assert_eq!(check(&owner.source(), "0.10.0").unwrap(), None);
    }

    #[test]
    fn only_what_the_owner_signed_is_installed() {
        let (owner, stranger, app) = (Owner::new(), Owner::new(), App::new("signed"));
        stranger.publish("0.3.0", &PACKAGE);
        let mut source = stranger.source();
        source.key = owner.source().key;
        let refused = check(&source, "0.1.0");
        assert!(matches!(refused, Err(UpdateError::NotSigned)));
        source.key = String::new();
        assert!(check(&source, "0.1.0").is_err());

        // The text is the owner's, but the package was exchanged afterwards.
        owner.publish("0.3.0", &PACKAGE);
        let newer = check(&owner.source(), "0.1.0").unwrap().unwrap();
        let mut other =
            owner.server.files.lock().unwrap()["/releases/download/v0.3.0/app.zip"].clone();
        other[40] ^= 1;
        owner
            .server
            .put("/releases/download/v0.3.0/app.zip", &other);
        assert!(quietly(&newer, &app).is_err());
        assert_eq!(app.says("app.exe"), "old app");
    }

    #[test]
    fn an_update_that_fails_half_way_leaves_the_old_version() {
        let (owner, app) = (Owner::new(), App::new("half"));
        // A folder stands where the new version has a file.
        std::fs::create_dir_all(app.0.join("mine.txt.d/inside")).unwrap();
        owner.publish(
            "0.2.0",
            &[
                ("App/app.exe", "new app"),
                ("App/transcribe/a.dll", "new library"),
                ("App/first-in-this-version.txt", "new"),
                ("App/mine.txt/x.txt", "cannot be written"),
            ],
        );
        let everything = || {
            let mut files = files(&app.0).unwrap();
            files.sort();
            files
        };
        let before = everything();
        let newer = check(&owner.source(), "0.1.0").unwrap().unwrap();
        let ready = quietly(&newer, &app).unwrap();
        assert!(ready.install().is_err());
        assert_eq!(app.says("app.exe"), "old app");
        assert_eq!(app.says("transcribe/a.dll"), "old library");
        assert_eq!(app.says("mine.txt"), "mine");
        tidy(&app.0, "app");
        assert_eq!(everything(), before);
    }
}
