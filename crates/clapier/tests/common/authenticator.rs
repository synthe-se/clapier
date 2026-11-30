//! A software authenticator: what a phone does when a page asks for a
//! passkey, with a P-256 key in memory. It makes "none" attestations
//! and signs assertions exactly as WebAuthn says, so the server's checks
//! (challenge, origin, relying party, user verification, counter) are
//! the real ones. Test code only: the server's crypto is the library's.

use p256::ecdsa::{Signature, SigningKey, signature::Signer};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub struct Authenticator {
    key: SigningKey,
    pub cred_id: Vec<u8>,
    pub user: Vec<u8>,
    pub counter: u32,
    /// The origin the browser would put in clientDataJSON.
    pub origin: String,
}

pub fn b64url(bytes: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..=chunk.len() {
            out.push(A[(n >> (18 - 6 * i)) as usize & 63] as char);
        }
    }
    out
}

pub fn unb64url(s: &str) -> Vec<u8> {
    let val = |c: u8| -> u32 {
        match c {
            b'A'..=b'Z' => u32::from(c - b'A'),
            b'a'..=b'z' => u32::from(c - b'a') + 26,
            b'0'..=b'9' => u32::from(c - b'0') + 52,
            b'-' | b'+' => 62,
            _ => 63,
        }
    };
    let s: Vec<u8> = s.bytes().filter(|&c| c != b'=').collect();
    let mut out = Vec::new();
    for chunk in s.chunks(4) {
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            n |= val(c) << (18 - 6 * i);
        }
        for i in 0..chunk.len().saturating_sub(1) {
            out.push((n >> (16 - 8 * i)) as u8);
        }
    }
    out
}

// a little CBOR, as much as an attestation needs
fn head(major: u8, n: u64, out: &mut Vec<u8>) {
    let m = major << 5;
    match n {
        0..=23 => out.push(m | n as u8),
        24..=0xff => out.extend([m | 24, n as u8]),
        0x100..=0xffff => {
            out.push(m | 25);
            out.extend((n as u16).to_be_bytes());
        }
        _ => {
            out.push(m | 26);
            out.extend((n as u32).to_be_bytes());
        }
    }
}
fn int(i: i64, out: &mut Vec<u8>) {
    if i >= 0 {
        head(0, i as u64, out)
    } else {
        head(1, (-1 - i) as u64, out)
    }
}
fn bytes(b: &[u8], out: &mut Vec<u8>) {
    head(2, b.len() as u64, out);
    out.extend_from_slice(b);
}
fn text(t: &str, out: &mut Vec<u8>) {
    head(3, t.len() as u64, out);
    out.extend_from_slice(t.as_bytes());
}

fn sha256(b: &[u8]) -> Vec<u8> {
    Sha256::digest(b).to_vec()
}

const UP: u8 = 0x01;
const UV: u8 = 0x04;
const AT: u8 = 0x40;

impl Authenticator {
    pub fn new(origin: &str) -> Self {
        let mut seed = [0u8; 32];
        getrandom_fill(&mut seed);
        let key = SigningKey::from_slice(&seed).expect("a key");
        let mut cred_id = vec![0u8; 16];
        getrandom_fill(&mut cred_id);
        Self {
            key,
            cred_id,
            user: Vec::new(),
            counter: 0,
            origin: origin.to_string(),
        }
    }

    fn client_data(&self, kind: &str, challenge: &str) -> Vec<u8> {
        json!({ "type": kind, "challenge": challenge, "origin": self.origin, "crossOrigin": false })
            .to_string()
            .into_bytes()
    }

    /// `navigator.credentials.create`, for the options the server sent.
    pub fn create(&mut self, options: &Value) -> Value {
        let pk = &options["publicKey"];
        let challenge = pk["challenge"].as_str().expect("challenge");
        let rp_id = pk["rp"]["id"].as_str().expect("rp id");
        self.user = unb64url(pk["user"]["id"].as_str().expect("user id"));
        // uncompressed SEC1: 0x04, then x and y, 32 bytes each
        let point = self.key.verifying_key().to_sec1_bytes();
        let (x, y) = point[1..].split_at(32);
        let mut cose = Vec::new();
        head(5, 5, &mut cose);
        int(1, &mut cose);
        int(2, &mut cose); // kty EC2
        int(3, &mut cose);
        int(-7, &mut cose); // ES256
        int(-1, &mut cose);
        int(1, &mut cose); // P-256
        int(-2, &mut cose);
        bytes(x, &mut cose);
        int(-3, &mut cose);
        bytes(y, &mut cose);
        let mut auth = sha256(rp_id.as_bytes());
        auth.push(UP | UV | AT);
        auth.extend(self.counter.to_be_bytes());
        auth.extend([0u8; 16]); // aaguid
        auth.extend((self.cred_id.len() as u16).to_be_bytes());
        auth.extend(&self.cred_id);
        auth.extend(cose);
        let mut att = Vec::new();
        head(5, 3, &mut att);
        text("fmt", &mut att);
        text("none", &mut att);
        text("attStmt", &mut att);
        head(5, 0, &mut att);
        text("authData", &mut att);
        bytes(&auth, &mut att);
        json!({
            "id": b64url(&self.cred_id),
            "rawId": b64url(&self.cred_id),
            "type": "public-key",
            "extensions": {},
            "response": {
                "attestationObject": b64url(&att),
                "clientDataJSON": b64url(&self.client_data("webauthn.create", challenge)),
            }
        })
    }

    /// `navigator.credentials.get`: signs the challenge, counter one up.
    pub fn get(&mut self, options: &Value) -> Value {
        let pk = &options["publicKey"];
        let challenge = pk["challenge"].as_str().expect("challenge");
        let rp_id = pk["rpId"].as_str().expect("rp id");
        self.counter += 1;
        let mut auth = sha256(rp_id.as_bytes());
        auth.push(UP | UV);
        auth.extend(self.counter.to_be_bytes());
        let client = self.client_data("webauthn.get", challenge);
        let mut signed = auth.clone();
        signed.extend(sha256(&client));
        let sig: Signature = self.key.sign(&signed);
        json!({
            "id": b64url(&self.cred_id),
            "rawId": b64url(&self.cred_id),
            "type": "public-key",
            "extensions": {},
            "response": {
                "authenticatorData": b64url(&auth),
                "clientDataJSON": b64url(&client),
                "signature": b64url(sig.to_der().as_bytes()),
                "userHandle": b64url(&self.user),
            }
        })
    }
}

fn getrandom_fill(buf: &mut [u8]) {
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64
        ^ (buf.as_ptr() as u64);
    for b in buf.iter_mut() {
        // a test key: any bytes will do, as long as two differ
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        *b = seed as u8;
    }
    buf[0] |= 1;
}
