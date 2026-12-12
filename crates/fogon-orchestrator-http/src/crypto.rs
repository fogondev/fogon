//! Secrets and their hashes: 256 random bits from the OS, SHA-256 for the store. A secret of that
//! size needs no slow hash, and a lookup by hash needs a plain one.

use std::fmt::Write as _;

use fogon_core::work::application::{TokenCrypto, TokenKind};
use sha2::{Digest, Sha256};

/// [`TokenCrypto`] with `getrandom` and SHA-256. A secret is `fg<kind letter>_` plus 64 hex
/// characters, so a secret scanner can spot a leaked one.
#[derive(Debug, Clone, Copy, Default)]
pub struct Sha256Tokens;

impl TokenCrypto for Sha256Tokens {
    fn generate(&self, kind: TokenKind) -> String {
        let mut bytes = [0_u8; 32];
        // No randomness means no safe secret: stop instead of issuing a guessable one.
        #[allow(clippy::expect_used)]
        getrandom::fill(&mut bytes).expect("the operating system has randomness");
        let letter = match kind {
            TokenKind::Operator => 'o',
            TokenKind::Admin => 'a',
            TokenKind::User => 'u',
            TokenKind::Runtime => 'r',
            TokenKind::Registration => 't',
        };
        let mut secret = format!("fg{letter}_");
        for byte in bytes {
            let _ = write!(secret, "{byte:02x}");
        }
        secret
    }

    fn hash(&self, secret: &str) -> String {
        let digest = Sha256::digest(secret.as_bytes());
        let mut out = String::with_capacity(64);
        for byte in digest {
            let _ = write!(out, "{byte:02x}");
        }
        out
    }
}

/// The secret that signs a trigger's webhook: `fgw_` plus 64 hex characters (256 random bits).
pub(crate) fn webhook_secret() -> String {
    let mut bytes = [0_u8; 32];
    // No randomness means no safe secret: stop instead of issuing a guessable one.
    #[allow(clippy::expect_used)]
    getrandom::fill(&mut bytes).expect("the operating system has randomness");
    let mut secret = String::from("fgw_");
    for byte in bytes {
        let _ = write!(secret, "{byte:02x}");
    }
    secret
}

/// HMAC-SHA-256 (RFC 2104) over the `sha2` the crate already depends on: a key longer than a block
/// is hashed first, a shorter one is padded with zeros.
fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut block = [0_u8; BLOCK];
    if key.len() > BLOCK {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(block.map(|b| b ^ 0x36));
    inner.update(message);
    let mut outer = Sha256::new();
    outer.update(block.map(|b| b ^ 0x5c));
    outer.update(inner.finalize());
    outer.finalize().into()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Whether `header` is GitHub's `X-Hub-Signature-256` of `body` under `secret`: `sha256=` and the
/// 64 hex characters of the HMAC. Every byte is compared whatever the first difference, so the
/// time taken tells nothing about how much of a forged signature was right.
pub(crate) fn github_signature_matches(secret: &str, body: &[u8], header: &str) -> bool {
    let Some(hex) = header.strip_prefix("sha256=") else {
        return false;
    };
    let hex = hex.as_bytes();
    if hex.len() != 64 {
        return false;
    }
    let expected = hmac_sha256(secret.as_bytes(), body);
    let mut difference = 0_u8;
    for (pair, want) in hex.chunks(2).zip(expected) {
        let (Some(high), Some(low)) = (hex_value(pair[0]), hex_value(pair[1])) else {
            return false;
        };
        difference |= ((high << 4) | low) ^ want;
    }
    difference == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().fold(String::new(), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
    }

    #[test]
    fn hmac_sha256_matches_the_rfc_4231_vectors() {
        // Test cases 1, 2 and 6 (a key longer than a block).
        assert_eq!(
            hex(&hmac_sha256(&[0x0b; 20], b"Hi There")),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        assert_eq!(
            hex(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert_eq!(
            hex(&hmac_sha256(
                &[0xaa; 131],
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            )),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    #[test]
    fn a_github_signature_must_be_sha256_hex_of_the_exact_body() {
        let secret = "It's a Secret to Everybody";
        let body = b"Hello, World!";
        // The example in GitHub's documentation.
        let good = "sha256=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17";
        assert!(github_signature_matches(secret, body, good));
        assert!(github_signature_matches(
            secret,
            body,
            &good.replace("757107ea", "757107EA")
        ));
        assert!(!github_signature_matches(secret, b"Hello, World", good));
        assert!(!github_signature_matches("another", body, good));
        assert!(!github_signature_matches(secret, body, &good[7..]));
        assert!(!github_signature_matches(secret, body, "sha256="));
        assert!(!github_signature_matches(
            secret,
            body,
            &good.replace("75", "zz")
        ));
        assert!(!github_signature_matches(secret, body, &format!("{good}0")));
    }

    #[test]
    fn a_webhook_secret_is_long_and_marked() {
        let a = webhook_secret();
        assert!(a.starts_with("fgw_") && a.len() == 4 + 64);
        assert_ne!(a, webhook_secret());
    }

    #[test]
    fn secrets_are_long_distinct_and_marked_by_kind() {
        let crypto = Sha256Tokens;
        let a = crypto.generate(TokenKind::Admin);
        let b = crypto.generate(TokenKind::Admin);
        assert_ne!(a, b);
        assert!(a.starts_with("fga_") && a.len() == 4 + 64);
        assert!(crypto.generate(TokenKind::Runtime).starts_with("fgr_"));
        assert!(crypto.generate(TokenKind::Registration).starts_with("fgt_"));
        assert!(crypto.generate(TokenKind::User).starts_with("fgu_"));
        assert!(crypto.generate(TokenKind::Operator).starts_with("fgo_"));
    }

    #[test]
    fn the_hash_is_sha256_hex_and_never_the_secret() {
        let crypto = Sha256Tokens;
        assert_eq!(
            crypto.hash("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let secret = crypto.generate(TokenKind::User);
        assert!(!crypto.hash(&secret).contains(&secret));
    }
}
