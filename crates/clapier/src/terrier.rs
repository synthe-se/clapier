//! The terrier in the burrow: the route a rabbit calls to open its line
//! (`GET /vl/terrier`, upgraded to `terrier/1`), and what the server
//! does with what the lines bring up. The protocol and the lines
//! themselves live in `clapier-terrier`; `docs/terrier.md` is the
//! reference.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use axum::{
    body::Body,
    extract::{ConnectInfo, Request, State},
    http::{StatusCode, header},
    response::Response,
};
use clapier_terrier::{Event, Hub, Keyring, call, line};
use tokio::sync::mpsc;
use tracing::info;

use crate::AppState;

/// The burrow's side of the lines: the hub, the events it raises until
/// [`follow`] takes them, and the last thing each rabbit said.
pub struct Terrier {
    pub hub: Arc<Hub>,
    events: Mutex<Option<mpsc::Receiver<Event>>>,
    said: Mutex<HashMap<String, (Instant, String)>>,
    /// Behind a reverse proxy, the caller is the proxy's last
    /// `X-Forwarded-For`, not the socket's peer (`--behind-proxy`).
    pub behind_proxy: bool,
}

impl Terrier {
    pub fn new(
        config: clapier_terrier::Config,
        keyring: Arc<dyn Keyring>,
        behind_proxy: bool,
    ) -> Self {
        let (hub, events) = Hub::new(config, keyring);
        Terrier {
            hub,
            events: Mutex::new(Some(events)),
            said: Mutex::new(HashMap::new()),
            behind_proxy,
        }
    }

    /// What a rabbit last said over its line, and when.
    pub fn last_said(&self, mac: &str) -> Option<(Instant, String)> {
        self.said.lock().expect("said").get(mac).cloned()
    }
}

/// The keyring of a burrow: in the overlay when there is one (beside
/// each rabbit's name), else in memory for as long as clapier runs.
pub fn keyring(overlay: Option<&std::path::Path>) -> Arc<dyn Keyring> {
    match overlay {
        Some(dir) => Arc::new(clapier_terrier::DirKeyring::new(dir)),
        None => Arc::new(clapier_terrier::MemKeyring::default()),
    }
}

fn caller(behind_proxy: bool, headers: &axum::http::HeaderMap, peer: SocketAddr) -> SocketAddr {
    if !behind_proxy {
        return peer;
    }
    headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.rsplit(',').next())
        .and_then(|ip| ip.trim().parse::<IpAddr>().ok())
        .map(|ip| SocketAddr::new(ip, 0))
        .unwrap_or(peer)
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
/// should wait, how long.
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
    let from = caller(app.terrier.behind_proxy, headers, peer);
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

/// What the lines bring up, into the fleet register and the log, for
/// as long as clapier runs. Taken once.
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
                let mut said = app.terrier.said.lock().expect("said");
                // bounded by the fleet: one entry per rabbit that has a line
                if said.len() < 100_000 || said.contains_key(&mac) {
                    said.insert(mac, (now, text));
                }
            }
            Event::Keyed { mac, key_id } => info!("🐰 {mac} keeps key {key_id}"),
            Event::Down { .. } => {}
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn behind_a_proxy_the_caller_is_its_last_forwarded_address() {
        let peer: SocketAddr = "10.0.0.2:5000".parse().unwrap();
        let mut h = axum::http::HeaderMap::new();
        h.insert(
            "x-forwarded-for",
            "198.51.100.7, 203.0.113.9".parse().unwrap(),
        );
        assert_eq!(caller(true, &h, peer).ip().to_string(), "203.0.113.9");
        assert_eq!(caller(false, &h, peer), peer);
        h.insert("x-forwarded-for", "not an address".parse().unwrap());
        assert_eq!(caller(true, &h, peer), peer);
    }
}
