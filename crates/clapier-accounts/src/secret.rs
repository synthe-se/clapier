//! Secrets: random tokens and what is kept of them, passwords, recovery
//! codes. Nothing here is home-made cryptography: randomness from the
//! system (`getrandom`), digests by BLAKE2, passwords by Argon2id with
//! the RFC 9106 / OWASP parameters (19 MiB, 2 passes, 1 lane).
//!
//! A token is shown once (a cookie, a link, a code) and only its digest
//! is kept: a copy of the state file opens nothing.

use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use blake2::{Blake2s256, Digest};

/// `n` random bytes from the system. The system's generator failing is
/// not something the burrow can work around.
pub fn random<const N: usize>() -> [u8; N] {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).expect("the system's random generator");
    buf
}

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// A new token as handed out (64 hex characters, 256 bits) and the
/// digest kept in its place.
pub fn token() -> (String, String) {
    let token = hex(&random::<32>());
    let kept = digest(&token);
    (token, kept)
}

/// What is kept of a token: its BLAKE2s-256 digest, in hex.
pub fn digest(token: &str) -> String {
    hex(&Blake2s256::digest(token.as_bytes()))
}

/// A value derived from a session's token for another use (its CSRF
/// token): knowing one tells nothing of the other.
pub fn derive(token: &str, purpose: &str) -> String {
    let mut h = Blake2s256::new();
    h.update(purpose.as_bytes());
    h.update([0u8]);
    h.update(token.as_bytes());
    hex(&h.finalize())
}

/// Equality that takes as long whatever the first difference.
pub fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// A password as kept: its Argon2id PHC string, salt included.
pub fn hash_password(password: &str) -> String {
    let salt = random::<16>();
    argon2::Argon2::default()
        .hash_password_with_salt(password.as_bytes(), &salt)
        .expect("argon2 with its default parameters")
        .to_string()
}

pub fn verify_password(password: &str, kept: &str) -> bool {
    argon2::Argon2::default()
        .verify_password(password.as_bytes(), kept)
        .is_ok()
}

/// A verification as long as a real one, for a login that does not
/// exist: how long a refusal takes says nothing about the accounts.
pub fn verify_nothing(password: &str) {
    static DUMMY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let dummy = DUMMY.get_or_init(|| hash_password("not anybody's password"));
    let _ = verify_password(password, dummy);
}

/// The alphabet of recovery codes: no 0/O, no 1/I/L, nothing to misread
/// on paper.
const CODE_ALPHABET: &[u8] = b"23456789abcdefghjkmnpqrstuvwxyz";

/// Ten recovery codes as shown (`xxxxx-xxxxx`, about 49 bits each) and
/// the digests kept in their place.
pub fn recovery_codes() -> (Vec<String>, Vec<String>) {
    (0..10)
        .map(|_| {
            let raw = random::<10>();
            let chars: String = raw
                .iter()
                .map(|b| CODE_ALPHABET[*b as usize % CODE_ALPHABET.len()] as char)
                .collect();
            let shown = format!("{}-{}", &chars[..5], &chars[5..]);
            let kept = digest(&normalize_code(&shown));
            (shown, kept)
        })
        .unzip()
}

/// A code as typed, made comparable: case, spaces and dashes ignored.
pub fn normalize_code(typed: &str) -> String {
    typed
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_kept_as_digests() {
        let (token, kept) = token();
        assert_eq!(token.len(), 64);
        assert_ne!(token, kept);
        assert_eq!(digest(&token), kept);
        assert_ne!(derive(&token, "csrf"), derive(&token, "other"));
    }

    #[test]
    fn same_is_equality() {
        assert!(same("abc", "abc"));
        assert!(!same("abc", "abd"));
        assert!(!same("abc", "ab"));
    }

    #[test]
    fn passwords_verify_and_only_theirs() {
        let kept = hash_password("carotte des bois");
        assert!(kept.starts_with("$argon2id$"));
        assert!(verify_password("carotte des bois", &kept));
        assert!(!verify_password("carotte des champs", &kept));
    }

    #[test]
    fn recovery_codes_read_back_as_typed() {
        let (shown, kept) = recovery_codes();
        assert_eq!(shown.len(), 10);
        let typed = format!(" {} ", shown[3].to_uppercase().replace('-', " "));
        assert_eq!(digest(&normalize_code(&typed)), kept[3]);
    }
}
