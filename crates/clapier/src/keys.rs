//! The server's own keys (docs/line.md, "TLS for the line"):
//!
//! - **the line key**, a long-lived ECDSA P-256 key the TLS listener
//!   presents as a raw public key (RFC 7250). A rabbit pins it: the pin
//!   is the SHA-256 of its SubjectPublicKeyInfo, handed over at setup.
//!   It never renews, so it does not follow a proxy's certificates.
//! - **the program key** (`bytecode.pk8`), ECDSA P-256 too, which signs
//!   every `bc.jsp` and every firmware image served, as lapin 0.2 checks
//!   them (nabgcc's `docs/lapin-natives.md`): a trailer at the end of the
//!   program or image, `seq ‖ r ‖ s ‖ mark` ([`Signer::trailer`]). A
//!   rabbit given its public key at setup refuses anything else.
//!
//! Both are made at the first start and kept in the state folder,
//! `state/keys/`, readable by the owner alone, as PKCS#8. Without a
//! state folder (tests) they live as long as the process.

use std::path::Path;

use ring::rand::SystemRandom;
use ring::signature::{
    ECDSA_P256_SHA256_ASN1_SIGNING, ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair,
};

/// The mark that ends a signed program (`bc.jsp`'s bytecode)...
pub const PROGRAM: &[u8; 4] = b"LPRG";
/// ...and a signed firmware image: each is signed with its mark, so a
/// program's signature is never taken for an image's.
pub const FIRMWARE: &[u8; 4] = b"LFWR";
/// seq (4 bytes, big-endian), r and s (32 bytes each), the mark.
pub const TRAILER: usize = 4 + 64 + 4;

/// What precedes a P-256 point in a SubjectPublicKeyInfo.
const P256_SPKI_PREFIX: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a,
    0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
];

/// A P-256 key, kept as PKCS#8.
pub struct P256 {
    pub pkcs8: Vec<u8>,
    public: Vec<u8>,
}

impl P256 {
    fn generate() -> anyhow::Result<P256> {
        let rng = SystemRandom::new();
        let doc = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng)
            .map_err(|_| anyhow::anyhow!("no P-256 key from the system's generator"))?;
        P256::from_pkcs8(doc.as_ref().to_vec())
    }

    fn from_pkcs8(pkcs8: Vec<u8>) -> anyhow::Result<P256> {
        let pair = EcdsaKeyPair::from_pkcs8(
            &ECDSA_P256_SHA256_ASN1_SIGNING,
            &pkcs8,
            &SystemRandom::new(),
        )
        .map_err(|_| anyhow::anyhow!("not a P-256 key"))?;
        Ok(P256 {
            public: pair.public_key().as_ref().to_vec(),
            pkcs8,
        })
    }

    /// Made once, then read back: `dir/name.pk8`, mode 600.
    fn kept(dir: Option<&Path>, name: &str) -> anyhow::Result<P256> {
        let Some(dir) = dir else {
            return P256::generate();
        };
        let path = dir.join(format!("{name}.pk8"));
        if let Ok(bytes) = std::fs::read(&path) {
            return P256::from_pkcs8(bytes);
        }
        let key = P256::generate()?;
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join(format!(".{name}.tmp"));
        {
            let mut opts = std::fs::OpenOptions::new();
            opts.write(true).create(true).truncate(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
            let mut f = opts.open(&tmp)?;
            std::io::Write::write_all(&mut f, &key.pkcs8)?;
            f.sync_all()?;
        }
        std::fs::rename(tmp, &path)?;
        tracing::info!("made the {name} key ({})", path.display());
        Ok(key)
    }

    /// The uncompressed point, 65 bytes (04 ‖ x ‖ y).
    pub fn public(&self) -> &[u8] {
        &self.public
    }

    /// The SubjectPublicKeyInfo, DER: what a raw public key is on the wire.
    pub fn spki(&self) -> Vec<u8> {
        [&P256_SPKI_PREFIX[..], &self.public].concat()
    }

    /// What a rabbit pins: SHA-256 of the SubjectPublicKeyInfo, in hex.
    pub fn pin(&self) -> String {
        clapier_line::auth::hex(ring::digest::digest(&ring::digest::SHA256, &self.spki()).as_ref())
    }
}

/// Signs what clapier serves as bytecode.
pub struct Signer {
    pair: EcdsaKeyPair,
    pub key: P256,
}

