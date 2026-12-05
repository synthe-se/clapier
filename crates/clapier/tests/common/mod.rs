//! What the integration tests share: a clapier on a free port, a person
//! with a cookie, a stand-in rabbit on a control port, and a software
//! authenticator that signs like a passkey.
#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use clapier::{AppState, Config};

pub mod authenticator;
pub mod rabbit;

pub struct Burrow {
    pub addr: SocketAddr,
    pub app: Arc<AppState>,
    pub dir: tempfile::TempDir,
}

impl Burrow {
    pub fn overlay(&self) -> std::path::PathBuf {
        self.dir.path().join("overlay")
    }
}

/// A clapier with an overlay and accounts in memory, tuned by `tune`.
pub async fn burrow(tune: impl FnOnce(&mut Config)) -> Burrow {
    let dir = tempfile::tempdir().expect("tempdir");
    let overlay = dir.path().join("overlay");
    std::fs::create_dir_all(&overlay).expect("overlay");
    let mut config = Config {
        overlay: Some(overlay),
        ..Config::default()
    };
    tune(&mut config);
    let app = AppState::start(config).await.expect("start");
    let router = clapier::router(app.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .expect("serve");
    });
    Burrow { addr, app, dir }
}

#[derive(Debug)]
pub struct Answer {
    pub status: u16,
    pub head: String,
    pub body: Vec<u8>,
}

impl Answer {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap_or(serde_json::Value::Null)
    }
    pub fn code(&self) -> String {
        self.json()["code"].as_str().unwrap_or_default().to_string()
    }
    /// The session token a `Set-Cookie` carries, if any.
    pub fn cookie(&self) -> Option<String> {
        self.head.lines().find_map(|l| {
            let l = l.to_ascii_lowercase();
            let v = l.strip_prefix("set-cookie: ")?;
            let (_, rest) = v.split_once('=')?;
            let token = rest.split(';').next()?;
            (!token.is_empty()).then(|| token.to_string())
        })
    }
}

/// One request, as raw HTTP/1.0: what the rabbit speaks, and enough for
/// the API.
pub async fn send(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, String)],
    body: &[u8],
) -> Answer {
    let mut req = format!("{method} {path} HTTP/1.0\r\n");
    if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
        req.push_str(&format!("host: {addr}\r\n"));
    }
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if !body.is_empty() || matches!(method, "POST" | "PUT") {
        req.push_str(&format!("content-length: {}\r\n", body.len()));
    }
    req.push_str("\r\n");
    let mut bytes = req.into_bytes();
    bytes.extend_from_slice(body);
    let raw = tokio::task::spawn_blocking(move || {
        let mut sock = std::net::TcpStream::connect(addr).expect("connect");
        sock.write_all(&bytes).expect("send");
        let mut buf = Vec::new();
        sock.read_to_end(&mut buf).expect("read");
        buf
    })
    .await
    .expect("join");
    let end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("end of headers");
    let head = String::from_utf8_lossy(&raw[..end]).into_owned();
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    Answer {
        status,
        head,
        body: raw[end + 4..].to_vec(),
    }
}

/// Someone at a browser: their cookie and CSRF token once signed in.
#[derive(Clone, Default)]
pub struct Person {
    pub cookie: Option<String>,
    pub csrf: Option<String>,
}

impl Person {
    fn headers(&self, json: bool) -> Vec<(&'static str, String)> {
        let mut h = Vec::new();
        if let Some(c) = &self.cookie {
            h.push(("cookie", format!("clapier={c}")));
        }
        if let Some(c) = &self.csrf {
            h.push(("x-clapier-csrf", c.clone()));
        }
        if json {
            h.push(("content-type", "application/json".to_string()));
        }
        h
    }

