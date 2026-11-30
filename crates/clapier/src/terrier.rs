//! The terrier in the burrow: the route a rabbit calls to open its line
//! (`GET /vl/terrier`, upgraded to `terrier/1`), what the server does
//! with what the lines bring up, and where the lines meet the accounts:
//! the rabbits' keys are theirs, issued by a claim and handed over on
//! the line that proved it. The protocol and the lines themselves live
//! in `clapier-terrier`; `docs/terrier.md` is the reference.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::{
    body::Body,
    extract::{ConnectInfo, Request, State},
    http::{StatusCode, Uri, header},
    response::Response,
};
use clapier_accounts::store::Store;
use clapier_terrier::{Event, Hub, Key, Keyring, call, line};
use tokio::sync::mpsc;
use tracing::info;

use crate::AppState;

/// The burrow's side of the lines: the hub, the events it raises until
/// [`follow`] takes them, and the last thing each rabbit said.
pub struct Terrier {
    pub hub: Arc<Hub>,
    events: Mutex<Option<mpsc::Receiver<Event>>>,
    said: Mutex<HashMap<String, (Instant, String)>>,
}

impl Terrier {
    pub fn new(config: clapier_terrier::Config, keyring: Arc<dyn Keyring>) -> Self {
        let (hub, events) = Hub::new(config, keyring);
        Terrier {
            hub,
            events: Mutex::new(Some(events)),
            said: Mutex::new(HashMap::new()),
        }
    }

    /// What a rabbit last said over its line, and when.
    pub fn last_said(&self, mac: &str) -> Option<(Instant, String)> {
        self.said.lock().expect("said").get(mac).cloned()
    }
}

/// The rabbits' keys are the accounts': issued when a rabbit is claimed
/// (`Db::claim`), destroyed when it is let go. The lines read them and
/// never make one; they read them from the store's memory
/// (`Store::rabbit_key`), refreshed at each committed claim or release:
/// no query on the path of a rabbit's call.
pub struct StoreKeyring(pub Arc<Store>);

fn key_of(store: &Store, mac: &str) -> Option<Key> {
    store.rabbit_key(mac).and_then(|k| Key::from_hex(&k.secret))
}

impl Keyring for StoreKeyring {
    fn key(&self, mac: &str) -> Option<Key> {
        key_of(&self.0, mac)
    }

    /// The rabbit confirmed the key it was handed: still the one the
    /// accounts hold (a release meanwhile would have destroyed it).
    fn store(&self, mac: &str, key: &Key) -> std::io::Result<()> {
        if self.key(mac).as_ref() == Some(key) {
            Ok(())
        } else {
            Err(std::io::Error::other("the key changed meanwhile"))
        }
    }

    fn forget(&self, _mac: &str) -> std::io::Result<()> {
        Ok(())
    }

    fn mints(&self) -> bool {
        false
    }
}

fn refused(status: u16, reason: &str, retry_after: Option<u16>) -> Response {
    let mut r = Response::builder()
        .status(StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST))
        .header(header::CONTENT_TYPE, "text/plain")
        .header(header::CONNECTION, "close");
    if let Some(s) = retry_after {
        r = r.header(header::RETRY_AFTER, s.to_string());
    }
    r.body(Body::from(format!("{reason}\n")))
        .expect("static response")
}

/// `GET /vl/terrier`: a rabbit calls. Admitted, it gets `101` and its
/// line runs on its own task; refused, it gets a status and, when it
/// should wait, how long. The caller is counted by its address as the
/// accounts see it (behind the hosted proxy, its `X-Forwarded-For`).
pub async fn call_in(
    State(app): State<Arc<AppState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    mut req: Request,
) -> Response {
    let headers = req.headers();
    let upgrade = headers.get(header::UPGRADE).and_then(|v| v.to_str().ok());
    let connection_upgrade = headers
        .get(header::CONNECTION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(',')
                .any(|t| t.trim().eq_ignore_ascii_case("upgrade"))
        });
    let from = SocketAddr::new(crate::access::client_ip(&app, peer.ip(), headers), 0);
    let call = match call::parse(req.uri().query().unwrap_or(""), upgrade, connection_upgrade) {
        Ok(call) => call,
        Err(why) => return refused(400, why.reason(), None),
    };
    let mac = call.mac.clone();
    let admission = match app.terrier.hub.admit(call, from) {
        Ok(a) => a,
        Err(r) => {
            info!("🐰 {mac} call from {from} refused: {}", r.reason());
            return refused(r.status(), r.reason(), r.retry_after());
        }
    };
    let upgraded = hyper::upgrade::on(&mut req);
    tokio::spawn(async move {
        match upgraded.await {
            Ok(io) => line::serve(hyper_util::rt::TokioIo::new(io), admission).await,
            Err(e) => info!("🐰 {mac} call from {from}: upgrade failed: {e}"),
        }
    });
    Response::builder()
        .status(StatusCode::SWITCHING_PROTOCOLS)
        .header(header::CONNECTION, "upgrade")
        .header(header::UPGRADE, clapier_terrier::PROTOCOL)
        .body(Body::empty())
        .expect("static response")
}

