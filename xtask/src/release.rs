//! The key for updates. The owner makes it on their own PC, and GitHub signs new versions with it.

use std::fs::File;
use std::io::Cursor;
use std::path::Path;

use minisign::{KeyAlgorithm, KeyPair, SecretKeyBox};
use recorder_online::update::{LATEST, Version, announcement, signed_by};
use sha2::{Digest, Sha256};

const PUBLIC_KEY: &str = "crates/app/update.pub";
/// The one that the app trusts.
const TRUSTED: &str = include_str!("../../crates/app/update.pub");

/// Where the workflow puts the secrets of the same names.
const KEY: &str = "UPDATE_KEY";
const PASSWORD: &str = "UPDATE_KEY_PASSWORD";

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

/// Whether the secrets are there and make signatures that the app accepts.
pub fn check_key() -> Result<(), String> {
    sign_with_secrets("a trial")?;
    eprintln!("The app accepts what this key signs.");
    Ok(())
}

/// Writes `latest.txt` and its signature beside the package. All three go into the release.
pub fn announce(version: &str, package: &str) -> Result<(), String> {
    Version::parse(version).map_err(|error| format!("{version}: {error}"))?;
    let content = std::fs::read(package).map_err(|error| format!("{package}: {error}"))?;
    let hash = Sha256::digest(&content);
    let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    let text = announcement(version, content.len() as u64, &hash);
    let signature = sign_with_secrets(&text)?;
    let folder = Path::new(package).parent().unwrap_or(Path::new(""));
    let write = |name: &str, text: &str| {
        std::fs::write(folder.join(name), text).map_err(|error| error.to_string())
    };
    write(LATEST, &text)?;
    write(&format!("{LATEST}.minisig"), &signature)?;
    eprint!("{text}");
    Ok(())
}

fn sign_with_secrets(text: &str) -> Result<String, String> {
    // GitHub passes a secret that nobody has set as an empty one.
    let secret = |name: &str| match std::env::var(name) {
        Ok(value) if !value.trim().is_empty() => Ok(value),
        _ => Err(format!("{name} is not set.")),
    };
    sign(text, &secret(KEY)?, &secret(PASSWORD)?, TRUSTED)
}

/// Refuses to sign with a key that `trusted` does not belong to. The app would ignore the version,
/// and nobody would notice.
fn sign(text: &str, key: &str, password: &str, trusted: &str) -> Result<String, String> {
    // Copying either out of an editor easily brings a line break along.
    let password = password.trim_end_matches(['\r', '\n']).to_owned();
    let key = SecretKeyBox::from_string(key.trim())
        .and_then(|key| key.into_secret_key(Some(password)))
        .map_err(|error| format!("{KEY} and {PASSWORD} do not open the key: {error}"))?;
    let signature = minisign::sign(None, &key, Cursor::new(text), None, None)
        .map_err(|error| error.to_string())?
        .to_string();
    if signed_by(trusted, text, &signature) != Some(true) {
        return Err(format!(
            "{KEY} is not the key that {PUBLIC_KEY} belongs to."
        ));
    }
    Ok(signature)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_key_that_the_app_trusts_signs_a_version() {
        let pair = |password: &str| {
            let pair = KeyPair::generate_encrypted_keypair(
                KeyAlgorithm::Ed25519,
                Some(password.to_owned()),
            )
            .unwrap();
            let public = pair.pk.to_box().unwrap().to_string();
            (pair.sk.to_box(None).unwrap().to_string(), public)
        };
        let (key, public) = pair("open sesame");
        let text = announcement("1.2.3", 4, "5");

        let signature = sign(&text, &key, "open sesame", &public).unwrap();
        assert_eq!(signed_by(&public, &text, &signature), Some(true));
        let copied = key.replace('\n', "\r\n") + "\r\n";
        assert!(sign(&text, &copied, "open sesame\r\n", &public).is_ok());

        assert!(sign(&text, &key, "wrong", &public).is_err());
        assert!(sign(&text, "", "open sesame", &public).is_err());
        assert!(sign(&text, &key, "open sesame", TRUSTED).is_err());
    }
}
