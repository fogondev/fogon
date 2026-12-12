//! The cryptography of the end-to-end encrypted secrets (S6, D143, H1): the `age` format with
//! X25519 recipients. A runtime has one [`RuntimeIdentity`]; a client encrypts a value to the
//! public keys of the runtimes the user picks ([`encrypt`]) and each of them opens its own
//! ciphertext ([`RuntimeIdentity::decrypt`]). The orchestrator sees neither key nor value.
//!
//! `age` 0.13 marks X25519 as deprecated for new keys in favor of its post-quantum `pq` ones. The
//! design asks for X25519 (62-character public keys, readable by the stock `age` tool); moving to
//! `pq` is a change of the types below and of the key shape check in `fogon-core`, and every
//! secret is set again. Hence the `allow(deprecated)`.
//!
//! Nothing here prints a key or a value: errors say what failed, never what was being
//! processed.

#![allow(deprecated)] // X25519 on purpose, see above

use std::fmt;
use std::io::{Read, Write};
use std::str::FromStr;

use age::armor::{ArmoredReader, ArmoredWriter, Format};
use age::secrecy::ExposeSecret;
use age::x25519;
use fogon_core::work::runtime::SecretOpener;

/// The most plaintext a secret may hold, in bytes: a token or a key, not a file.
pub const MAX_SECRET_VALUE_BYTES: usize = 16 * 1024;

/// Checks a secret's value the way every client does (the CLI and the desktop through `fogond`):
/// one line, never empty, no NUL, at most [`MAX_SECRET_VALUE_BYTES`] (an environment file cannot
/// carry a line break).
///
/// # Errors
/// A message that says what is wrong, never the value.
pub fn check_value(value: &str) -> Result<(), String> {
    if value.is_empty() {
        return Err("the value is empty".to_owned());
    }
    if value.contains(['\n', '\r', '\0']) {
        return Err("the value has a line break or a NUL: a secret is a single line".to_owned());
    }
    if value.len() > MAX_SECRET_VALUE_BYTES {
        return Err(format!(
            "a secret is at most {MAX_SECRET_VALUE_BYTES} bytes"
        ));
    }
    Ok(())
}

/// The keypair of a runtime. Only the public half ever leaves the machine.
#[derive(Clone)]
pub struct RuntimeIdentity(x25519::Identity);

impl RuntimeIdentity {
    /// A new random keypair.
    #[must_use]
    pub fn generate() -> Self {
        Self(x25519::Identity::generate())
    }

    /// Reads a stored identity (`AGE-SECRET-KEY-1...`; one trailing newline is fine).
    ///
    /// # Errors
    /// A message that says it is not an identity, without echoing the text.
    pub fn parse(text: &str) -> Result<Self, String> {
        x25519::Identity::from_str(text.trim())
            .map(Self)
            .map_err(|_| "the runtime key is not an age identity (AGE-SECRET-KEY-1...)".to_owned())
    }

    /// The identity as the text to store: the secret half. Never print it.
    #[must_use]
    pub fn export(&self) -> String {
        self.0.to_string().expose_secret().to_owned()
    }

    /// The public key (`age1...`): what the orchestrator keeps and clients encrypt to.
    #[must_use]
    pub fn recipient(&self) -> String {
        self.0.to_public().to_string()
    }

    /// Opens an armored ciphertext made for this identity.
    ///
    /// # Errors
    /// A message that says the ciphertext is not for this key (or is damaged), without it.
    pub fn decrypt(&self, armored: &str) -> Result<String, String> {
        let fail = |_| "the ciphertext is not for this runtime's key, or it is damaged".to_owned();
        let decryptor =
            age::Decryptor::new(ArmoredReader::new(armored.as_bytes())).map_err(fail)?;
        let mut reader = decryptor
            .decrypt(std::iter::once(&self.0 as &dyn age::Identity))
            .map_err(fail)?;
        let mut value = Vec::new();
        reader
            .by_ref()
            .take(u64::try_from(MAX_SECRET_VALUE_BYTES).unwrap_or(u64::MAX) + 1)
            .read_to_end(&mut value)
            .map_err(|_| "the ciphertext is damaged".to_owned())?;
        String::from_utf8(value).map_err(|_| "the secret is not UTF-8 text".to_owned())
    }
}

impl fmt::Debug for RuntimeIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RuntimeIdentity")
            .field("recipient", &self.recipient())
            .finish_non_exhaustive()
    }
}

impl SecretOpener for RuntimeIdentity {
    fn open(&self, ciphertext: &str) -> Result<String, String> {
        self.decrypt(ciphertext)
    }
}

