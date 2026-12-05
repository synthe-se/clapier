//! The line in the burrow: the route a rabbit calls to open its line
//! (`GET /vl/line`, upgraded to `clapier/1`), what the server does
//! with what the lines bring up, and where the lines meet the accounts:
//! the rabbits' keys are theirs, issued by a claim and handed over on
//! the line that proved it. The protocol and the lines themselves live
//! in `clapier-line`; `docs/line.md` is the reference.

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
use clapier_line::hub::Mode;
use clapier_line::{Event, Hub, Key, Keyring, call, session};
use tokio::sync::mpsc;
use tracing::info;

use crate::AppState;

/// The burrow's side of the lines: the hub, the events it raises until
/// [`follow`] takes them, and the last thing each rabbit said.
pub struct Lines {
    pub hub: Arc<Hub>,
    /// The port of the line over TLS, once its listener runs.
    pub tls_port: std::sync::OnceLock<u16>,
    /// The server's own keys: the line's TLS key, the bytecode's.
    pub keys: crate::keys::Keys,
    /// Rabbits let go while away, and the key they still hold: they are
    /// told to forget it at their next call (`forget_later`).
    pub forgetting: Arc<Forgetting>,
    events: Mutex<Option<mpsc::Receiver<Event>>>,
    said: Mutex<HashMap<String, (Instant, String)>>,
    /// MACs two callers held open lines for, from two addresses, and
    /// since when (`CONTESTED_FOR`): nothing on an open line tells the
    /// rabbit from someone calling in its name, so neither is believed.
    contested: Mutex<HashMap<String, Instant>>,
}

/// How long a MAC two open lines disputed stays unclaimable by its
/// button or its colours, and is given no key on first contact.
pub const CONTESTED_FOR: Duration = Duration::from_secs(15 * 60);

/// The path a call may come by besides `/vl/...`: `/vl/c/<token>/...`,
/// the server field a person's phone wrote into the rabbit's setup page
/// with a claim token in it (`claim_token.rs`). The router takes the
/// token out of the path and leaves it on the request as this.
#[derive(Clone, Debug)]
pub struct Via(pub String);

/// Marks every request of the line's TLS port (`rabbit_router`): a line
/// upgraded from one runs inside TLS.
#[derive(Clone, Copy)]
pub struct OverTls;

impl Lines {
    pub fn new(
        config: clapier_line::Config,
        store: Arc<Store>,
        keys: crate::keys::Keys,
        state: Option<&std::path::Path>,
    ) -> Self {
        let forgetting = Arc::new(Forgetting::open(state.map(|s| s.join("keys/forget"))));
        let keyring = Arc::new(StoreKeyring(store, forgetting.clone()));
        let (hub, events) = Hub::new(config, keyring);
        Lines {
            hub,
            tls_port: std::sync::OnceLock::new(),
            keys,
            forgetting,
            events: Mutex::new(Some(events)),
            said: Mutex::new(HashMap::new()),
            contested: Mutex::new(HashMap::new()),
        }
    }

    /// Two open lines disputed `mac` lately (`CONTESTED_FOR`).
    pub fn contested(&self, mac: &str) -> bool {
        let mut c = self.contested.lock().expect("contested");
        c.retain(|_, at| at.elapsed() < CONTESTED_FOR);
        c.contains_key(mac)
    }

    fn contest(&self, mac: &str) {
        let mut c = self.contested.lock().expect("contested");
        c.retain(|_, at| at.elapsed() < CONTESTED_FOR);
        // bounded by the lines: one entry per MAC two lines disputed lately
        if c.len() < 100_000 || c.contains_key(mac) {
            c.insert(mac.to_string(), Instant::now());
        }
    }

    /// What a rabbit last said over its line, and when.
    pub fn last_said(&self, mac: &str) -> Option<(Instant, String)> {
        self.said.lock().expect("said").get(mac).cloned()
    }
}

/// Keys of rabbits let go while they were away, kept until the rabbit
/// calls once more with it and is told to forget it. One line per
/// rabbit in `state/keys/forget` (`<mac> <key hex>`), owner-only.
pub struct Forgetting {
    path: Option<std::path::PathBuf>,
    keys: Mutex<HashMap<String, Key>>,
}

