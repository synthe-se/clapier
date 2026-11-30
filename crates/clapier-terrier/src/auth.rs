//! Keys and tags: what a keyed line proves, and how.
//!
//! - A rabbit's key `K` is 32 random bytes, issued by the server
//!   ([`Key::generate`]) and kept on both sides: in the rabbit's settings
//!   sector, in the server's keyring.
//! - Each call has a session key `Ks = HMAC-SHA256(K, "terrier1" ‖ MAC
//!   ‖ Nr ‖ Ns)`, both nonces in it (the rabbit's from its request, the
//!   server's from its WELCOME): nothing from another call verifies in
//!   this one.
//! - A tag is the first 16 bytes of `HMAC-SHA256(Ks, dir ‖ header ‖
//!   body)`, `dir` "S" from the server and "R" from the rabbit, so a
//!   frame can be neither replayed (its number is in the header),
//!   moved, nor reflected.

use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};

use crate::frame::{HEADER, TAG};

type HmacSha256 = Hmac<Sha256>;

pub const KEY_LEN: usize = 32;
pub const NONCE_LEN: usize = 8;

#[derive(Clone, PartialEq, Eq)]
pub struct Key(pub [u8; KEY_LEN]);

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // A key is never printed, only named.
        write!(f, "Key({})", self.id())
    }
}

impl Key {
    /// 32 bytes from the operating system's generator.
    pub fn generate() -> Key {
        let mut k = [0u8; KEY_LEN];
        getrandom::fill(&mut k).expect("the system's random generator");
        Key(k)
    }

    /// What names the key without showing it: 4 bytes of its SHA-256,
    /// in lowercase hex (the `k` of the rabbit's call).
    pub fn id(&self) -> String {
        hex(&Sha256::digest(self.0)[..4])
    }

    pub fn to_hex(&self) -> String {
        hex(&self.0)
    }

    pub fn from_hex(s: &str) -> Option<Key> {
        let b = unhex(s.trim())?;
        Some(Key(b.try_into().ok()?))
    }

    /// What the rabbit adds to its HTTP fetches (`&t=`) to be served its
    /// household's files: 16 bytes of `HMAC-SHA256(K, "terrier ticket")`,
    /// in hex. Unguessable without the key; not secret from whoever
    /// watches the wire (nothing is).
    pub fn ticket(&self) -> String {
        let mut m = HmacSha256::new_from_slice(&self.0).expect("any key length");
        m.update(b"terrier ticket");
        hex(&m.finalize().into_bytes()[..16])
    }

    /// The session key of one call.
    pub fn session(&self, mac: &[u8; 6], nr: &[u8; NONCE_LEN], ns: &[u8; NONCE_LEN]) -> Session {
        let mut m = HmacSha256::new_from_slice(&self.0).expect("any key length");
        m.update(b"terrier1");
        m.update(mac);
        m.update(nr);
        m.update(ns);
        Session(m.finalize().into_bytes().into())
    }
}

pub fn nonce() -> [u8; NONCE_LEN] {
    let mut n = [0u8; NONCE_LEN];
    getrandom::fill(&mut n).expect("the system's random generator");
    n
}

/// One call's key.
#[derive(Clone)]
pub struct Session([u8; 32]);

/// Which way a frame goes: part of what its tag covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    FromServer,
    FromRabbit,
}

impl Dir {
    fn byte(self) -> u8 {
        match self {
            Dir::FromServer => b'S',
            Dir::FromRabbit => b'R',
        }
    }
}

impl Session {
    fn mac(&self, dir: Dir, header: &[u8; HEADER], body: &[u8]) -> HmacSha256 {
        let mut m = HmacSha256::new_from_slice(&self.0).expect("any key length");
        m.update(&[dir.byte()]);
        m.update(header);
        m.update(body);
        m
    }

    pub fn tag(&self, dir: Dir, header: &[u8; HEADER], body: &[u8]) -> [u8; TAG] {
        let full = self.mac(dir, header, body).finalize().into_bytes();
        full[..TAG].try_into().expect("tag length")
    }

    /// In constant time.
    pub fn verify(&self, dir: Dir, header: &[u8; HEADER], body: &[u8], tag: &[u8; TAG]) -> bool {
        self.mac(dir, header, body)
            .verify_truncated_left(tag)
            .is_ok()
    }
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> Key {
        Key(core::array::from_fn(|i| i as u8))
    }

    // The same vectors garenne's simulator suite checks its own
    // implementation against (garenne/tests/t_terrier.mtl): both ends
    // of the line compute alike.
    #[test]
    fn the_session_key_and_tags_agree_with_garenne() {
        let mac = [0x01, 0x23, 0x45, 0x67, 0x89, 0xab];
        let s = key().session(&mac, &[0x11; 8], &[0x22; 8]);
        assert_eq!(
            hex(&s.0),
            "bd01164ed400e38a6cb70ce1ddcb118d861b47e0ebd8a1292a1998dbfb2700de"
        );
        let header = [3, 1, 0, 12, 0, 2, 0, 0];
        let tag = s.tag(Dir::FromServer, &header, b"color 7c5cff");
        assert_eq!(hex(&tag), "7d0ed520717ace4c352d8ec7cfb932e3");
        assert!(s.verify(Dir::FromServer, &header, b"color 7c5cff", &tag));
        assert!(!s.verify(Dir::FromRabbit, &header, b"color 7c5cff", &tag));
        assert!(!s.verify(Dir::FromServer, &header, b"color 7c5cfe", &tag));
        assert_eq!(key().id(), "630dcd29");
        assert_eq!(key().ticket(), "cba22a738eb2f362f32a5d7ae16a2865");
    }

    #[test]
    fn keys_travel_as_hex_and_are_never_printed() {
        let k = Key::generate();
        assert_eq!(Key::from_hex(&k.to_hex()), Some(k.clone()));
        assert!(!format!("{k:?}").contains(&k.to_hex()));
        assert_eq!(Key::from_hex("abc"), None);
        assert_eq!(Key::from_hex(&"zz".repeat(32)), None);
        assert_ne!(Key::generate(), k);
    }
}
