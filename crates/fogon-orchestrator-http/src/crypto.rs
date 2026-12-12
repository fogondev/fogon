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

#[cfg(test)]
mod tests {
    use super::*;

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
