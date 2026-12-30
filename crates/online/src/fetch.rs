//! Gets one file whose contents are known beforehand. What is there already is not fetched
//! again, so a download that was interrupted goes on where it stopped.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::Ordering;
use std::time::Duration;

use recorder_words as words;
use sha2::{Digest, Sha256};
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::{Progress, Watcher};

/// Small enough to arrive in time on a slow line, and little is lost when one does not.
const PIECE: u64 = 8 * 1024 * 1024;
const TIME_FOR_A_PIECE: Duration = Duration::from_secs(180);
const TRIES: u32 = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Download {
    pub url: String,
    pub bytes: u64,
    /// In hexadecimal digits.
    pub sha256: String,
}

#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error("{}", words::NO_CONNECTION)]
    Connection(#[source] ureq::Error),
    #[error("{}", words::BROKEN_DOWNLOAD)]
    Differs,
    #[error("{0}")]
    File(#[from] std::io::Error),
    #[error("{}", words::CANCELLED)]
    Stopped,
}

fn agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        // What Windows itself uses, with the certificates that are installed there.
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::PlatformVerifier);
        Agent::config_builder()
            .tls_config(tls.build())
            // The tests have a server of their own on this PC.
            .https_only(!cfg!(test))
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_global(Some(TIME_FOR_A_PIECE))
            .user_agent("")
            .build()
            .into()
    })
}

/// A short text, for what says which version is the newest.
pub fn text(url: &str) -> Result<String, FetchError> {
    let response = agent().get(url).call();
    let mut response = response.map_err(FetchError::Connection)?;
    let body = response.body_mut().with_config().limit(64 * 1024);
    body.read_to_string().map_err(FetchError::Connection)
}

/// Puts the file at `to` only when it is whole and what it should be.
pub fn fetch(download: &Download, to: &Path, watcher: &Watcher<'_>) -> Result<(), FetchError> {
    let mut part = to.as_os_str().to_owned();
    part.push(".part");
    let part = Path::new(&part);
    let mut file = OpenOptions::new().create(true).append(true).open(part)?;
    let mut have = file.metadata()?.len();
    let mut failures = 0;
    while have < download.bytes {
        let before = have;
        match piece(download, &mut file, &mut have, watcher) {
            Ok(()) => failures = 0,
            Err(FetchError::Connection(_)) if have > before => failures = 0,
            Err(FetchError::Connection(_)) if failures + 1 < TRIES => {
                failures += 1;
                std::thread::sleep(Duration::from_millis(500) * failures);
            }
            Err(error) => return Err(error),
        }
    }
    file.flush()?;
    file.sync_all()?;
    drop(file);
    if have != download.bytes || digest(part, watcher)? != download.sha256.to_lowercase() {
        // Going on from here would never end well.
        std::fs::remove_file(part)?;
        return Err(FetchError::Differs);
    }
    std::fs::rename(part, to)?;
    Ok(())
}

fn piece(
    download: &Download,
    file: &mut File,
    have: &mut u64,
    watcher: &Watcher<'_>,
) -> Result<(), FetchError> {
    let end = (*have + PIECE).min(download.bytes);
    let range = format!("bytes={have}-{}", end - 1);
    let response = agent().get(&download.url).header("Range", range).call();
    let mut response = response.map_err(FetchError::Connection)?;
    // A server that does not know about ranges starts from the beginning.
    if response.status() != 206 && *have > 0 {
        file.set_len(0)?;
        *have = 0;
    }
    let room = if response.status() == 206 {
        end - *have
    } else {
        download.bytes
    };
    let mut body = response.body_mut().as_reader().take(room);
    let mut buffer = vec![0; 64 * 1024];
    loop {
        if watcher.stop.load(Ordering::Relaxed) {
            return Err(FetchError::Stopped);
        }
        let count = match body.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(count) => count,
            Err(error) => return Err(FetchError::Connection(ureq::Error::Io(error))),
        };
        file.write_all(buffer.get(..count).unwrap_or_default())?;
        *have += count as u64;
        let part = *have as f32 / download.bytes.max(1) as f32;
        (watcher.progress)(Progress::Downloading(part));
    }
}

fn digest(path: &Path, watcher: &Watcher<'_>) -> Result<String, FetchError> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        if watcher.stop.load(Ordering::Relaxed) {
            return Err(FetchError::Stopped);
        }
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(buffer.get(..count).unwrap_or_default());
    }
    Ok(hex(&hash.finalize()))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A server on this PC, which can also break off in the middle.
