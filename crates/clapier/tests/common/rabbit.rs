//! A rabbit's half of the line, or someone calling in a rabbit's name
//! (the server cannot tell them apart on an open line: that is the
//! point), from any address a hosted clapier's proxy would say; and
//! people signed in from an address of their own.

use std::net::SocketAddr;
use std::time::Duration;

use clapier_line::auth::{Dir, Key, Session};
use clapier_line::frame::{self, FLAG_TAGGED, Frame, Header, Kind};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use super::{Answer, Burrow, burrow, send};

pub struct Rabbit {
    sock: TcpStream,
    buf: Vec<u8>,
    tx_seq: u16,
    session: Option<Session>,
}

fn mac_bytes(mac: &str) -> [u8; 6] {
    let b: Vec<u8> = (0..6)
        .map(|i| u8::from_str_radix(&mac[2 * i..2 * i + 2], 16).unwrap())
        .collect();
    b.try_into().unwrap()
}

impl Rabbit {
    /// A call in `mac`'s name at `path` (`/vl/line`, or
    /// `/vl/c/<token>/line`), from `xff` as the proxy says (hosted) or
    /// from this machine, with `key` or none.
    pub async fn call(
        addr: SocketAddr,
        path: &str,
        mac: &str,
        xff: Option<&str>,
        key: Option<&Key>,
    ) -> Result<Rabbit, String> {
        let nr: [u8; 8] = clapier_accounts::secret::random::<8>();
        let mut sock = TcpStream::connect(addr).await.unwrap();
        let xff = xff
            .map(|ip| format!("X-Forwarded-For: {ip}\r\n"))
            .unwrap_or_default();
        let request = format!(
            "GET {path}?m={mac}&v=0.16.0&n={}&k={} HTTP/1.1\r\nHost: clapier.example.org\r\n\
             User-Agent: garenne/0.16.0\r\n{xff}Connection: Upgrade\r\nUpgrade: clapier/1\r\n\r\n",
            clapier_line::auth::hex(&nr),
            key.map(Key::id).unwrap_or_else(|| "0".into())
        );
        sock.write_all(request.as_bytes()).await.unwrap();
        let mut buf = Vec::new();
        let head_end = loop {
            let mut chunk = [0u8; 512];
            let n = sock.read(&mut chunk).await.unwrap();
            if n == 0 {
                return Err(String::from_utf8_lossy(&buf).into_owned());
            }
            buf.extend_from_slice(&chunk[..n]);
            if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break i + 4;
            }
        };
        let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
        if !head.starts_with("HTTP/1.1 101") {
            return Err(head);
        }
        buf.drain(..head_end);
        let mut r = Rabbit {
            sock,
            buf,
            tx_seq: 0,
            session: None,
        };
        let welcome = r.recv().await.expect("a welcome");
        assert_eq!(welcome.header.kind, Kind::Welcome as u8);
        if welcome.body[1] == 1 {
            let ns: [u8; 8] = welcome.body[4..12].try_into().unwrap();
            r.session = Some(key.unwrap().session(&mac_bytes(mac), &nr, &ns));
        }
        let keyed = r.session.is_some();
        r.send(Kind::Hello, 0, b"garenne 0.16.0", keyed).await;
        Ok(r)
    }

    pub async fn send(&mut self, kind: Kind, refn: u16, body: &[u8], tagged: bool) {
        self.tx_seq += 1;
        let h = Header {
            kind: kind as u8,
            flags: if tagged { FLAG_TAGGED } else { 0 },
            len: body.len() as u16,
            seq: self.tx_seq,
            refn,
        };
        let tag = tagged.then(|| {
            self.session
                .as_ref()
                .unwrap()
                .tag(Dir::FromRabbit, &h.to_bytes(), body)
        });
        let _ = self
            .sock
            .write_all(&frame::encode(&h, body, tag.as_ref()))
            .await;
    }

    /// The next frame within `within`, or `None` (nothing came, or the
    /// line closed).
    pub async fn recv_within(&mut self, within: Duration) -> Option<Frame> {
        let deadline = tokio::time::Instant::now() + within;
        loop {
            if let Ok(Some((f, n))) = frame::split(&self.buf) {
                self.buf.drain(..n);
                return Some(f);
            }
            let mut chunk = [0u8; 2048];
            let n = tokio::time::timeout_at(deadline, self.sock.read(&mut chunk))
                .await
                .ok()?
                .ok()?;
            if n == 0 {
                return None;
            }
            self.buf.extend_from_slice(&chunk[..n]);
        }
    }

    pub async fn recv(&mut self) -> Option<Frame> {
        self.recv_within(Duration::from_secs(5)).await
    }

    /// The first frame of `kind` within `within`, those before it passed.
    pub async fn until(&mut self, kind: Kind, within: Duration) -> Option<Frame> {
        let deadline = tokio::time::Instant::now() + within;
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            let f = self.recv_within(left).await?;
            if f.header.kind == kind as u8 {
                return Some(f);
            }
        }
    }

    /// Takes a KEY frame: says it keeps it, as garenne does.
    pub async fn keep(&mut self, key: &Frame) -> Key {
        let k = Key(key.body.clone().try_into().unwrap());
        self.send(
            Kind::Answer,
            key.header.seq,
            format!("ok key {}", k.id()).as_bytes(),
            false,
        )
        .await;
        k
    }
}