    pub async fn get(&self, b: &Burrow, path: &str) -> Answer {
        send(b.addr, "GET", path, &self.headers(false), b"").await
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
            &self.headers(true),
            body.to_string().as_bytes(),
        )
        .await
    }

    pub async fn put(&self, b: &Burrow, path: &str, bytes: &[u8]) -> Answer {
        let mut h = self.headers(false);
        h.push(("content-type", "application/octet-stream".to_string()));
        send(b.addr, "PUT", path, &h, bytes).await
    }

    /// Takes the cookie an answer set, and asks the session its CSRF token.
    pub async fn signed(mut self, b: &Burrow, answer: &Answer) -> Self {
        self.cookie = answer.cookie();
        assert!(
            self.cookie.is_some(),
            "no session opened: {} {}",
            answer.status,
            answer.text()
        );
        self.csrf = None;
        let s = self.get(b, "/api/session").await.json();
        self.csrf = s["csrf"].as_str().map(str::to_string);
        self
    }
}

/// The first account, with a password (from this machine: a home clapier).
pub async fn set_up(b: &Burrow, login: &str) -> Person {
    let a = Person::default()
        .call(
            b,
            "POST",
            "/api/setup",
            serde_json::json!({ "login": login, "password": "carotte des bois" }),
        )
        .await;
    assert_eq!(a.status, 200, "{}", a.text());
    Person::default().signed(b, &a).await
}

/// Another account, through an invitation to the clapier.
pub async fn invited(b: &Burrow, admin: &Person, login: &str) -> Person {
    let inv = admin
        .call(b, "POST", "/api/clapier/invitations", serde_json::json!({}))
        .await;
    assert_eq!(inv.status, 200, "{}", inv.text());
    let token = inv.json()["token"].as_str().expect("token").to_string();
    let a = Person::default()
        .call(
            b,
            "POST",
            "/api/register",
            serde_json::json!({ "login": login, "password": "carotte des champs", "invitation": token }),
        )
        .await;
    assert_eq!(a.status, 200, "{}", a.text());
    Person::default().signed(b, &a).await
}

/// The household a person owns (their first).
pub async fn household(b: &Burrow, p: &Person) -> String {
    p.get(b, "/api/session").await.json()["households"][0]["id"]
        .as_str()
        .expect("a household")
        .to_string()
}

/// A rabbit calling, as at its boot: the fleet learns it.
pub async fn rabbit_calls(b: &Burrow, mac: &str) {
    send(
        b.addr,
        "GET",
        &format!("/vl/bc.jsp?v=0.0.0.13&m={mac}"),
        &[],
        b"",
    )
    .await;
}

/// A stand-in rabbit's control port: answers every order `ok`, and keeps
/// what it was told.
pub struct ControlPort {
    pub port: u16,
    pub heard: Arc<Mutex<Vec<String>>>,
}

pub fn control_port() -> ControlPort {
    let sock = std::net::UdpSocket::bind("127.0.0.1:0").expect("udp");
    let port = sock.local_addr().expect("addr").port();
    let heard = Arc::new(Mutex::new(Vec::new()));
    let kept = heard.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 512];
        while let Ok((n, from)) = sock.recv_from(&mut buf) {
            let line = String::from_utf8_lossy(&buf[..n]).into_owned();
            kept.lock()
                .unwrap()
                .push(line.trim_start_matches("grn1 ").to_string());
            let _ = sock.send_to(b"ok", from);
        }
    });
    ControlPort { port, heard }
}

/// Owns `mac` for `household`, as a claim would (tests of the wall do
/// not need the lights).
pub async fn give(b: &Burrow, mac: &str, household: &str) {
    let h = clapier_accounts::Id::parse(household).expect("id");
    let mut d = b.app.store.write().await.expect("write");
    d.claim(mac, &h, None).await.expect("claim");
    d.commit().await.expect("commit");
}

/// An account as the store has it, by its login.
pub async fn account(b: &Burrow, login: &str) -> Option<clapier_accounts::Account> {
    b.app
        .store
        .read()
        .await
        .expect("read")
        .by_login(login)
        .await
        .expect("account")
}

/// The whole audit trail.
pub async fn audit(b: &Burrow) -> Vec<clapier_accounts::audit::Entry> {
    b.app
        .store
        .read()
        .await
        .expect("read")
        .audit_entries(None)
        .await
        .expect("audit")
}

/// Whether somebody owns `mac`.
pub async fn owned(b: &Burrow, mac: &str) -> bool {
    b.app
        .store
        .read()
        .await
        .expect("read")
        .ownership(mac)
        .await
        .expect("ownership")
        .is_some()
}