/// Encrypts `value` to every one of `recipients` (`age1...` public keys) in one armored file:
/// any of them can open it, nobody else.
///
/// # Errors
/// A message naming a recipient that is not a valid key, or saying that the value is too large;
/// never the value.
pub fn encrypt(value: &str, recipients: &[String]) -> Result<String, String> {
    if value.len() > MAX_SECRET_VALUE_BYTES {
        return Err(format!(
            "a secret is at most {MAX_SECRET_VALUE_BYTES} bytes"
        ));
    }
    let parsed: Vec<x25519::Recipient> = recipients
        .iter()
        .map(|text| {
            x25519::Recipient::from_str(text)
                .map_err(|_| format!("{text:?} is not an age public key"))
        })
        .collect::<Result<_, _>>()?;
    let encryptor =
        age::Encryptor::with_recipients(parsed.iter().map(|r| r as &dyn age::Recipient))
            .map_err(|_| "a secret needs at least one recipient".to_owned())?;
    let failed = |_| "the secret could not be encrypted".to_owned();
    let mut armored = Vec::new();
    let armor = ArmoredWriter::wrap_output(&mut armored, Format::AsciiArmor).map_err(failed)?;
    let mut writer = encryptor.wrap_output(armor).map_err(failed)?;
    writer.write_all(value.as_bytes()).map_err(failed)?;
    writer
        .finish()
        .and_then(ArmoredWriter::finish)
        .map_err(failed)?;
    String::from_utf8(armored).map_err(|_| "the secret could not be encrypted".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_one_line_not_empty_and_not_too_large() {
        assert!(check_value("abc def").is_ok());
        assert!(check_value("").is_err());
        let multi = check_value("top\nsecret").unwrap_err();
        assert!(multi.contains("a secret is a single line") && !multi.contains("top"));
        assert!(check_value("a\0b").is_err());
        assert!(check_value(&"x".repeat(MAX_SECRET_VALUE_BYTES)).is_ok());
        assert!(check_value(&"x".repeat(MAX_SECRET_VALUE_BYTES + 1)).is_err());
    }

    #[test]
    fn a_value_encrypted_to_two_runtimes_opens_with_each_and_not_with_a_third() {
        let (mac, vps, third) = (
            RuntimeIdentity::generate(),
            RuntimeIdentity::generate(),
            RuntimeIdentity::generate(),
        );
        let armored =
            encrypt("hunter2-value", &[mac.recipient(), vps.recipient()]).expect("encrypt");
        assert!(armored.starts_with("-----BEGIN AGE ENCRYPTED FILE-----"));
        assert!(!armored.contains("hunter2"));
        assert_eq!(mac.decrypt(&armored).expect("mac"), "hunter2-value");
        assert_eq!(vps.decrypt(&armored).expect("vps"), "hunter2-value");
        let refused = third.decrypt(&armored).expect_err("a third runtime cannot");
        assert!(!refused.contains("hunter2") && !refused.contains("AGE-SECRET"));
    }

    #[test]
    fn an_identity_round_trips_through_its_text_and_its_debug_never_shows_it() {
        let identity = RuntimeIdentity::generate();
        let text = identity.export();
        assert!(text.starts_with("AGE-SECRET-KEY-1"));
        let back = RuntimeIdentity::parse(&format!("{text}\n")).expect("parse");
        assert_eq!(back.recipient(), identity.recipient());
        assert!(!format!("{identity:?}").contains(&text));
        assert!(identity.recipient().starts_with("age1") && identity.recipient().len() == 62);
        assert!(RuntimeIdentity::parse("age1notanidentity").is_err());
    }

    #[test]
    fn a_bad_recipient_and_a_too_large_value_are_refused_without_echoing_the_value() {
        let identity = RuntimeIdentity::generate();
        let bad = encrypt("v", &["not-a-key".to_owned()]).expect_err("bad key");
        assert!(bad.contains("not-a-key"));
        assert!(encrypt("v", &[]).is_err(), "no recipient");
        let big = "x".repeat(MAX_SECRET_VALUE_BYTES + 1);
        let refused = encrypt(&big, &[identity.recipient()]).expect_err("too large");
        assert!(!refused.contains("xxxx"));
        assert!(
            identity
                .decrypt(
                    "-----BEGIN AGE ENCRYPTED FILE-----\nAAAA\n-----END AGE ENCRYPTED FILE-----\n"
                )
                .is_err()
        );
        assert!(identity.decrypt("plain text").is_err());
    }
}