impl Signer {
    /// The signature of `body` at `seq` under `mark`: ECDSA P-256 over
    /// SHA-256(body ‖ seq ‖ mark), r ‖ s (64 bytes, the form lapin checks
    /// without a DER parser). Randomised: the same body signed twice gives
    /// two signatures, which is why they are kept (`signing.rs`).
    pub fn sign(&self, body: &[u8], seq: u32, mark: &[u8; 4]) -> [u8; 64] {
        let signed = [body, &seq.to_be_bytes(), mark].concat();
        let sig = self
            .pair
            .sign(&SystemRandom::new(), &signed)
            .expect("an ECDSA signature");
        sig.as_ref().try_into().expect("r and s, 32 bytes each")
    }

    /// The program key as a rabbit's setup page takes it: 130 hex digits.
    pub fn public_hex(&self) -> String {
        clapier_line::auth::hex(self.key.public())
    }
}

/// What ends a signed body: `seq ‖ r ‖ s ‖ mark`.
pub fn trailer(seq: u32, signature: &[u8; 64], mark: &[u8; 4]) -> [u8; TRAILER] {
    let mut t = [0u8; TRAILER];
    t[..4].copy_from_slice(&seq.to_be_bytes());
    t[4..68].copy_from_slice(signature);
    t[68..].copy_from_slice(mark);
    t
}

/// Whether `signed` ends with a trailer under `mark` that `public` (04 ‖
/// x ‖ y) verifies, as lapin checks it; its seq if so.
pub fn verify(public: &[u8], signed: &[u8], mark: &[u8; 4]) -> Option<u32> {
    use ring::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};
    let cut = signed.len().checked_sub(TRAILER)?;
    let (body, t) = signed.split_at(cut);
    if &t[68..] != mark {
        return None;
    }
    let seq = u32::from_be_bytes(t[..4].try_into().ok()?);
    let message = [body, &t[..4], mark].concat();
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, public)
        .verify(&message, &t[4..68])
        .ok()
        .map(|()| seq)
}

/// The server's keys, made or read at start.
pub struct Keys {
    pub line: P256,
    pub signer: Signer,
}

impl Keys {
    /// `state` is the accounts' state folder; the keys live in its
    /// `keys/` folder.
    pub fn open(state: Option<&Path>) -> anyhow::Result<Keys> {
        let dir = state.map(|s| s.join("keys"));
        let line = P256::kept(dir.as_deref(), "line")?;
        let bytecode = P256::kept(dir.as_deref(), "bytecode")?;
        let pair = EcdsaKeyPair::from_pkcs8(
            &ECDSA_P256_SHA256_FIXED_SIGNING,
            &bytecode.pkcs8,
            &SystemRandom::new(),
        )
        .map_err(|_| anyhow::anyhow!("not a P-256 key"))?;
        Ok(Keys {
            line,
            signer: Signer {
                pair,
                key: bytecode,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};

    #[test]
    fn keys_are_made_once_and_kept_private() {
        let dir = tempfile::tempdir().unwrap();
        let a = Keys::open(Some(dir.path())).unwrap();
        let b = Keys::open(Some(dir.path())).unwrap();
        assert_eq!(a.line.pin(), b.line.pin(), "read back, not made again");
        assert_ne!(a.line.public(), a.signer.key.public(), "two keys");
        assert_eq!(a.line.spki().len(), 91);
        assert_eq!(a.line.pin().len(), 64);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join("keys/line.pk8"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn a_trailer_verifies_with_the_public_key_alone() {
        let k = Keys::open(None).unwrap();
        let sig = k.signer.sign(b"garenne", 7, PROGRAM);
        let signed = [&b"garenne"[..], &trailer(7, &sig, PROGRAM)].concat();
        assert_eq!(signed.len(), 7 + 72);
        assert_eq!(&signed[7..11], &[0, 0, 0, 7], "seq, big-endian");
        assert_eq!(&signed[75..], b"LPRG");
        // exactly what lapin checks: SHA-256(body ‖ seq ‖ mark), r ‖ s
        let public = UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, k.signer.key.public());
        assert!(public.verify(b"garenne\0\0\0\x07LPRG", &sig).is_ok());
        assert_eq!(verify(k.signer.key.public(), &signed, PROGRAM), Some(7));
        assert_eq!(
            verify(k.signer.key.public(), &signed, FIRMWARE),
            None,
            "not an image's"
        );
        let mut tampered = signed.clone();
        tampered[0] ^= 1;
        assert_eq!(verify(k.signer.key.public(), &tampered, PROGRAM), None);
        let mut replayed = signed.clone();
        replayed[10] = 8;
        assert_eq!(
            verify(k.signer.key.public(), &replayed, PROGRAM),
            None,
            "seq is signed"
        );
        assert_eq!(k.signer.public_hex().len(), 130);
        assert!(k.signer.public_hex().starts_with("04"));
    }
}