/// Someone signed in from an address of their own (as a hosted
/// clapier's proxy says it).
#[derive(Clone)]
pub struct Someone {
    pub cookie: String,
    pub csrf: String,
    pub ip: String,
}

impl Someone {
    fn headers(&self) -> Vec<(&'static str, String)> {
        vec![
            ("cookie", format!("clapier={}", self.cookie)),
            ("x-clapier-csrf", self.csrf.clone()),
            ("content-type", "application/json".into()),
            ("x-forwarded-for", self.ip.clone()),
        ]
    }

    pub async fn call(
        &self,
        b: &Burrow,
        method: &str,
        path: &str,
        body: serde_json::Value,
    ) -> Answer {
        send(
            b.addr,
            method,
            path,
            &self.headers(),
            body.to_string().as_bytes(),
        )
        .await
    }

    pub async fn get(&self, b: &Burrow, path: &str) -> Answer {
        send(b.addr, "GET", path, &self.headers(), b"").await
    }

    /// Their first household.
    pub async fn household(&self, b: &Burrow) -> String {
        self.get(b, "/api/session").await.json()["households"][0]["id"]
            .as_str()
            .expect("a household")
            .to_string()
    }
}

async fn signed(b: &Burrow, a: &Answer, ip: &str) -> Someone {
    let cookie = a.cookie().expect("a session");
    let s = send(
        b.addr,
        "GET",
        "/api/session",
        &[("cookie", format!("clapier={cookie}"))],
        b"",
    )
    .await
    .json();
    Someone {
        cookie,
        csrf: s["csrf"].as_str().unwrap().to_string(),
        ip: ip.to_string(),
    }
}

/// A hosted clapier, its lines followed, tuned by `tune`, and the one
/// who runs it.
pub async fn hosted(tune: impl FnOnce(&mut clapier::Config)) -> (Burrow, Someone) {
    let b = burrow(|c| {
        c.hosted = true;
        tune(c);
    })
    .await;
    tokio::spawn(clapier::line::follow(b.app.clone()));
    let code = b.app.setup_code.clone().expect("a setup code when hosted");
    let a = send(
        b.addr,
        "POST",
        "/api/setup",
        &[("content-type", "application/json".into())],
        json!({"login": "admin", "password": "carotte des bois", "code": code})
            .to_string()
            .as_bytes(),
    )
    .await;
    assert_eq!(a.status, 200, "{}", a.text());
    let admin = signed(&b, &a, "192.0.2.1").await;
    (b, admin)
}

/// Another account, invited, signed in from `ip`.
pub async fn invite(b: &Burrow, admin: &Someone, login: &str, ip: &str) -> Someone {
    let inv = admin
        .call(b, "POST", "/api/clapier/invitations", json!({}))
        .await;
    assert_eq!(inv.status, 200, "{}", inv.text());
    let token = inv.json()["token"].as_str().unwrap().to_string();
    let a = send(
        b.addr,
        "POST",
        "/api/register",
        &[
            ("content-type", "application/json".into()),
            ("x-forwarded-for", ip.into()),
        ],
        json!({"login": login, "password": "carotte des champs", "invitation": token})
            .to_string()
            .as_bytes(),
    )
    .await;
    assert_eq!(a.status, 200, "{}", a.text());
    signed(b, &a, ip).await
}

/// Waits (a few seconds at most) for `done`.
pub async fn until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..250 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("{what}");
}
