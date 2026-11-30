//! A rabbit's call: the HTTP request that opens a line, validated
//! before anything else happens. Everything in it is the rabbit's word,
//! untrusted until a keyed WELCOME and HELLO have been exchanged, and
//! nothing of it reaches a path or a log unchecked.
//!
//! ```text
//! GET /vl/terrier?m=<mac>&v=<garenne version>&n=<nonce>&k=<key id|0> HTTP/1.1
//! Host: <the server, as the rabbit's settings name it>
//! Connection: Upgrade
//! Upgrade: terrier/1
//! ```

use crate::auth::{NONCE_LEN, unhex};

/// The path a rabbit calls, and the token it upgrades to.
pub const PATH: &str = "/vl/terrier";
pub const PROTOCOL: &str = "terrier/1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    /// 12 lowercase hex digits: the form of the overlay's directories.
    pub mac: String,
    pub mac_bytes: [u8; 6],
    /// The garenne it runs, as it says: digits, dots, letters, at most 16.
    pub version: String,
    pub nonce: [u8; NONCE_LEN],
    /// The key it holds, by its id; `None` when it holds none.
    pub key_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    NotAnUpgrade,
    Protocol,
    Mac,
    Version,
    Nonce,
    KeyId,
}

impl Refused {
    pub fn reason(self) -> &'static str {
        match self {
            Refused::NotAnUpgrade => "not an upgrade",
            Refused::Protocol => "not terrier/1",
            Refused::Mac => "bad m",
            Refused::Version => "bad v",
            Refused::Nonce => "bad n",
            Refused::KeyId => "bad k",
        }
    }
}

fn param<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        (k == name).then_some(v)
    })
}

/// A MAC as garenne sends it (12 hex digits, either case) or with
/// colons; lowercased, or `None`.
pub fn mac_of(raw: &str) -> Option<(String, [u8; 6])> {
    let joined: String = match raw.len() {
        12 => raw.to_string(),
        17 if raw.split(':').all(|p| p.len() == 2) => raw.replace(':', ""),
        _ => return None,
    };
    let lower = joined.to_ascii_lowercase();
    let bytes = unhex(&lower)?;
    Some((lower, bytes.try_into().ok()?))
}

/// The call in `query` (the request's query string), with the request's
/// `Upgrade` header and whether its `Connection` header says upgrade.
pub fn parse(
    query: &str,
    upgrade: Option<&str>,
    connection_upgrade: bool,
) -> Result<Call, Refused> {
    let upgrade = upgrade.ok_or(Refused::NotAnUpgrade)?;
    if !connection_upgrade {
        return Err(Refused::NotAnUpgrade);
    }
    if !upgrade
        .split(',')
        .any(|p| p.trim().eq_ignore_ascii_case(PROTOCOL))
    {
        return Err(Refused::Protocol);
    }
    let (mac, mac_bytes) = param(query, "m").and_then(mac_of).ok_or(Refused::Mac)?;
    let version = param(query, "v")
        .filter(|v| {
            !v.is_empty()
                && v.len() <= 16
                && v.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b".-+".contains(&c))
        })
        .ok_or(Refused::Version)?
        .to_string();
    let nonce: [u8; NONCE_LEN] = param(query, "n")
        .filter(|n| n.len() == 2 * NONCE_LEN)
        .and_then(unhex)
        .and_then(|b| b.try_into().ok())
        .ok_or(Refused::Nonce)?;
    let key_id = match param(query, "k").ok_or(Refused::KeyId)? {
        "0" => None,
        k if k.len() == 8 && k.bytes().all(|c| c.is_ascii_hexdigit()) => {
            Some(k.to_ascii_lowercase())
        }
        _ => return Err(Refused::KeyId),
    };
    Ok(Call {
        mac,
        mac_bytes,
        version,
        nonce,
        key_id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "m=0019DB9c2815&v=0.16.0&n=1111111111111111&k=0";

    #[test]
    fn a_call_as_garenne_makes_it() {
        let c = parse(GOOD, Some("terrier/1"), true).unwrap();
        assert_eq!(c.mac, "0019db9c2815");
        assert_eq!(c.mac_bytes, [0x00, 0x19, 0xdb, 0x9c, 0x28, 0x15]);
        assert_eq!(c.version, "0.16.0");
        assert_eq!(c.nonce, [0x11; 8]);
        assert_eq!(c.key_id, None);
        let k = parse(&GOOD.replace("k=0", "k=630DCD29"), Some("terrier/1"), true).unwrap();
        assert_eq!(k.key_id.as_deref(), Some("630dcd29"));
    }

    #[test]
    fn anything_else_is_refused_before_it_goes_anywhere() {
        let refused = |q: &str| parse(q, Some("terrier/1"), true).unwrap_err();
        assert_eq!(parse(GOOD, None, true), Err(Refused::NotAnUpgrade));
        assert_eq!(
            parse(GOOD, Some("terrier/1"), false),
            Err(Refused::NotAnUpgrade)
        );
        assert_eq!(parse(GOOD, Some("websocket"), true), Err(Refused::Protocol));
        for (q, why) in [
            (GOOD.replace("0019DB9c2815", "../../etc/x1"), Refused::Mac),
            (GOOD.replace("0019DB9c2815", "0019db9c28"), Refused::Mac),
            (GOOD.replace("0019DB9c2815", "0019db9c28%2f"), Refused::Mac),
            (GOOD.replace("v=0.16.0", "v=0.16.0;rm"), Refused::Version),
            (GOOD.replace("v=0.16.0", "v="), Refused::Version),
            (
                GOOD.replace("v=0.16.0", &format!("v={}", "1".repeat(17))),
                Refused::Version,
            ),
            (GOOD.replace("n=1111111111111111", "n=11"), Refused::Nonce),
            (
                GOOD.replace("n=1111111111111111", "n=zz11111111111111"),
                Refused::Nonce,
            ),
            (GOOD.replace("k=0", "k=12345"), Refused::KeyId),
            (GOOD.replace("&k=0", ""), Refused::KeyId),
        ] {
            assert_eq!(refused(&q), why, "{q}");
        }
    }
}