#[cfg(test)]
pub mod server {
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    #[derive(Clone)]
    pub struct Server {
        pub address: String,
        pub files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
        pub sent: Arc<AtomicUsize>,
        /// How many answers end after half of what they promised.
        pub broken: Arc<AtomicUsize>,
    }

    impl Server {
        pub fn start() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let server = Self {
                address: format!("http://{}", listener.local_addr().unwrap()),
                files: Arc::default(),
                sent: Arc::default(),
                broken: Arc::default(),
            };
            let this = server.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    this.answer(stream.unwrap());
                }
            });
            server
        }

        pub fn put(&self, path: &str, content: &[u8]) {
            self.files
                .lock()
                .unwrap()
                .insert(path.into(), content.into());
        }

        fn answer(&self, mut stream: std::net::TcpStream) {
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            let request = lines.next().unwrap().unwrap();
            let path = request.split(' ').nth(1).unwrap().to_owned();
            let mut range = None;
            for line in lines
                .map(Result::unwrap)
                .take_while(|line| !line.is_empty())
            {
                if let Some(bytes) = line.to_lowercase().strip_prefix("range: bytes=") {
                    let (from, to) = bytes.split_once('-').unwrap();
                    range = Some((from.parse().unwrap(), to.parse::<usize>().unwrap()));
                }
            }
            let Some(file) = self.files.lock().unwrap().get(&path).cloned() else {
                stream
                    .write_all(
                        b"HTTP/1.1 404 Gone\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    )
                    .unwrap();
                return;
            };
            let (from, to) = range.unwrap_or((0, usize::MAX));
            let body = &file[from.min(file.len())..file.len().min(to.saturating_add(1))];
            let status = if range.is_some() {
                "206 Part"
            } else {
                "200 OK"
            };
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(head.as_bytes()).unwrap();
            let breaks = self
                .broken
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                .is_ok();
            let body = if breaks {
                &body[..body.len() / 2]
            } else {
                body
            };
            stream.write_all(body).ok();
            self.sent.fetch_add(body.len(), Ordering::SeqCst);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use super::*;

    fn content() -> Vec<u8> {
        (0..300_000_u32).flat_map(u32::to_le_bytes).collect()
    }

    fn download(server: &server::Server, content: &[u8]) -> Download {
        server.put("/file", content);
        Download {
            url: format!("{}/file", server.address),
            bytes: content.len() as u64,
            sha256: hex(&Sha256::digest(content)),
        }
    }

    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("recorder-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn an_interrupted_download_goes_on_where_it_stopped() {
        let (server, content) = (server::Server::start(), content());
        let (download, dir) = (download(&server, &content), folder("fetch"));
        server.broken.store(2, Ordering::SeqCst);
        let watcher = Watcher {
            progress: &|_| {},
            stop: &AtomicBool::new(false),
        };
        fetch(&download, &dir.join("file"), &watcher).unwrap();
        assert_eq!(std::fs::read(dir.join("file")).unwrap(), content);
        assert_eq!(server.sent.load(Ordering::SeqCst), content.len());

        // Stopped by the user after the first bytes, and started again another day.
        let stop = AtomicBool::new(false);
        let watcher = Watcher {
            progress: &|_| stop.store(true, Ordering::Relaxed),
            stop: &stop,
        };
        let again = dir.join("again");
        let stopped = fetch(&download, &again, &watcher);
        assert!(matches!(stopped, Err(FetchError::Stopped)));
        assert!(!again.exists() && dir.join("again.part").exists());
        stop.store(false, Ordering::Relaxed);
        let watcher = Watcher {
            progress: &|_| {},
            stop: &stop,
        };
        fetch(&download, &again, &watcher).unwrap();
        assert_eq!(std::fs::read(again).unwrap(), content);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_that_is_not_the_expected_one_is_thrown_away() {
        let (server, content) = (server::Server::start(), content());
        let (mut download, dir) = (download(&server, &content), folder("wrong"));
        download.sha256 = "0".repeat(64);
        let watcher = Watcher {
            progress: &|_| {},
            stop: &AtomicBool::new(false),
        };
        let wrong = fetch(&download, &dir.join("file"), &watcher);
        assert!(matches!(wrong, Err(FetchError::Differs)));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