/// What the lines bring up, into the fleet register, the claims and the
/// log, for as long as clapier runs. Taken once.
pub async fn follow(app: Arc<AppState>) {
    let Some(mut events) = app.terrier.events.lock().expect("events").take() else {
        return;
    };
    while let Some(event) = events.recv().await {
        let now = Instant::now();
        match event {
            Event::Up { mac, peer, .. } => app.fleet.seen_http(&mac, peer.ip(), false, now),
            Event::Pulse { peer, line, .. } => {
                if let Some(pulse) = clapier_fleet::parse_pulse(&line) {
                    app.fleet.pulse(peer.ip(), pulse, now);
                }
            }
            Event::Said { mac, text } => {
                info!("🐰 {mac}: {text}");
                // a press, for a claim by the button that waits for one
                if text == "button click"
                    && let Some(ip) = app.terrier.hub.line(&mac).map(|l| l.peer.ip())
                {
                    crate::claim::pressed(&app, &mac, ip).await;
                }
                let mut said = app.terrier.said.lock().expect("said");
                // bounded by the fleet: one entry per rabbit that has a line
                if said.len() < 100_000 || said.contains_key(&mac) {
                    said.insert(mac, (now, text));
                }
            }
            Event::Keyed { mac, key_id } => info!("🐰 {mac} keeps its key ({key_id})"),
            Event::Down { .. } => {}
        }
    }
}

/// The rabbit just proved on its line is handed its key, the one its
/// claim issued, over that very line. A rabbit with no line up gets it
/// at its next call where this clapier trusts first contact (home); a
/// hosted one is claimed again.
pub fn hand_key(app: &AppState, mac: &str) {
    if let Some(key) = key_of(&app.store, mac)
        && app.terrier.hub.give_key(mac, key).is_err()
    {
        info!("🐰 {mac}: no line to hand its key over now");
    }
}

/// Before a rabbit is let go, while its keyed line still holds: it is
/// told to forget its key, so that it is nobody's on the line too.
pub async fn before_release(app: &AppState, mac: &str) {
    if app.terrier.hub.line(mac).is_some_and(|l| l.keyed) {
        let _ = app
            .terrier
            .hub
            .order(mac, "unpair", Duration::from_secs(3))
            .await;
    }
}

/// Whether the `t` of a rabbit's fetch is the ticket its key gives it
/// (`Key::ticket`): what stands for the rabbit where its MAC alone used
/// to (anyone can read a MAC under a rabbit).
pub fn ticket_ok(app: &AppState, mac: &str, uri: &Uri) -> bool {
    let Some(t) = uri
        .query()
        .and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("t=")))
    else {
        return false;
    };
    key_of(&app.store, mac).is_some_and(|k| {
        let want = k.ticket();
        // in constant time: the ticket is a credential
        want.len() == t.len()
            && want
                .bytes()
                .zip(t.bytes())
                .fold(0u8, |acc, (a, b)| acc | (a ^ b))
                == 0
    })
}

/// The line of a rabbit, for the web app.
#[derive(serde::Serialize)]
pub struct LineInfo {
    /// Seconds the line has been up.
    pub up_s: u64,
    /// Both sides proved the rabbit's key at this call.
    pub keyed: bool,
    /// What it last said over the line, and how long ago.
    pub said: Option<String>,
    pub said_s: Option<u64>,
}

pub fn line_info(app: &AppState, mac: &str) -> Option<LineInfo> {
    let line = app.terrier.hub.line(mac)?;
    let said = app.terrier.last_said(mac);
    Some(LineInfo {
        up_s: line.since.elapsed().as_secs(),
        keyed: line.keyed,
        said_s: said.as_ref().map(|(at, _)| at.elapsed().as_secs()),
        said: said.map(|(_, text)| text),
    })
}
