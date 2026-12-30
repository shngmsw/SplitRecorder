//! What the owner does on their own PC for a new version. The secret key never leaves it.

use std::fs::File;
use std::io::Cursor;
use std::path::Path;

use minisign::{KeyAlgorithm, KeyPair, SecretKey};
use recorder_online::update::{LATEST, Version, announcement};
use sha2::{Digest, Sha256};

const PUBLIC_KEY: &str = "crates/app/update.pub";

/// Asks for a password. A lost key means that old versions never update again.
pub fn new_key(secret: &str) -> Result<(), String> {
    // The key may be made on a PC without the repository. Then its public half is beside it.
    let public_key = if Path::new(PUBLIC_KEY).exists() {
        PUBLIC_KEY.to_owned()
    } else {
        format!("{secret}.pub")
    };
    let known = std::fs::read_to_string(&public_key).unwrap_or_default();
    if !known.trim().is_empty() {
        return Err(format!(
            "{public_key} has a key already. Versions that are out there trust only that one."
        ));
    }
    let hidden = File::create_new(secret).map_err(|error| format!("{secret}: {error}"))?;
    let public = File::create(&public_key).map_err(|error| error.to_string())?;
    KeyPair::generate_and_write_encrypted_keypair(
        KeyAlgorithm::Ed25519,
        public,
        hidden,
        None,
        None,
    )
    .map_err(|error| error.to_string())?;
    eprintln!(
        "{public_key} belongs in {PUBLIC_KEY}. Keep {secret} and its password out of the repository."
    );
    Ok(())
}

/// Writes `latest.txt` and its signature beside the package. All three go into the release.
pub fn announce(version: &str, package: &str, secret: &str) -> Result<(), String> {
    Version::parse(version).map_err(|error| format!("{version}: {error}"))?;
    let key = SecretKey::from_file(secret, None).map_err(|error| error.to_string())?;
    let content = std::fs::read(package).map_err(|error| format!("{package}: {error}"))?;
    let hash = Sha256::digest(&content);
    let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    let text = announcement(version, content.len() as u64, &hash);
    let signature = minisign::sign(None, &key, Cursor::new(&text), None, None)
        .map_err(|error| error.to_string())?;
    let folder = Path::new(package).parent().unwrap_or(Path::new(""));
    let write = |name: &str, text: &str| {
        std::fs::write(folder.join(name), text).map_err(|error| error.to_string())
    };
    write(LATEST, &text)?;
    write(&format!("{LATEST}.minisig"), &signature.to_string())?;
    eprint!("{text}");
    Ok(())
}