impl Forgetting {
    fn open(path: Option<std::path::PathBuf>) -> Forgetting {
        let keys = path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|text| {
                text.lines()
                    .filter_map(|l| {
                        let (mac, key) = l.split_once(' ')?;
                        (call::mac_of(mac)?.0 == mac).then_some(())?;
                        Some((mac.to_string(), Key::from_hex(key)?))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Forgetting {
            path,
            keys: Mutex::new(keys),
        }
    }

    fn save(&self, keys: &HashMap<String, Key>) {
        let Some(path) = &self.path else { return };
        let text: String = keys
            .iter()
            .map(|(mac, k)| format!("{mac} {}\n", k.to_hex()))
            .collect();
        let write = || -> std::io::Result<()> {
            std::fs::create_dir_all(path.parent().expect("a folder"))?;
            let tmp = path.with_extension("tmp");
            let mut opts = std::fs::OpenOptions::new();
            opts.write(true).create(true).truncate(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
            std::io::Write::write_all(&mut opts.open(&tmp)?, text.as_bytes())?;
            std::fs::rename(tmp, path)
        };
        if let Err(e) = write() {
            tracing::warn!("keys to forget not kept: {e}");
        }
    }

    pub fn add(&self, mac: &str, key: Key) {
        let mut keys = self.keys.lock().expect("forgetting");
        keys.insert(mac.to_string(), key);
        self.save(&keys);
    }

    pub fn done(&self, mac: &str) {
        let mut keys = self.keys.lock().expect("forgetting");
        if keys.remove(mac).is_some() {
            self.save(&keys);
        }
    }

    pub fn get(&self, mac: &str) -> Option<Key> {
        self.keys.lock().expect("forgetting").get(mac).cloned()
    }
}

/// The rabbits' keys are the accounts': issued when a rabbit is claimed
/// (`Db::claim`), destroyed when it is let go. The lines read them and
/// never make one; they read them from the store's memory
/// (`Store::rabbit_key`), refreshed at each committed claim or release:
/// no query on the path of a rabbit's call. A rabbit let go while away keeps its old key for the
/// line until it has been told to forget it (`Forgetting`).
pub struct StoreKeyring(pub Arc<Store>, pub Arc<Forgetting>);

fn key_of(store: &Store, mac: &str) -> Option<Key> {
    store.rabbit_key(mac).and_then(|k| Key::from_hex(&k.secret))
}

impl Keyring for StoreKeyring {
    fn key(&self, mac: &str) -> Option<Key> {
        key_of(&self.0, mac).or_else(|| self.1.get(mac))
    }

    /// The rabbit confirmed the key it was handed: still the one the
    /// accounts hold (a release meanwhile would have destroyed it).
    fn store(&self, mac: &str, key: &Key) -> std::io::Result<()> {
        if key_of(&self.0, mac).as_ref() == Some(key) {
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

/// `GET /vl/line`: a rabbit calls. Admitted, it gets `101` and its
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
    let mut admission = match app.line.hub.admit(call, from) {
        Ok(a) => a,
        Err(r) => {
            info!("🐰 {mac} call from {from} refused: {}", r.reason());
            return refused(r.status(), r.reason(), r.retry_after());
        }
    };
    admission.via = req.extensions().get::<Via>().map(|v| v.0.clone());
    admission.tls = req.extensions().get::<OverTls>().is_some();
    // First contact (home only): an owned rabbit calling without its key
    // is given it back only from the home network, by a caller no other
    // open line disputes. From anywhere else, it takes a claim (a token,
    // or its button at home): a MAC alone proves nothing.
    if let Mode::Open {
        offer: Some(_),
        stale,
    } = admission.mode
        && !first_contact_ok(&app, &mac, from)
    {
        info!("🐰 {mac} calls from {from} without its key: not handed it there");
        admission.mode = Mode::Open { offer: None, stale };
    }
    let upgraded = hyper::upgrade::on(&mut req);
    tokio::spawn(async move {
        match upgraded.await {
            Ok(io) => session::serve(hyper_util::rt::TokioIo::new(io), admission).await,
            Err(e) => info!("🐰 {mac} call from {from}: upgrade failed: {e}"),
        }
    });
    Response::builder()
        .status(StatusCode::SWITCHING_PROTOCOLS)
        .header(header::CONNECTION, "upgrade")
        .header(header::UPGRADE, clapier_line::PROTOCOL)
        .body(Body::empty())
        .expect("static response")
}

/// Whether a key may go back on first contact to `mac` calling from
/// `from` without it: a caller on the home network (a private address,
/// where the LAN's control port already obeys anyone), whose MAC no two
/// open lines dispute now or lately.
fn first_contact_ok(app: &AppState, mac: &str, from: SocketAddr) -> bool {
    crate::access::is_local(from.ip())
        && !app.line.contested(mac)
        && app
            .line
            .hub
            .line(mac)
            .is_none_or(|l| l.keyed || l.peer.ip() == from.ip())
}

/// What the lines bring up, into the fleet register, the claims and the
/// log, for as long as clapier runs. Taken once.
pub async fn follow(app: Arc<AppState>) {
    let Some(mut events) = app.line.events.lock().expect("events").take() else {
        return;
    };
    while let Some(event) = events.recv().await {
        let now = Instant::now();
        match event {
            Event::Up {
                mac,
                peer,
                keyed,
                id,
                via,
                replaced,
                ..
            } => {
                // Two open lines in one name, from two addresses: one is
                // not the rabbit, and nothing on an open line says which.
                if !keyed
                    && let Some(old) = &replaced
                    && !old.keyed
                    && old.peer.ip() != peer.ip()
                {
                    tracing::warn!(
                        "🐰 {mac}: two open lines in its name, from {} then {}: unclaimable for {} min",
                        old.peer.ip(),
                        peer.ip(),
                        CONTESTED_FOR.as_secs() / 60
                    );
                    app.line.contest(&mac);
                    let (app, mac) = (app.clone(), mac.clone());
                    tokio::spawn(async move {
                        app.audit(
                            clapier_accounts::audit::Entry::new("rabbit.line_contested")
                                .rabbit(&mac)
                                .ip(peer.ip()),
                        )
                        .await;
                    });
                }
                app.fleet.seen_http(&mac, peer.ip(), false, now);
                // its own line: a hold on its head talks, if it has a partner
                if keyed {
                    crate::messages::tell_talk(&app, &mac, true);
                }
                // a call with a claim token in its path: perhaps the
                // rabbit a person set up, come to be claimed
                if let Some(token) = via {
                    let app = app.clone();
                    let mac = mac.clone();
                    tokio::spawn(async move {
                        crate::claim_token::line_up(&app, &mac, id, keyed, &token).await;
                    });
                }
                // let go while away, it proved the old key: forget it now
                if keyed
                    && key_of(&app.store, &mac).is_none()
                    && app.line.forgetting.get(&mac).is_some()
                {
                    let app = app.clone();
                    tokio::spawn(async move {
                        if let Ok(reply) = app
                            .line
                            .hub
                            .order(&mac, "unpair", Duration::from_secs(8))
                            .await
                            && reply.starts_with("ok")
                        {
                            info!("🐰 {mac}, let go while away, forgot its key");
                            app.line.forgetting.done(&mac);
                        }
                    });
                }
            }
            Event::Pulse { mac, peer, line } => {
                // a line speaks for the MAC it was opened for, never for
                // another its pulse would name
                if let Some(mut pulse) = clapier_fleet::parse_pulse(&line) {
                    pulse.mac = Some(mac);
                    app.fleet.pulse(peer.ip(), pulse, now);
                }
            }
            // a voice from the rabbit's head, for its partner
            Event::Voice {
                mac,
                id,
                rate,
                adpcm,
            } => {
                let app = app.clone();
                tokio::spawn(async move {
                    crate::messages::from_rabbit(&app, &mac, id, rate, adpcm).await;
                });
            }
            Event::Said { mac, text } => {
                // its log lines are many and anyone's on an open line: kept
                // out of the server's own log unless asked for
                if text.starts_with("log ") {
                    tracing::debug!("🐰 {mac}: {text}");
                } else {
                    info!("🐰 {mac}: {text}");
                }
                // ears a hand moved: perhaps a partner to follow them. Said
                // on a keyed line only: on an open one anyone may say it in
                // the rabbit's name, and would move its partner's ears
                if let Some(pose) = text.strip_prefix("ears ")
                    && app.line.hub.line(&mac).is_some_and(|l| l.keyed)
                {
                    crate::partners::heard(&app, &mac, pose).await;
                }
                // A press said as an event proves nothing: anyone may hold
                // an open line in a rabbit's name and say it. A claim by the
                // button waits for the answer to its own `claim` order, on
                // the very line it went out on (claim.rs).
                let mut said = app.line.said.lock().expect("said");
                // bounded by the fleet: one entry per rabbit that has a line
                if said.len() < 100_000 || said.contains_key(&mac) {
                    said.insert(mac, (now, text));
                }
            }
            Event::Keyed { mac, key_id } => {
                info!("🐰 {mac} keeps its key ({key_id})");
                app.claim_tokens.keyed(&mac);
            }
            Event::Down { .. } => {}
        }
    }
}

/// The rabbit just proved on line `id` is handed its key, the one its
/// claim issued, over that very line and no other: refused (`false`)
/// once that line is gone or another took over, whoever holds the MAC
/// now. A rabbit with no line up gets it at its next call where this
/// clapier trusts first contact (home, from the LAN); a hosted one is
/// claimed again.
pub fn hand_key_on(app: &AppState, mac: &str, id: u64) -> bool {
    app.line.forgetting.done(mac);
    let Some(key) = key_of(&app.store, mac) else {
        return false;
    };
    if app.line.hub.give_key_on(mac, id, key).is_err() {
        info!("🐰 {mac}: the line that proved it is gone, no key handed over");
        return false;
    }
    true
}

/// Before a rabbit is let go: told over its keyed line to forget its
/// key, so that it is nobody's on the line too. Away (or not keyed now),
/// its key is kept aside, and it is told at its next call.
pub async fn before_release(app: &AppState, mac: &str) {
    let told = app.line.hub.line(mac).is_some_and(|l| l.keyed)
        && app
            .line
            .hub
            .order(mac, "unpair", Duration::from_secs(3))
            .await
            .is_ok_and(|r| r.starts_with("ok"));
    if !told && let Some(key) = key_of(&app.store, mac) {
        app.line.forgetting.add(mac, key);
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
    /// It runs inside TLS (the rabbit was given this server's pin).
    pub tls: bool,
    /// What it last said over the line, and how long ago.
    pub said: Option<String>,
    pub said_s: Option<u64>,
}

pub fn line_info(app: &AppState, mac: &str) -> Option<LineInfo> {
    let line = app.line.hub.line(mac)?;
    let said = app.line.last_said(mac);
    Some(LineInfo {
        up_s: line.since.elapsed().as_secs(),
        keyed: line.keyed,
        tls: line.tls,
        said_s: said.as_ref().map(|(at, _)| at.elapsed().as_secs()),
        said: said.map(|(_, text)| text),
    })
}

/// What a rabbit is given at setup to trust this clapier.
#[derive(serde::Serialize, Debug)]
pub struct Trust {
    /// SHA-256 of the line key's SubjectPublicKeyInfo, hex: what the
    /// rabbit pins for the line over TLS.
    pub line_pin: String,
    /// The port of the line over TLS; `None` while it is off.
    pub line_tls_port: Option<u16>,
    /// The bytecode key, an uncompressed P-256 point in hex: a boot that
    /// knows it refuses a `bc.jsp` it did not sign.
    pub bytecode_key: String,
}

pub fn trust(app: &AppState) -> Trust {
    Trust {
        line_pin: app.line.keys.line.pin(),
        line_tls_port: app.line.tls_port.get().copied(),
        bytecode_key: clapier_line::auth::hex(app.line.keys.signer.key.public()),
    }
}
