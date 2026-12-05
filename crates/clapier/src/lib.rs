//! Composition of the burrow: state, router, request recording.
//!
//! The pieces live in their own crates - `clapier-vl` speaks the rabbit's
//! dialect, `clapier-journal` remembers requests, `clapier-pages` renders
//! for humans. This crate only wires them together.

pub mod access;
pub mod accounts;
pub mod adpcm;
pub mod brain;
pub mod claim;
pub mod claim_token;
pub mod conns;
pub mod firmware;
pub mod households;
pub mod keys;
pub mod leave;
pub mod line;
pub mod line_tls;
pub mod mail;
pub mod messages;
pub mod orders;
pub mod partners;
pub mod passkeys;
pub mod relations;
pub mod services;
pub mod signing;
pub mod wake;

use std::{
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    body::Body,
    extract::{ConnectInfo, Path, Query, State},
    http::{HeaderMap, Method, StatusCode, Uri, header},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use clapier_accounts::{Id, limits::Limiter, store::Store};
use clapier_fleet::Fleet;
use clapier_journal::{Hit, Journal};
use clapier_pages as pages;
use clapier_vl::ContentTree;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tracing::info;

use access::Signed;

/// Number of requests kept for the status page.
const HISTORY: usize = 200;

/// Who may open an account here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Registration {
    /// Anybody may open an account (with a household of their own).
    Open,
    /// Only through an invitation: into a household, or to the clapier.
    Invite,
}

/// How a clapier is run. One program: at home, the defaults; hosted for
/// many households, `--hosted` and a public origin.
#[derive(Clone)]
pub struct Config {
    pub base: Option<PathBuf>,
    pub overlay: Option<PathBuf>,
    pub rabbit: Option<IpAddr>,
    pub garenne: Option<PathBuf>,
    pub advertise: Option<String>,
    /// Where accounts are kept; `None` keeps them in memory (tests).
    pub state: Option<PathBuf>,
    /// Many households over the internet, behind an HTTPS proxy.
    pub hosted: bool,
    /// `https://clapier.example`: the relying party of passkeys, the
    /// origin of every link sent by mail, the only origin trusted.
    pub public_origin: Option<String>,
    /// Passwords as a way in (a plain-HTTP home clapier cannot have
    /// passkeys); off by default when hosted.
    pub passwords: bool,
    pub registration: Registration,
    /// Every account gives an address (hosted).
    pub email_required: bool,
    /// What a household may keep (sounds, firmware images), in bytes.
    pub quota: Option<u64>,
    /// The rabbits' control port (UDP); tests move it.
    pub ctl_port: u16,
    pub mailer: Option<Arc<dyn mail::Mailer>>,
    /// The lines rabbits open home (docs/line.md). Its pairing is
    /// set from `hosted`: first contact at home, claims only hosted.
    pub lines: clapier_line::Config,
    /// How long a claim token waits for its rabbit (`claim_token.rs`).
    pub claim_token_ttl: Duration,
    /// What rabbits do by themselves: the weather's source, the voice.
    pub services: services::Config,
    /// LAME's command, which makes a voice message the rabbit's MP3
    /// (`messages.rs`); `None`, or a LAME that does not run: no voice.
    pub lame: Option<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            base: None,
            overlay: None,
            rabbit: None,
            garenne: None,
            advertise: None,
            state: None,
            hosted: false,
            public_origin: None,
            passwords: true,
            registration: Registration::Invite,
            email_required: false,
            quota: None,
            ctl_port: 9998,
            mailer: None,
            lines: clapier_line::Config::default(),
            claim_token_ttl: claim_token::TOKEN_TTL,
            services: services::Config::default(),
            lame: None,
        }
    }
}

pub struct AppState {
    pub tree: ContentTree,
    pub rabbit: Option<IpAddr>,
    pub fleet: Fleet,
    /// The garenne bytecode to install for rabbits whose burrow has no
    /// bc.jsp yet (the adoption); unset turns adoption off.
    pub garenne: Option<PathBuf>,
    /// The server field a new rabbit is given (`--advertise`, already
    /// checked: `IP[:PORT]/vl`); unset, the web app's setup page works
    /// it out from the browser's own way here.
    pub advertise: Option<String>,
    /// Behind an `Arc`: the lines' keyring reads the rabbits' keys there.
    pub store: Arc<Store>,
    pub limits: Limiter,
    pub hosted: bool,
    pub public_origin: Option<String>,
    pub passwords: bool,
    pub registration: Registration,
    pub email_required: bool,
    pub quota: Option<u64>,
    pub ctl_port: u16,
    pub passkeys: Option<passkeys::Passkeys>,
    pub mailer: Option<Arc<dyn mail::Mailer>>,
    /// Asked of the first visitor of a hosted clapier (printed at start).
    pub setup_code: Option<String>,
    pub claims: claim::Claims,
    /// The claim tokens under way: the proof of presence on the internet.
    pub claim_tokens: claim_token::Tokens,
    /// Argon2 takes 19 MiB a hash: two at a time at most.
    pub hashing: tokio::sync::Semaphore,
    /// The lines rabbits open to this burrow (`docs/line.md`).
    pub line: line::Lines,
    /// Sleep hours, the weather, the voice (`services/`).
    pub services: services::Services,
    /// The program key's signed set (`signing.rs`).
    pub signing: signing::Signing,
    /// Pairs in motion: who was moved by its partner, the last moves.
    pub partners: partners::Partners,
    /// What makes a voice message the rabbit's MP3, when there is LAME.
    pub messages: messages::Encoder,
    /// The web app's shell, its links made whole from `public_origin`.
    shell: axum::body::Bytes,
    started: Instant,
    journal: Journal,
}

impl AppState {
    /// A burrow with accounts in memory: for tests and tools.
    pub async fn new(
        base: Option<PathBuf>,
        overlay: Option<PathBuf>,
        rabbit: Option<IpAddr>,
        garenne: Option<PathBuf>,
    ) -> Arc<Self> {
        Self::start(Config {
            base,
            overlay,
            rabbit,
            garenne,
            ..Config::default()
        })
        .await
        .expect("a burrow in memory always starts")
    }

    /// The burrow as configured, its accounts opened (checked, brought up
    /// to date, the JSON state of before imported) from the state folder.
    pub async fn start(config: Config) -> anyhow::Result<Arc<Self>> {
        let store = Arc::new(match &config.state {
            Some(dir) => Store::open(dir).await?,
            None => Store::memory().await,
        });
        let passkeys = match &config.public_origin {
            Some(origin) => match passkeys::Passkeys::new(origin) {
                Ok(p) => Some(p),
                Err(why) => {
                    tracing::warn!("passkeys off: {why}");
                    None
                }
            },
            None => None,
        };
        let empty = store
            .read()
            .await
            .map_err(|e| anyhow::anyhow!("{e:?}"))?
            .accounts_empty()
            .await
            .map_err(|e| anyhow::anyhow!("{e:?}"))?;
        let setup_code = (config.hosted && empty).then(|| {
            let raw = clapier_accounts::secret::hex(&clapier_accounts::secret::random::<5>());
            format!("{}-{}", &raw[..5], &raw[5..])
        });
        let line_keys = keys::Keys::open(config.state.as_deref())?;
        let public_origin = config
            .public_origin
            .map(|o| o.trim_end_matches('/').to_string());
        let lines = line::Lines::new(
            clapier_line::Config {
                pairing: if config.hosted {
                    clapier_line::Pairing::Claim
                } else {
                    clapier_line::Pairing::FirstContact
                },
                ..config.lines
            },
            store.clone(),
            line_keys,
            config.state.as_deref(),
        );
        // the fleet forgets the oldest of what anyone may name, never an
        // owned rabbit nor one holding a line
        let (owned, hub) = (store.clone(), lines.hub.clone());
        let fleet = Fleet::with(
            clapier_fleet::CAP,
            Box::new(move |mac| owned.rabbit_key(mac).is_some() || hub.is_up(mac)),
        );
        let app = Arc::new(Self {
            shell: pages::shell(public_origin.as_deref()).into(),
            tree: ContentTree {
                base: config.base,
                overlay: config.overlay,
            },
            rabbit: config.rabbit,
            fleet,
            garenne: config.garenne,
            advertise: config.advertise,
            store: store.clone(),
            limits: Limiter::new(),
            hosted: config.hosted,
            public_origin,
            passwords: config.passwords,
            registration: config.registration,
            email_required: config.email_required,
            quota: config.quota,
            ctl_port: config.ctl_port,
            passkeys,
            mailer: config.mailer,
            setup_code,
            claims: claim::Claims::default(),
            claim_tokens: claim_token::Tokens::new(config.claim_token_ttl),
            hashing: tokio::sync::Semaphore::new(2),
            line: lines,
            services: services::Services::new(&config.services).await,
            signing: signing::Signing::default(),
            partners: partners::Partners::default(),
            messages: messages::Encoder::detect(config.lame).await,
            started: Instant::now(),
            journal: Journal::new(HISTORY),
        });
        // the operator's builds and images, signed before anything is served
        // (signing.rs): serving then only reads
        if let Err(e) = signing::refresh(&app).await {
            tracing::error!("{e:#}");
        }
        Ok(app)
    }

    /// The features this clapier offers beyond the gestures every clapier
    /// has, by name, as `GET /api/session` tells the page: the landing
    /// shows those listed as there, the others as coming. `sleep` (sleep
    /// and wake hours) and `pairing` (ears paired, two rabbits of a
    /// household or of two) always; `weather` (the weather on its belly)
    /// unless it was turned off; `voice` (text read aloud, a talking
    /// clock) when this clapier found its Piper, a voice and LAME.
    pub fn features(&self) -> Vec<&'static str> {
        let mut features = vec!["sleep"];
        if self.services.weather.is_some() {
            features.push("weather");
        }
        if self.services.voice.is_some() {
            features.push("voice");
        }
        features.push("pairing");
        features
    }

    /// Cookies a browser only sends back over HTTPS.
    pub fn secure_cookies(&self) -> bool {
        self.public_origin
            .as_deref()
            .is_some_and(|o| o.starts_with("https://"))
    }

    /// Mail can be sent, with links that lead somewhere.
    pub fn mail_ready(&self) -> bool {
        self.mailer.is_some() && self.public_origin.is_some()
    }

    /// Records a line of the audit trail; a trail that will not take it
    /// is said in the log, never a reason to refuse.
    pub async fn audit(&self, entry: clapier_accounts::audit::Entry) {
        if let Err(e) = self.store.audit(entry).await {
            tracing::warn!("audit trail not written: {e:?}");
        }
    }

    /// The hourly chores: what has expired forgotten (sessions, links,
    /// invitations, audit lines past a year) and, where an address is
    /// required, accounts made with one never verified removed after two
    /// days, with their files.
    pub async fn keep_house(&self) {
        let done = async {
            let mut d = self.store.write().await?;
            d.prune().await?;
            // only where an address is required (a hosted clapier): at
            // home an address is a convenience, never a reason to forget
            let removed = if self.email_required {
                d.purge_unverified().await?
            } else {
                Default::default()
            };
            d.commit().await?;
            Ok::<_, clapier_accounts::store::Fail>(removed)
        }
        .await;
        match done {
            Ok(removed) => {
                if !removed.households.is_empty() || !removed.rabbits.is_empty() {
                    info!(
                        "{} household(s) of never verified accounts removed",
                        removed.households.len()
                    );
                }
                leave::clean(self, &removed).await;
            }
            Err(e) => tracing::warn!("housekeeping failed: {e:?}"),
        }
        // the database's own routine: space back, statistics, the log emptied
        match self.store.maintain().await {
            Ok(m) => info!(
                "accounts database: {} page(s) freed, {} free left, {} KiB, log {}",
                m.freed_pages,
                m.free_pages,
                m.size_bytes / 1024,
                if m.checkpointed {
                    "emptied"
                } else {
                    "busy, next time"
                }
            ),
            Err(e) => tracing::warn!("accounts database maintenance failed: {e:?}"),
        }
    }

    /// Sends a message in the background: what asked for it is answered
    /// at once, and a mail server that fails is said in the log only
    /// (never the message nor its link).
    pub fn send_mail(&self, message: mail::Message) {
        let Some(mailer) = self.mailer.clone() else {
            return;
        };
        tokio::spawn(async move {
            match mailer.send(&message).await {
                Ok(()) => info!("mail sent: {}", message.subject),
                Err(e) => tracing::warn!("mail not sent ({}): {e}", message.subject),
            }
        });
    }
}

/// A name fits on a tile: a word or two, no control characters.
pub const NAME_MAX: usize = 32;

/// The rabbit's name, kept in its burrow (`rabbits/<mac>/name`) so it
/// travels with the overlay like everything else about the rabbit.
fn name_path(overlay: &std::path::Path, mac: &str) -> PathBuf {
    overlay.join("rabbits").join(mac).join("name")
}

/// Where a rabbit's ears stand when they are up: the two positions its
/// status reports then, in its order. No two rabbits agree on where
/// their encoder's zero points, nor do the two ears of one.
fn ears_up_path(overlay: &std::path::Path, mac: &str) -> PathBuf {
    overlay.join("rabbits").join(mac).join("ears-up")
}

fn read_ears_up(overlay: &std::path::Path, mac: &str) -> Option<[u8; 2]> {
    let text = std::fs::read_to_string(ears_up_path(overlay, mac)).ok()?;
    let (a, b) = text.lines().next()?.trim().split_once(',')?;
    let up = [a.parse().ok()?, b.parse().ok()?];
    up.iter().all(|&p| p <= 16).then_some(up)
}

#[derive(serde::Deserialize)]
pub struct EarsRequest {
    mac: String,
    /// The status' two positions with both ears up; `null` forgets them.
    up: Option<[u8; 2]>,
}

async fn api_ears(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Json(req): Json<EarsRequest>,
) -> Result<StatusCode, ApiError> {
    if !mac_ok(&req.mac) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "bad_mac"));
    }
    me.rabbit(&app, &req.mac).await?;
    if req.up.is_some_and(|up| up.iter().any(|&p| p > 16)) {
        return Err(Refusal::Ears.into());
    }
    let Some(overlay) = app.tree.overlay.clone() else {
        return Err(ApiError::new(StatusCode::CONFLICT, "no_overlay"));
    };
    let path = ears_up_path(&overlay, &req.mac);
    let written = match req.up {
        None => match tokio::fs::remove_file(&path).await {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
        Some([a, b]) => {
            let dir = path.parent().expect("ears have a burrow").to_path_buf();
            let tmp = dir.join(".ears-up.tmp");
            async {
                tokio::fs::create_dir_all(&dir).await?;
                tokio::fs::write(&tmp, format!("{a},{b}\n")).await?;
                tokio::fs::rename(&tmp, &path).await
            }
            .await
        }
    };
    written
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "ears_failed"))
}

fn read_name(overlay: &std::path::Path, mac: &str) -> Option<String> {
    let text = std::fs::read_to_string(name_path(overlay, mac)).ok()?;
    let name = text.lines().next()?.trim();
    (!name.is_empty()).then(|| name.chars().take(NAME_MAX).collect())
}

/// A name as typed, made fit to keep: trimmed, one line, bounded. Empty
/// means "forget the name".
pub fn vet_name(raw: &str) -> Result<String, &'static str> {
    let name = raw.trim();
    if name.chars().count() > NAME_MAX {
        return Err("name_length");
    }
    if name.chars().any(char::is_control) {
        return Err("name_chars");
    }
    Ok(name.to_string())
}

/// Ask a rabbit its `/status` page, in its own dialect: HTTP/1.0, read
/// until the connection closes.
async fn fetch_status(ip: IpAddr) -> anyhow::Result<String> {
    let exchange = async {
        let mut sock = tokio::net::TcpStream::connect((ip, 80)).await?;
        sock.write_all(b"GET /status HTTP/1.0\r\n\r\n").await?;
        let mut buf = Vec::new();
        sock.read_to_end(&mut buf).await?;
        let text = String::from_utf8_lossy(&buf).into_owned();
        Ok(text
            .split_once("\r\n\r\n")
            .map(|(_, body)| body.to_string())
            .unwrap_or_default())
    };
    tokio::time::timeout(Duration::from_secs(8), exchange).await?
}

/// Enrich the fleet with each named rabbit's status, forever, over its
/// line or from its HTTP port on the LAN (`orders::status`). One LAN
/// rabbit at a time and a gentle cadence: the radio is shared and the
/// dashboard is a guest on it; lines, each to its own rabbit, a few
/// dozen at a time.
pub async fn poll_statuses(app: Arc<AppState>, every: Duration) {
    let lines = Arc::new(tokio::sync::Semaphore::new(64));
    loop {
        tokio::time::sleep(every).await;
        let targets: Vec<(String, IpAddr)> = app
            .fleet
            .snapshot()
            .iter()
            .filter_map(|r| Some((r.mac.clone()?, r.ip)))
            .collect();
        for (mac, ip) in targets {
            if app.line.hub.is_up(&mac) {
                let (app, lines) = (app.clone(), lines.clone());
                tokio::spawn(async move {
                    let _turn = lines.acquire().await;
                    if let Some(body) = orders::status(&app, &mac, ip).await {
                        app.fleet.status_of(
                            &mac,
                            clapier_fleet::parse_status(&body),
                            Instant::now(),
                        );
                    }
                });
            } else if let Some(body) = orders::status(&app, &mac, ip).await {
                app.fleet
                    .status_of(&mac, clapier_fleet::parse_status(&body), Instant::now());
            }
        }
    }
}

/// One command over the rabbit's UDP control port, reply awaited.
pub async fn ctl_send(ip: IpAddr, cmd: &str) -> anyhow::Result<String> {
    ctl_send_to(ip, 9998, cmd).await
}

/// The same, on another port (a stand-in rabbit in a test).
pub async fn ctl_send_to(ip: IpAddr, port: u16, cmd: &str) -> anyhow::Result<String> {
    let bind: IpAddr = if ip.is_loopback() {
        IpAddr::from([127, 0, 0, 1])
    } else {
        IpAddr::from([0, 0, 0, 0])
    };
    let sock = tokio::net::UdpSocket::bind((bind, 0)).await?;
    // Broadcast targets are legal here, like the Python tool allowed.
    socket2::SockRef::from(&sock).set_broadcast(true)?;
    sock.send_to(format!("grn1 {cmd}").as_bytes(), (ip, port))
        .await?;
    let mut buf = [0u8; 2048];
    let (n, _) = tokio::time::timeout(Duration::from_secs(3), sock.recv_from(&mut buf)).await??;
    Ok(String::from_utf8_lossy(&buf[..n]).into_owned())
}

/// **The one way an order reaches a rabbit.** Every gesture, the claim's
/// colours included, goes through here, after the caller decided the
/// person may (or, for a claim, that the rabbit is nobody's): over the
/// rabbit's line when it holds one up, else its control port when it
/// lives on a private network (`orders::send`).
pub async fn order(app: &AppState, mac: &str, cmd: &str) -> Result<String, ApiError> {
    orders::send(app, mac, cmd).await.map_err(|why| match why {
        orders::NoReply::Unreachable => ApiError::new(StatusCode::CONFLICT, "rabbit_away"),
        orders::NoReply::Silent => ApiError::new(StatusCode::GATEWAY_TIMEOUT, "no_reply"),
    })
}

/// Why the gate refused a command. The web app words each one itself
/// (`code` is the contract), in the person's language.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    Empty,
    VolFloor,
    VolNumber,
    Ears,
    NotAllowed,
}

impl Refusal {
    pub fn code(&self) -> &'static str {
        match self {
            Refusal::Empty => "cmd_empty",
            Refusal::VolFloor => "vol_floor",
            Refusal::VolNumber => "vol_number",
            Refusal::Ears => "ears_range",
            Refusal::NotAllowed => "cmd_not_allowed",
        }
    }
}

/// The pilot's gate: only commands a button should reach, with their
/// arguments bounded. The volume floor is not a style choice: below 40
/// the amplifier's draw has already crashed a supply and wedged the
/// radio.
pub fn vet_ctl(cmd: &str) -> Result<String, Refusal> {
    let words: Vec<&str> = cmd.split_whitespace().collect();
    match words.as_slice() {
        [] => Err(Refusal::Empty),
        [verb @ ("ping" | "dance" | "reboot" | "stop" | "conf" | "heap" | "fetch")] => {
            Ok((*verb).to_string())
        }
        ["vol", n] => match n.parse::<u32>() {
            Ok(n) if (40..=254).contains(&n) => Ok(format!("vol {n}")),
            Ok(_) => Err(Refusal::VolFloor),
            Err(_) => Err(Refusal::VolNumber),
        },
        ["color", c] if c.len() == 6 && c.chars().all(|ch| ch.is_ascii_hexdigit()) => {
            Ok(format!("color {c}"))
        }
        ["led", i, c]
            if i.len() == 1
                && ('0'..='4').contains(&i.chars().next().unwrap_or('9'))
                && c.len() == 6
                && c.chars().all(|ch| ch.is_ascii_hexdigit()) =>
        {
            Ok(format!("led {i} {c}"))
        }
        ["ears", a, b] => match (a.parse::<u32>(), b.parse::<u32>()) {
            (Ok(a), Ok(b)) if a <= 16 && b <= 16 => Ok(format!("ears {a} {b}")),
            _ => Err(Refusal::Ears),
        },
        [verb @ ("chor" | "play"), path]
            if path.starts_with("/vl/") && !path.contains("..") && path.len() < 128 =>
        {
            Ok(format!("{verb} {path}"))
        }
        // A firmware over the air: garenne fetches it from this clapier
        // and refuses to write anything it cannot verify, so the gate
        // only keeps the request well formed.
        [verb @ ("fw" | "fwcheck"), path, len, sum]
            if path.starts_with("/vl/")
                && !path.contains("..")
                && path.len() < 96
                && len
                    .parse::<u32>()
                    .is_ok_and(|n| (0x1000..=0x1F000).contains(&n))
                && sum.len() == 8
                && sum.chars().all(|c| c.is_ascii_hexdigit()) =>
        {
            Ok(format!("{verb} {path} {len} {sum}"))
        }
        // Moving house: the rabbit itself checks that the new clapier
        // serves its bytecode before it rewrites anything, so the gate
        // only keeps the shape garenne can find its way back from.
        ["server", url] if server_url_ok(url) => Ok(format!("server {url}")),
        _ => Err(Refusal::NotAllowed),
    }
}

/// `ip[:port][/path]`, 40 characters at most: the config sector's
/// server field, which garenne reads back without DNS.
fn server_url_ok(url: &str) -> bool {
    let (hostport, path) = match url.find('/') {
        Some(i) => url.split_at(i),
        None => (url, ""),
    };
    let (host, port) = match hostport.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (hostport, None),
    };
    url.len() <= 40
        && (host.parse::<std::net::Ipv4Addr>().is_ok() || wake::host_name_ok(host))
        && port.is_none_or(|p| p.parse::<u16>().is_ok_and(|p| p != 0))
        && path.chars().all(|c| c.is_ascii_graphic())
}

fn mac_ok(mac: &str) -> bool {
    mac.len() == 12
        && mac
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_lets_buttons_through() {
        assert_eq!(vet_ctl("ping"), Ok("ping".to_string()));
        assert_eq!(vet_ctl("  dance  "), Ok("dance".to_string()));
        assert_eq!(vet_ctl("vol 40"), Ok("vol 40".to_string()));
        assert_eq!(vet_ctl("color 7c5cff"), Ok("color 7c5cff".to_string()));
        assert_eq!(vet_ctl("ears 8 8"), Ok("ears 8 8".to_string()));
        assert_eq!(
            vet_ctl("chor /vl/config/chor/taichi.chor"),
            Ok("chor /vl/config/chor/taichi.chor".to_string())
        );
    }

    #[test]
    fn the_gate_lets_a_rabbit_move_house() {
        assert_eq!(
            vet_ctl("server 192.168.1.10/vl"),
            Ok("server 192.168.1.10/vl".to_string())
        );
        assert_eq!(
            vet_ctl("server 192.168.1.103:80/vl/"),
            Ok("server 192.168.1.103:80/vl/".to_string())
        );
        assert_eq!(
            vet_ctl("server clapier.example.org/vl"),
            Ok("server clapier.example.org/vl".to_string())
        );
        for refused in [
            "server clapier.local/vl",
            "server 300.1.2.3/vl",
            "server 192.168.1.10:0/vl",
            "server 192.168.1.10:http/vl",
            "server 192.168.100.100:8080/a/very/long/path/vl/",
            "server",
        ] {
            assert_eq!(vet_ctl(refused), Err(Refusal::NotAllowed), "{refused}");
        }
    }

    #[test]
    fn the_gate_lets_a_firmware_through_whole() {
        assert_eq!(
            vet_ctl("fwcheck /vl/fw/nab.bin 106744 11e60398"),
            Ok("fwcheck /vl/fw/nab.bin 106744 11e60398".to_string())
        );
        for refused in [
            "fw /etc/nab.bin 106744 11e60398",
            "fw /vl/fw/nab.bin 126977 11e60398",
            "fw /vl/fw/nab.bin 106744 398",
            "fw /vl/fw/nab.bin",
        ] {
            assert_eq!(vet_ctl(refused), Err(Refusal::NotAllowed), "{refused}");
        }
    }

    #[test]
    fn sounds_are_kept_under_plain_names() {
        assert_eq!(sound_name("Bonjour.mp3").as_deref(), Some("Bonjour.mp3"));
        assert_eq!(sound_name("C:\\x\\chime").as_deref(), Some("chime.mp3"));
        assert_eq!(
            sound_name("../../etc/passwd.mp3").as_deref(),
            Some("passwd.mp3")
        );
        assert_eq!(sound_name("my song.mp3"), None);
        assert_eq!(sound_name(".mp3"), None);
        assert!(looks_like_mp3(b"ID3\x04\x00"));
        assert!(looks_like_mp3(&[0xFF, 0xFB, 0x90, 0x00, 0x00]));
        assert!(!looks_like_mp3(b"RIFF....WAVE"));
        // what the library lists must pass the gate as a play verb
        assert_eq!(
            vet_ctl("play /vl/sound/Bonjour.mp3"),
            Ok("play /vl/sound/Bonjour.mp3".to_string())
        );
    }

    #[test]
    fn the_gate_remembers_the_supply() {
        assert_eq!(vet_ctl("vol 39"), Err(Refusal::VolFloor));
        assert_eq!(vet_ctl("vol 0"), Err(Refusal::VolFloor));
    }

    #[test]
    fn the_gate_stops_everything_else() {
        assert!(vet_ctl("").is_err());
        assert!(vet_ctl("log 0").is_err());
        assert!(vet_ctl("reassoc").is_err());
        assert!(vet_ctl("chor /etc/passwd").is_err());
        assert!(vet_ctl("chor /vl/../secret").is_err());
        assert!(vet_ctl("ears 99 0").is_err());
        assert!(vet_ctl("color zzzzzz").is_err());
    }

    #[test]
    fn names_are_one_short_line() {
        assert_eq!(vet_name("  Garen \n"), Ok("Garen".to_string()));
        assert_eq!(vet_name(""), Ok(String::new()));
        assert_eq!(vet_name("Ga\tren"), Err("name_chars"));
        assert_eq!(vet_name(&"a".repeat(33)), Err("name_length"));
    }

    #[test]
    fn macs_are_twelve_lowercase_hex() {
        assert!(mac_ok("0019db9c2815"));
        assert!(!mac_ok("0019DB9C2815"));
        assert!(!mac_ok("0019db9c28"));
        assert!(!mac_ok("0019db9c28xy"));
    }
}

/// The log channel is shared: the ad-hoc listener scripts want the same
/// broadcast datagrams clapier does. SO_REUSEPORT makes the port a
/// party line instead of a fight - every bound socket receives each
/// broadcast (they also set it).
pub fn log_socket(port: u16) -> std::io::Result<tokio::net::UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    // Windows has no SO_REUSEPORT; the party line stays a unix affair and
    // the fleet listener simply owns the port there.
    #[cfg(unix)]
    sock.set_reuse_port(true)?;
    sock.set_nonblocking(true)?;
    sock.bind(&SocketAddr::from(([0, 0, 0, 0], port)).into())?;
    tokio::net::UdpSocket::from_std(sock.into())
}

/// Bind the log port, then prove the socket actually hears: on macOS a
/// SO_REUSEPORT join races the dying previous instance's socket, the
/// kernel's group steering freezes on the corpse, and the survivor
/// stays deaf to broadcasts while looking perfectly bound. The roll
/// call catches it: send ourselves a datagram, and rebind until it
/// arrives.
async fn log_socket_verified(port: u16) -> std::io::Result<tokio::net::UdpSocket> {
    for attempt in 1..=5u32 {
        let sock = log_socket(port)?;
        // The probe must be a broadcast: a deaf socket still receives
        // unicast, which fooled the first version of this roll call.
        // Success is any datagram at all - the probe looping back, or a
        // rabbit's own two-second pulse.
        let probe = tokio::net::UdpSocket::bind(("0.0.0.0", 0)).await?;
        socket2::SockRef::from(&probe).set_broadcast(true)?;
        let _ = probe
            .send_to(b"clapier roll call", ("255.255.255.255", port))
            .await;
        let mut buf = [0u8; 64];
        match tokio::time::timeout(Duration::from_millis(2500), sock.recv_from(&mut buf)).await {
            Ok(Ok(_)) => return Ok(sock),
            _ => {
                tracing::warn!("udp {port} bound but deaf (attempt {attempt}), rebinding");
                drop(sock);
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        }
    }
    // Last try is returned unverified rather than giving up the port.
    log_socket(port)
}

/// Feeds the fleet register from the rabbits' UDP log channel. The
/// channel is broadcast on the LAN, so hearing every rabbit only takes
/// joining the port. Non-pulse chatter (`button: click`, reassoc
/// traces) is left to the human listener scripts.
pub async fn listen_pulses(app: Arc<AppState>, port: u16) {
    if app.hosted {
        // anyone on the internet can send a datagram saying anything: a
        // pulse naming any MAC, a press
        tracing::warn!("hosted: the LAN's log channel (udp {port}) is not heard");
        return;
    }
    let sock = match log_socket_verified(port).await {
        Ok(sock) => sock,
        Err(err) => {
            tracing::warn!("cannot hear pulses, udp {port} unavailable: {err}");
            return;
        }
    };
    info!("hearing pulses on udp {port}");
    let mut buf = [0u8; 512];
    loop {
        let (n, src) = match sock.recv_from(&mut buf).await {
            Ok(received) => received,
            Err(err) => {
                tracing::warn!("pulse listener stopped: {err}");
                return;
            }
        };
        let line = String::from_utf8_lossy(&buf[..n]);
        if let Some(pulse) = clapier_fleet::parse_pulse(&line) {
            app.fleet.pulse(src.ip(), pulse, Instant::now());
        } else if line.trim() == "button: click" {
            // a press on a rabbit's head: perhaps the proof a claim waits for
            claim::button_pressed(&app, src.ip()).await;
        } else if let Some(pose) = line.trim().strip_prefix("ears: ") {
            // ears a hand moved: perhaps a partner to follow them
            partners::heard_on_lan(&app, src.ip(), pose).await;
        }
    }
}

pub fn router(app: Arc<AppState>) -> Router {
    Router::new()
        // The web app lives at the root, its files under /assets and its
        // JSON under /api: rabbits only ever ask under /vl. The addresses
        // of before (/_clapier and all below) lead home.
        // signed out on a hosted clapier, / is what clapier is (the
        // landing), also at /about for anyone: the only pages for search
        // engines
        .route("/", get(web_landing))
        .route("/about", get(web_landing))
        // the door has an address of its own, to be linked to
        .route("/signin", get(web_shell))
        .route("/register", get(web_shell))
        // the setup page has an address of its own, to be linked to
        .route("/wake", get(web_shell))
        // the person's own pages, and the doors a link opens (the token
        // rides in the address's fragment: never sent here, never logged)
        .route("/account", get(web_shell))
        .route("/household", get(web_shell))
        .route("/friends", get(web_shell))
        .route("/join", get(web_shell))
        .route("/verify", get(web_shell))
        .route("/recover", get(web_shell))
        .route("/sw.js", get(service_worker))
        .route("/health", get(|| async { "ok" }))
        .route("/api/status", get(api_status))
        // a rabbit calls home: its line, upgraded from this request
        .route(clapier_line::PATH, get(line::call_in))
        // the same, and all its fetches, with a claim token in the path
        // its setup page was given (claim_token.rs)
        .route("/vl/c/{*rest}", axum::routing::any(via_token))
        .route("/api/wake", get(api_wake))
        .route("/api/wake/lapin.sim", get(api_wake_sim))
        .route("/api/ctl", post(api_ctl))
        .route("/api/dance", post(api_dance))
        .route("/api/name", post(api_name))
        .route("/api/ears", post(api_ears))
        .route("/api/firmware", post(api_firmware))
        .route(
            "/api/firmware/{name}",
            axum::routing::put(api_firmware_upload).delete(api_firmware_delete),
        )
        .route(
            "/api/sound/{name}",
            axum::routing::put(api_sound_upload)
                .delete(api_sound_delete)
                .layer(axum::extract::DefaultBodyLimit::max(2 * SOUND_MAX)),
        )
        .route("/api/rabbits/{mac}/release", post(leave::api_release))
        .merge(accounts::routes())
        .merge(households::routes())
        .merge(claim::routes())
        .merge(claim_token::routes())
        .merge(leave::routes())
        .merge(services::routes())
        .merge(partners::routes())
        .merge(messages::routes())
        .merge(relations::routes())
        .route("/assets/{*path}", get(web_asset))
        .route("/_clapier", get(|| async { Redirect::permanent("/") }))
        .route("/_clapier/", get(|| async { Redirect::permanent("/") }))
        .route(
            "/_clapier/{*path}",
            get(|| async { Redirect::permanent("/") }),
        )
        .fallback(serve_content)
        .with_state(app)
}

/// What the line's TLS port serves: what a rabbit asks of its clapier,
/// and nothing else. Its call (`/vl/line`, upgraded) and its files under
/// `/vl/`, as the plain port serves them, by the path its setup page was
/// given too (`/vl/c/<token>/...`); no web app, no `/api`.
pub fn rabbit_router(app: Arc<AppState>) -> Router {
    Router::new()
        .route(clapier_line::PATH, get(line::call_in))
        .route("/vl/c/{*rest}", get(via_token))
        .route("/vl/{*path}", get(serve_content))
        .fallback(|| async { StatusCode::NOT_FOUND })
        .layer(axum::Extension(line::OverTls))
        .with_state(app)
}

/// The web app's policy: our own scripts only (the theme is read before
/// first paint by a file, not an inline script), inline styles allowed
/// for the floating menus' positions, nothing framed. Nothing is sent
/// away but to a rabbit in setup mode, which always answers at
/// 192.168.0.1 on its own network: the setup page sends it lapin and
/// the home Wi-Fi from there, and nowhere else.
pub const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
img-src 'self' data:; font-src 'self'; connect-src 'self' http://192.168.0.1; \
frame-ancestors 'none'; base-uri 'none'; form-action 'self' http://192.168.0.1; object-src 'none'";

fn web_response(asset: pages::Asset) -> Response {
    web_page(asset.mime, asset.immutable, Body::from(asset.bytes))
}

fn web_page(mime: &'static str, immutable: bool, body: Body) -> Response {
    let cache = if immutable {
        "public, max-age=31536000, immutable"
    } else {
        // the shell names the current build's files: always asked again
        "no-cache"
    };
    Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::CACHE_CONTROL, cache)
        .header(header::CONTENT_SECURITY_POLICY, CSP)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::REFERRER_POLICY, "no-referrer")
        .body(body)
        .expect("static response")
}

/// The landing: what clapier is, for anyone, search engines included.
async fn web_landing(State(app): State<Arc<AppState>>) -> Response {
    web_page(
        "text/html; charset=utf-8",
        false,
        Body::from(app.shell.clone()),
    )
}

/// Every other page of the web app: a person's own, or a door. Nothing
/// there for a search engine to keep.
async fn web_shell(State(app): State<Arc<AppState>>) -> Response {
    let mut page = web_landing(State(app)).await;
    page.headers_mut().insert(
        header::HeaderName::from_static("x-robots-tag"),
        header::HeaderValue::from_static("noindex"),
    );
    page
}

/// The setup page's service worker, at the root so that it may keep
/// `/wake` for a phone that reloads it away from home (browsers only
/// run one on HTTPS or on this machine).
async fn service_worker() -> Response {
    match pages::asset("sw.js") {
        Some(asset) => web_response(pages::Asset {
            immutable: false,
            ..asset
        }),
        None => (StatusCode::NOT_FOUND, "not found").into_response(),
    }
}

/// What the setup page carries away before the phone leaves home.
#[derive(serde::Serialize)]
pub struct WakeView {
    /// The newest lapin of the burrow; `None` when it holds none.
    lapin: Option<wake::Lapin>,
    /// The server field to give a new rabbit; `None` when it cannot be
    /// known from here (the page then asks for it).
    server: Option<String>,
    /// How `server` was found: `flag`, `host` or `route`.
    server_from: Option<wake::Source>,
    /// The burrow has an overlay to keep images in.
    overlay: bool,
    /// A new rabbit gets garenne at its first call (`--garenne`).
    adoption: bool,
    /// A clapier on the internet: a new rabbit is claimed by the claim
    /// token its server field carries, and by nothing else
    /// (`claim_token.rs`); the page does not begin without one.
    hosted: bool,
    /// What a new rabbit is given to trust this clapier (docs/line.md):
    /// the setup page hands it over with the Wi-Fi and the server.
    trust: line::Trust,
}

/// The lapin the wake page offers: the tribe's only, the operator's own
/// (the `--lapin` given at start, or put in `common/vl/fw`), the images
/// clapier signs. Never a household's: a member could otherwise have
/// another member's wake flow write their file into a new rabbit, and
/// hand it the home Wi-Fi.
async fn tribe_lapin(app: &AppState) -> Option<(wake::Lapin, Vec<u8>)> {
    let overlay = app.tree.overlay.clone()?;
    tokio::task::spawn_blocking(move || wake::newest_lapin(&overlay))
        .await
        .ok()
        .flatten()
}

async fn api_wake(
    State(app): State<Arc<AppState>>,
    _me: Signed,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: axum::http::HeaderMap,
) -> Result<Json<WakeView>, ApiError> {
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok());
    let address = wake::server_address(app.advertise.as_deref(), host, peer.ip());
    let lapin = tribe_lapin(&app).await.map(|(lapin, _)| lapin);
    Ok(Json(WakeView {
        lapin,
        server_from: address.as_ref().map(|(_, from)| *from),
        server: address.map(|(field, _)| field),
        overlay: app.tree.overlay.is_some(),
        adoption: app.garenne.is_some() && app.tree.overlay.is_some(),
        hosted: app.hosted,
        trust: line::trust(&app),
    }))
}

/// The newest lapin as the rabbit's update page takes it: a `.sim`.
async fn api_wake_sim(State(app): State<Arc<AppState>>, _me: Signed) -> Result<Response, ApiError> {
    if app.tree.overlay.is_none() {
        return Err(ApiError::new(StatusCode::CONFLICT, "no_overlay"));
    }
    let Some((lapin, bin)) = tribe_lapin(&app).await else {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "no_lapin"));
    };
    let file = match &lapin.version {
        Some(version) => format!("lapin-{version}.sim"),
        None => lapin.name.replace(".bin", ".sim"),
    };
    // signed as every image clapier hands (firmware.rs): the update page
    // writes the trailer after the image, where nothing reads it
    let served = signing::signed(&app, keys::FIRMWARE, &bin)
        .await
        .map_err(|e| {
            tracing::error!("firmware not signed: {e:#}");
            ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "fw_sign_failed")
        })?
        .ok_or_else(|| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "fw_sign_failed"))?;
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{file}\""),
        )
        .header(header::CACHE_CONTROL, "no-cache")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .body(Body::from(firmware::encode_sim(&served)))
        .expect("static response"))
}

async fn web_asset(Path(path): Path<String>) -> Response {
    match pages::asset(&path) {
        Some(asset) if path != "index.html" => web_response(asset),
        _ => (StatusCode::NOT_FOUND, "not found").into_response(),
    }
}

/// Every .chor the overlay can serve to `macs`, as the /vl paths the
/// rabbits ask: the tribe's, and each of these rabbits' own.
async fn chor_library(app: &AppState, macs: &[String]) -> Vec<String> {
    async fn collect(dir: PathBuf, prefix: &str, out: &mut Vec<String>) {
        if let Ok(mut entries) = tokio::fs::read_dir(dir).await {
            while let Ok(Some(entry)) = entries.next_entry().await {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.ends_with(".chor") {
                    out.push(format!("{prefix}/{name}"));
                }
            }
        }
    }
    let mut out = Vec::new();
    if let Some(overlay) = &app.tree.overlay {
        collect(
            overlay.join("common/vl/config/chor"),
            "/vl/config/chor",
            &mut out,
        )
        .await;
        for mac in macs {
            collect(
                overlay.join("rabbits").join(mac).join("vl/chor"),
                "/vl/chor",
                &mut out,
            )
            .await;
        }
    }
    out.sort();
    out.dedup();
    out
}

/// A refusal the web app words itself: a stable `code`, sometimes a
/// technical `detail` (the encoder's reason) shown as is.
pub struct ApiError {
    status: StatusCode,
    code: &'static str,
    detail: Option<String>,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str) -> Self {
        Self {
            status,
            code,
            detail: None,
        }
    }
}

impl From<clapier_accounts::store::Fail> for ApiError {
    fn from(fail: clapier_accounts::store::Fail) -> Self {
        match fail {
            clapier_accounts::store::Fail::Refused(code) => {
                Self::new(StatusCode::UNPROCESSABLE_ENTITY, code)
            }
            clapier_accounts::store::Fail::Disk => {
                Self::new(StatusCode::INTERNAL_SERVER_ERROR, "state_failed")
            }
        }
    }
}

/// A refusal from the model (a vetted name, a password too short).
impl From<&'static str> for ApiError {
    fn from(code: &'static str) -> Self {
        Self::new(StatusCode::UNPROCESSABLE_ENTITY, code)
    }
}

/// A limit reached: said with how long to wait.
pub fn too_many(wait: Duration) -> ApiError {
    ApiError {
        detail: Some(wait.as_secs().max(1).to_string()),
        ..ApiError::new(StatusCode::TOO_MANY_REQUESTS, "too_many")
    }
}

impl From<Refusal> for ApiError {
    fn from(refusal: Refusal) -> Self {
        Self::new(StatusCode::UNPROCESSABLE_ENTITY, refusal.code())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        #[derive(serde::Serialize)]
        struct Body {
            code: &'static str,
            #[serde(skip_serializing_if = "Option::is_none")]
            detail: Option<String>,
        }
        let body = Body {
            code: self.code,
            detail: self.detail,
        };
        (self.status, Json(body)).into_response()
    }
}

/// What the rabbit said back.
#[derive(serde::Serialize)]
pub struct Reply {
    reply: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bytes: Option<usize>,
}

/// A rabbit named in a request: a MAC of the right shape, owned by one
/// of the person's households. The radio is never aimed at an address.
async fn my_rabbit(
    app: &AppState,
    me: &Signed,
    mac: &str,
) -> Result<clapier_accounts::Ownership, ApiError> {
    if !mac_ok(mac) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "bad_mac"));
    }
    me.rabbit(app, mac).await
}

#[derive(serde::Deserialize)]
pub struct CtlRequest {
    mac: String,
    cmd: String,
}

/// What only a household's owners may order its rabbit, members not:
/// moving it to another server (which then serves it any bytecode, much
/// as letting it go would) and writing it a firmware, or the check before.
fn for_owners(verb: &str) -> bool {
    matches!(verb, "server" | "fw" | "fwcheck")
}

/// The orders the audit trail keeps, by the action it names them: those
/// that change where a rabbit lives or what it runs, or restart it. The
/// gestures (lights, ears, sounds, a dance) and the questions (`conf`,
/// `heap`, `ping`) are not kept.
fn audited(verb: &str) -> Option<&'static str> {
    match verb {
        "server" => Some("rabbit.moved"),
        "fw" => Some("rabbit.flashed"),
        "fwcheck" => Some("rabbit.firmware_checked"),
        "reboot" => Some("rabbit.rebooted"),
        _ => None,
    }
}

/// An order allowed to this person, and recorded when the trail keeps
/// it: who asked, before it is sent, whether the rabbit answers or not.
async fn allowed(
    app: &AppState,
    me: &Signed,
    owned: &clapier_accounts::Ownership,
    cmd: &str,
) -> Result<(), ApiError> {
    let verb = cmd.split(' ').next().unwrap_or_default();
    if for_owners(verb) {
        me.owner_of(app, &owned.household).await?;
    }
    if let Some(action) = audited(verb) {
        app.audit(
            clapier_accounts::audit::Entry::new(action)
                .account(&me.account.id)
                .household(&owned.household)
                .rabbit(&owned.mac)
                .ip(me.ip),
        )
        .await;
    }
    Ok(())
}

async fn api_ctl(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Json(req): Json<CtlRequest>,
) -> Result<Json<Reply>, ApiError> {
    let owned = my_rabbit(&app, &me, &req.mac).await?;
    let cmd = vet_ctl(&req.cmd)?;
    allowed(&app, &me, &owned, &cmd).await?;
    let reply = order(&app, &req.mac, &cmd).await?;
    Ok(Json(Reply {
        reply: Some(reply),
        bytes: None,
    }))
}

impl From<firmware::Rejected> for ApiError {
    fn from(rejected: firmware::Rejected) -> Self {
        Self::new(StatusCode::UNPROCESSABLE_ENTITY, rejected.code())
    }
}

#[derive(serde::Deserialize)]
pub struct FirmwareRequest {
    mac: String,
    /// An image's file name, as the status lists it.
    name: String,
    /// `false` has the rabbit fetch and verify, and write nothing.
    flash: bool,
}

/// Hands a rabbit one of the overlay's images: the length and checksum
/// it must find are computed from the file as it is served right now.
async fn api_firmware(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Json(req): Json<FirmwareRequest>,
) -> Result<Json<Reply>, ApiError> {
    let owned = my_rabbit(&app, &me, &req.mac).await?;
    me.owner_of(&app, &owned.household).await?;
    let Some(overlay) = app.tree.overlay.clone() else {
        return Err(ApiError::new(StatusCode::CONFLICT, "no_overlay"));
    };
    let name = firmware::listed_name(&req.name).ok_or(firmware::Rejected::Name)?;
    // the image as this rabbit will fetch it: its household's, else the tribe's
    let own = household_dir(&overlay, &owned.household)
        .join("vl/fw")
        .join(name);
    let (bin, tribe) = match tokio::fs::read(&own).await {
        Ok(bin) => (bin, false),
        Err(_) => (
            tokio::fs::read(firmware::dir(&overlay).join(name))
                .await
                .map_err(|_| ApiError::new(StatusCode::NOT_FOUND, "fw_missing"))?,
            true,
        ),
    };
    firmware::check(&bin)?;
    // as it will be served: the tribe's signed, above whatever this rabbit
    // took if it is to flash it (signing.rs); a household's as it is
    // (firmware.rs: a rabbit given the program key refuses it)
    let served = if tribe && firmware::served_from_tribe(&overlay, name, Some(&req.mac), None) {
        signing::signed(&app, keys::FIRMWARE, &bin)
            .await
            .map_err(|e| {
                tracing::error!("firmware not signed: {e:#}");
                ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "fw_sign_failed")
            })?
            .ok_or_else(|| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "fw_sign_failed"))?
    } else {
        bin
    };
    let verb = if req.flash { "fw" } else { "fwcheck" };
    let cmd = vet_ctl(&format!("{verb} {}", firmware::verb_args(name, &served)))?;
    allowed(&app, &me, &owned, &cmd).await?;
    let reply = order(&app, &req.mac, &cmd).await?;
    Ok(Json(Reply {
        reply: Some(reply),
        bytes: Some(served.len()),
    }))
}

/// A household's own files: its sounds and firmware images, served to
/// its rabbits only (`clapier_vl::respond_for`).
pub fn household_dir(overlay: &std::path::Path, household: &Id) -> PathBuf {
    overlay.join("households").join(household.as_str())
}

/// Which household an upload goes to: one the person belongs to.
#[derive(serde::Deserialize)]
pub struct ForHousehold {
    household: String,
}

async fn upload_target(
    app: &AppState,
    me: &Signed,
    q: &ForHousehold,
) -> Result<(PathBuf, Id), ApiError> {
    let household = Id::parse(&q.household)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "unknown_household"))?;
    me.role_in(app, &household).await?;
    // an open clapier's doors: what is kept on its disk comes from a proven address
    me.verified(app)?;
    let Some(overlay) = app.tree.overlay.clone() else {
        return Err(ApiError::new(StatusCode::CONFLICT, "no_overlay"));
    };
    Ok((household_dir(&overlay, &household), household))
}

/// The bytes a household keeps, in the folders quotas count.
async fn household_bytes(dir: &std::path::Path) -> u64 {
    let mut total = 0;
    for sub in ["vl/sound", "vl/fw"] {
        if let Ok(mut entries) = tokio::fs::read_dir(dir.join(sub)).await {
            while let Ok(Some(e)) = entries.next_entry().await {
                if let Ok(meta) = e.metadata().await
                    && meta.is_file()
                {
                    total += meta.len();
                }
            }
        }
    }
    total
}

/// Refuses an upload that would take a household past its quota (on a
/// hosted clapier), counting what it would replace as freed. Called in
/// the household's upload turn ([`read_upload`]), held until the upload
/// is kept: two sent together would otherwise both pass the same count.
async fn within_quota(
    app: &AppState,
    dir: &std::path::Path,
    replaced: &std::path::Path,
    adding: usize,
) -> Result<(), ApiError> {
    let Some(quota) = app.quota else {
        return Ok(());
    };
    let freed = tokio::fs::metadata(replaced)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
    if household_bytes(dir).await.saturating_sub(freed) + adding as u64 > quota {
        return Err(ApiError {
            detail: Some(quota.to_string()),
            ..ApiError::new(StatusCode::INSUFFICIENT_STORAGE, "quota")
        });
    }
    Ok(())
}

/// Uploads read at once. Each is held whole in memory until it is kept
/// (a sound, 4 MiB at most; an image, a quarter of that): 16 MiB in all,
/// whoever sends them, on a server given 512 MiB (a Raspberry Pi 1 has
/// that much in all). A fifth waits for a turn, its bytes unread. A
/// household reads one upload at a time, its others waiting unread: who
/// sends slowly holds one turn of the four, never all.
static UPLOADS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

/// Each household's upload turn, while one of its uploads is read or
/// waits to be.
type HouseholdTurns = std::sync::Mutex<std::collections::HashMap<Id, Arc<tokio::sync::Mutex<()>>>>;
static HOUSEHOLD_TURNS: std::sync::LazyLock<HouseholdTurns> =
    std::sync::LazyLock::new(Default::default);

/// An upload's turn: its household's, and one of the four.
struct UploadTurn {
    household: Id,
    mine: Option<tokio::sync::OwnedMutexGuard<()>>,
    _ours: tokio::sync::SemaphorePermit<'static>,
}

impl Drop for UploadTurn {
    fn drop(&mut self) {
        drop(self.mine.take());
        let mut turns = HOUSEHOLD_TURNS.lock().expect("upload turns");
        // nobody else holds or awaits it: forgotten
        if turns
            .get(&self.household)
            .is_some_and(|t| Arc::strong_count(t) == 1)
        {
            turns.remove(&self.household);
        }
    }
}

/// How long an upload may take to arrive, holding its turn (4 MiB at
/// 35 KB/s, a slow phone's), and how long one waits for a turn before
/// it is refused (`busy`).
const UPLOAD_TIME: Duration = Duration::from_secs(120);

/// An upload's bytes, `limit` at most (`None` beyond), read in its turn
/// (its household's, then one of the four); the turn is held until what
/// was read is kept.
pub(crate) async fn read_upload(
    household: &Id,
    body: Body,
    limit: usize,
) -> Result<(UploadTurn, Option<axum::body::Bytes>), ApiError> {
    let busy = || ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "busy");
    let wait = async {
        let mine = HOUSEHOLD_TURNS
            .lock()
            .expect("upload turns")
            .entry(household.clone())
            .or_default()
            .clone();
        let mine = mine.lock_owned().await;
        let ours = UPLOADS.acquire().await.map_err(|_| busy())?;
        Ok::<_, ApiError>(UploadTurn {
            household: household.clone(),
            mine: Some(mine),
            _ours: ours,
        })
    };
    let turn = tokio::time::timeout(UPLOAD_TIME, wait)
        .await
        .map_err(|_| busy())??;
    match tokio::time::timeout(UPLOAD_TIME, axum::body::to_bytes(body, limit)).await {
        Ok(Ok(bytes)) => Ok((turn, Some(bytes))),
        Ok(Err(e))
            if std::error::Error::source(&e)
                .is_some_and(|e| e.is::<http_body_util::LengthLimitError>()) =>
        {
            Ok((turn, None))
        }
        Ok(Err(_)) => Err(ApiError::new(StatusCode::BAD_REQUEST, "upload_broken")),
        Err(_) => Err(ApiError::new(StatusCode::REQUEST_TIMEOUT, "upload_slow")),
    }
}

/// Keeps an uploaded firmware (a `.sim`, or a raw image) where the
/// rabbits can fetch it. Nothing that is not a firmware is kept.
async fn api_firmware_upload(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path(name): Path<String>,
    Query(q): Query<ForHousehold>,
    body: Body,
) -> Result<Json<Reply>, ApiError> {
    let (home, household) = upload_target(&app, &me, &q).await?;
    let name = firmware::file_name(&name)?;
    // a `.sim` is the image in hex, framed: twice its size and a little
    let (_turn, body) = read_upload(&household, body, 2 * firmware::MAX + 64).await?;
    let bin = firmware::image(&body.ok_or(firmware::Rejected::Size)?)?;
    let dir = home.join("vl/fw");
    within_quota(&app, &home, &dir.join(&name), bin.len()).await?;
    let tmp = dir.join(format!(".{name}.tmp"));
    let written = async {
        tokio::fs::create_dir_all(&dir).await?;
        tokio::fs::write(&tmp, &bin).await?;
        tokio::fs::rename(&tmp, dir.join(&name)).await
    }
    .await;
    match written {
        Ok(()) => {
            info!("firmware kept: {name}, {} bytes", bin.len());
            Ok(Json(Reply {
                reply: Some(name),
                bytes: Some(bin.len()),
            }))
        }
        Err(_) => Err(ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "fw_keep_failed",
        )),
    }
}

/// The largest sound kept: the burrow's disk is a few megabytes of NAND.
const SOUND_MAX: usize = 4 * 1024 * 1024;

/// A path or a name a control verb carries untouched: no space, nothing
/// a URL would have to escape.
fn plain(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '/'))
}

/// The name an uploaded sound is kept under, or `None` for one the
/// overlay would not keep.
fn sound_name(upload_name: &str) -> Option<String> {
    let base = upload_name.rsplit(['/', '\\']).next().unwrap_or_default();
    let stem = base.strip_suffix(".mp3").unwrap_or(base);
    (plain(stem) && !stem.contains('/') && !stem.starts_with('.') && stem.len() <= 48)
        .then(|| format!("{stem}.mp3"))
}

/// An MP3 as the rabbit's decoder takes it: an ID3 tag or a frame sync.
fn looks_like_mp3(bytes: &[u8]) -> bool {
    bytes.starts_with(b"ID3") || (bytes.len() > 4 && bytes[0] == 0xFF && bytes[1] & 0xE0 == 0xE0)
}

/// Keeps an uploaded MP3 where every rabbit can stream it.
async fn api_sound_upload(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path(name): Path<String>,
    Query(q): Query<ForHousehold>,
    body: Body,
) -> Result<Json<Reply>, ApiError> {
    let unprocessable = |code| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, code);
    let (home, household) = upload_target(&app, &me, &q).await?;
    let name = sound_name(&name).ok_or_else(|| unprocessable("sound_name"))?;
    let (_turn, body) = read_upload(&household, body, SOUND_MAX).await?;
    let body = body.ok_or_else(|| unprocessable("sound_size"))?;
    if !looks_like_mp3(&body) {
        return Err(unprocessable("sound_shape"));
    }
    let dir = home.join("vl/sound");
    // made the rabbit's own kind of MP3 where this burrow has LAME (a song
    // as it comes from a shop does not reach a far rabbit fast enough);
    // kept as it is otherwise
    let body = if app.messages.ready() {
        tokio::fs::create_dir_all(&dir)
            .await
            .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "sound_keep_failed"))?;
        let made = app.messages.rabbit_mp3(body.into(), &dir).await;
        axum::body::Bytes::from(made.map_err(|_| unprocessable("sound_shape"))?)
    } else {
        body
    };
    within_quota(&app, &home, &dir.join(&name), body.len()).await?;
    let tmp = dir.join(format!(".{name}.tmp"));
    let written = async {
        tokio::fs::create_dir_all(&dir).await?;
        tokio::fs::write(&tmp, &body).await?;
        tokio::fs::rename(&tmp, dir.join(&name)).await
    }
    .await;
    match written {
        Ok(()) => Ok(Json(Reply {
            reply: Some(format!("/vl/sound/{name}")),
            bytes: Some(body.len()),
        })),
        Err(_) => {
            let _ = tokio::fs::remove_file(&tmp).await;
            Err(ApiError::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "sound_keep_failed",
            ))
        }
    }
}

/// Removes one of a household's sounds.
async fn api_sound_delete(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path(name): Path<String>,
    Query(q): Query<ForHousehold>,
) -> Result<StatusCode, ApiError> {
    let (home, _) = upload_target(&app, &me, &q).await?;
    let name = sound_name(&name)
        .ok_or_else(|| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "sound_name"))?;
    remove_kept(&home.join("vl/sound").join(name)).await
}

/// Removes one of a household's firmware images.
async fn api_firmware_delete(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path(name): Path<String>,
    Query(q): Query<ForHousehold>,
) -> Result<StatusCode, ApiError> {
    let (home, _) = upload_target(&app, &me, &q).await?;
    let name = firmware::listed_name(&name).ok_or(firmware::Rejected::Name)?;
    remove_kept(&home.join("vl/fw").join(name)).await
}

async fn remove_kept(path: &std::path::Path) -> Result<StatusCode, ApiError> {
    match tokio::fs::remove_file(path).await {
        Ok(()) => Ok(StatusCode::NO_CONTENT),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(ApiError::new(StatusCode::NOT_FOUND, "file_missing"))
        }
        Err(_) => Err(ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "remove_failed",
        )),
    }
}

/// A file one may play or flash, and whose it is: `None` the tribe's
/// (the operator's, shared by every household here), else a household's.
#[derive(serde::Serialize, Clone)]
pub struct Shelf<T> {
    #[serde(flatten)]
    item: T,
    household: Option<Id>,
}

/// Every .mp3 the overlay can serve under `root`, as the /vl paths the
/// rabbits ask.
async fn sound_library(root: PathBuf) -> Vec<String> {
    let mut out = Vec::new();
    for root in [root] {
        // a small tree, walked a few levels deep and no further
        let mut dirs = vec![(root, String::from("/vl"), 0u8)];
        while let Some((dir, prefix, depth)) = dirs.pop() {
            let Ok(mut entries) = tokio::fs::read_dir(&dir).await else {
                continue;
            };
            while let Ok(Some(entry)) = entries.next_entry().await {
                let name = entry.file_name().to_string_lossy().into_owned();
                let path = format!("{prefix}/{name}");
                let Ok(kind) = entry.file_type().await else {
                    continue;
                };
                if kind.is_dir() && depth < 4 && !name.starts_with('.') {
                    dirs.push((entry.path(), path, depth + 1));
                } else if kind.is_file()
                    && name.ends_with(".mp3")
                    && plain(&path)
                    && path.len() < 128
                {
                    out.push(path);
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out.truncate(300);
    out
}

/// Every image a folder holds, by file name.
async fn firmware_library(dir: PathBuf) -> Vec<FirmwareView> {
    let mut out = Vec::new();
    if let Ok(mut entries) = tokio::fs::read_dir(dir).await {
        while let Ok(Some(entry)) = entries.next_entry().await {
            let name = entry.file_name().to_string_lossy().into_owned();
            if firmware::listed_name(&name).is_none() {
                continue;
            }
            if let Ok(meta) = entry.metadata().await {
                out.push(FirmwareView {
                    name,
                    bytes: meta.len(),
                });
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

#[derive(serde::Serialize, Clone)]
pub struct FirmwareView {
    name: String,
    bytes: u64,
}

#[derive(serde::Deserialize)]
pub struct DanceRequest {
    mac: String,
    cdl: String,
}

async fn api_dance(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Json(req): Json<DanceRequest>,
) -> Result<Json<Reply>, ApiError> {
    my_rabbit(&app, &me, &req.mac).await?;
    let Some(overlay) = app.tree.overlay.clone() else {
        return Err(ApiError::new(StatusCode::CONFLICT, "no_overlay"));
    };
    let bytes = clapier_chor::encode_cdl(&req.cdl).map_err(|reason| ApiError {
        detail: Some(reason.to_string()),
        ..ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "chor_rejected")
    })?;
    let dir = overlay.join("rabbits").join(&req.mac).join("vl/chor");
    let tmp = dir.join(".pilot.chor.tmp");
    let dest = dir.join("pilot.chor");
    let written = async {
        tokio::fs::create_dir_all(&dir).await?;
        tokio::fs::write(&tmp, &bytes).await?;
        tokio::fs::rename(&tmp, &dest).await
    }
    .await;
    if written.is_err() {
        return Err(ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "install_failed",
        ));
    }
    // Installed either way; a silent rabbit is said, not failed.
    let reply = order(&app, &req.mac, "chor /vl/chor/pilot.chor").await.ok();
    Ok(Json(Reply {
        reply,
        bytes: Some(bytes.len()),
    }))
}

#[derive(serde::Deserialize)]
pub struct NameRequest {
    mac: String,
    name: String,
}

async fn api_name(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Json(req): Json<NameRequest>,
) -> Result<StatusCode, ApiError> {
    my_rabbit(&app, &me, &req.mac).await?;
    let name = vet_name(&req.name)
        .map_err(|code| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, code))?;
    let Some(overlay) = app.tree.overlay.clone() else {
        return Err(ApiError::new(StatusCode::CONFLICT, "no_overlay"));
    };
    let path = name_path(&overlay, &req.mac);
    let written = if name.is_empty() {
        match tokio::fs::remove_file(&path).await {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    } else {
        let dir = path.parent().expect("name has a burrow").to_path_buf();
        let tmp = dir.join(".name.tmp");
        async {
            tokio::fs::create_dir_all(&dir).await?;
            tokio::fs::write(&tmp, format!("{name}\n")).await?;
            tokio::fs::rename(&tmp, &path).await
        }
        .await
    };
    written
        .map(|()| StatusCode::NO_CONTENT)
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "name_failed"))
}

async fn serve_content(
    State(app): State<Arc<AppState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    method: Method,
    uri: Uri,
) -> Response {
    serve_vl(&app, peer, &headers, method, uri, None).await
}

/// `/vl/c/<token>/...`: what a rabbit asks when its setup page was given
/// a server field with a claim token in it. Served exactly as
/// `/vl/...`; the token (when it has a token's shape) goes along to the
/// line (`line::Via`) and to the boot's record.
async fn via_token(
    State(app): State<Arc<AppState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    mut req: axum::extract::Request,
) -> Response {
    let path = req.uri().path();
    let after = path.strip_prefix("/vl/c/").unwrap_or_default();
    let (token, rest) = after.split_at(after.find('/').unwrap_or(after.len()));
    let token = claim_token::well_formed(token).then(|| token.to_string());
    let query = req
        .uri()
        .query()
        .map(|q| format!("?{q}"))
        .unwrap_or_default();
    let Ok(uri) = format!("/vl{rest}{query}").parse::<Uri>() else {
        return (StatusCode::BAD_REQUEST, "bad path").into_response();
    };
    *req.uri_mut() = uri.clone();
    if uri.path() == clapier_line::PATH {
        if let Some(t) = &token {
            req.extensions_mut().insert(line::Via(t.clone()));
        }
        return line::call_in(State(app), ConnectInfo(peer), req).await;
    }
    let (method, headers) = (req.method().clone(), req.headers().clone());
    serve_vl(&app, peer, &headers, method, uri, token).await
}

async fn serve_vl(
    app: &Arc<AppState>,
    peer: SocketAddr,
    headers: &HeaderMap,
    method: Method,
    uri: Uri,
    via: Option<String>,
) -> Response {
    let app = app.clone();
    let peer = access::client_ip(&app, peer.ip(), headers);
    let mac = clapier_vl::rabbit_id(&uri);
    // a rabbit owned is served its household's files too, and only it
    // a rabbit owned is served its household's files too, and only it:
    // proven by the ticket its key gives it (docs/line.md), or, on a
    // home network, by its MAC as before
    let household = match mac
        .as_deref()
        .filter(|mac| access::is_local(peer) || line::ticket_ok(&app, mac, &uri))
    {
        Some(mac) => match app.store.read().await {
            Ok(mut d) => d.household_of(mac).await.ok().flatten(),
            Err(_) => None,
        },
        None => None,
    };
    let respond =
        |tree| clapier_vl::respond_for(tree, &method, &uri, household.as_ref().map(Id::as_str));
    // its bytecode: its pin, the tribe's, clapier's own (brain.rs)
    let mut resp = match brain::serve(&app, &method, &uri, mac.as_deref()).await {
        Some(resp) => resp,
        // never a household's folder for code
        None if brain::is_brain(&uri) => {
            let resp = clapier_vl::respond_for(&app.tree, &method, &uri, None).await;
            brain::sign_response(&app, resp).await
        }
        // one of the tribe's firmware images, signed as lapin 0.2 takes it;
        // a household's goes out as it is (firmware.rs)
        None if firmware::image_name(&uri).is_some_and(|name| {
            app.tree.overlay.as_deref().is_some_and(|overlay| {
                firmware::served_from_tribe(
                    overlay,
                    name,
                    mac.as_deref(),
                    household.as_ref().map(Id::as_str),
                )
            })
        }) =>
        {
            firmware::sign_response(&app, respond(&app.tree).await).await
        }
        None => respond(&app.tree).await,
    };
    if let Some(mac) = mac.clone() {
        let boot = brain::is_brain(&uri);
        if boot
            && method == Method::GET
            && let Some(token) = &via
        {
            app.claim_tokens.booted(token, &mac);
        }
        // Anyone may fetch in any MAC's name. The fleet learns from it:
        // at home, the rabbits of the LAN, for the person to claim
        // (bounded, the oldest forgotten); hosted, only a rabbit someone
        // owns, or one whose line is up. And the address a fetch comes
        // from moves the rabbit's only while no line speaks for it (its
        // line's caller says where it is), never to the fetcher's.
        let held = app.line.hub.line(&mac);
        let known = !app.hosted || held.is_some() || app.store.rabbit_key(&mac).is_some();
        if known && held.is_none_or(|l| l.peer.ip() == peer) {
            app.fleet.seen_http(&mac, peer, boot, Instant::now());
        }
    }
    record(&app, peer, method.clone(), &uri, &resp, mac);
    if method == Method::HEAD {
        *resp.body_mut() = Body::empty();
    }
    resp
}

fn record(
    app: &AppState,
    peer: IpAddr,
    method: Method,
    uri: &Uri,
    resp: &Response,
    mac: Option<String>,
) {
    // Browser reflexes are not traffic worth remembering.
    if uri.path() == "/favicon.ico" {
        return;
    }
    let bytes = resp
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let status = resp.status();
    let tag = if Some(peer) == app.rabbit {
        "🐰 "
    } else {
        ""
    };
    // the path only: the query names the rabbit (`m=`) and carries the
    // ticket its key gives it (`t=`), a credential (docs/privacy.md)
    info!(
        "{tag}{peer} {method} {} → {} {bytes} B",
        uri.path(),
        status.as_u16()
    );
    app.journal.record(Hit {
        at: Instant::now(),
        peer,
        method,
        uri: without_ticket(uri),
        status,
        bytes,
        mac,
    });
}

/// A request as the journal keeps it and the web app shows it: without
/// the ticket (`t=`), which opens a household's files to whoever holds it.
fn without_ticket(uri: &Uri) -> String {
    let kept: Vec<&str> = uri
        .query()
        .unwrap_or_default()
        .split('&')
        .filter(|kv| !kv.is_empty() && !kv.starts_with("t="))
        .collect();
    if kept.is_empty() {
        uri.path().to_string()
    } else {
        format!("{}?{}", uri.path(), kept.join("&"))
    }
}

/// Everything the web app shows, in one answer: it asks every few
/// seconds while it is looked at. All of it is the person's: their
/// households' rabbits, their sounds and images (and the tribe's, shared
/// by the operator), the requests their rabbits made.
#[derive(serde::Serialize)]
pub struct StatusView {
    version: &'static str,
    uptime_s: u64,
    /// Where the burrow serves from, on disk: for the one running it.
    serving: Option<String>,
    /// The `--rabbit` IP, and how long ago it last asked anything (for
    /// the one running it).
    tagged: Option<Tagged>,
    rabbits: Vec<RabbitView>,
    /// Rabbits nobody owns, seen near this browser: to claim.
    nearby: Vec<claim::Nearby>,
    chors: Vec<String>,
    /// The firmware images a rabbit can be handed.
    firmwares: Vec<Shelf<FirmwareView>>,
    /// The MP3s a rabbit can stream, as /vl paths.
    sounds: Vec<Shelf<SoundView>>,
    journal: Vec<HitView>,
    /// This clapier takes the rabbits' lines inside TLS (`--line-tls`): a
    /// line that is not, there, is one whose rabbit was given no pin.
    line_tls: bool,
}

#[derive(serde::Serialize, Clone)]
pub struct SoundView {
    path: String,
}

#[derive(serde::Serialize)]
pub struct Tagged {
    ip: String,
    seen_s: Option<u64>,
}

/// One rabbit as the wire showed it; ages in seconds, `None` for what
/// it has not said yet.
#[derive(serde::Serialize)]
pub struct RabbitView {
    mac: String,
    /// The household it belongs to.
    household: Id,
    /// What the person called it; `None` until named.
    name: Option<String>,
    /// Where it was last heard; `None` when not since clapier started.
    ip: Option<String>,
    version: Option<String>,
    boot_s: Option<u64>,
    pulse_s: Option<u64>,
    status_s: Option<u64>,
    uptime_s: Option<u64>,
    link: Option<u8>,
    rssi: Option<i64>,
    ears: Option<String>,
    /// The positions `ears` reports when both are up, once told.
    ears_up: Option<[u8; 2]>,
    audio: Option<String>,
    choreo: Option<String>,
    reassoc: Option<u64>,
    tcp_retx: Option<u64>,
    /// The nabgcc build it runs on, when its firmware says.
    firmware: Option<String>,
    /// How its last firmware fetch ended, in garenne's words.
    fw_last: Option<String>,
    /// Its line to this burrow, when it holds one open.
    line: Option<line::LineInfo>,
}

#[derive(serde::Serialize)]
pub struct HitView {
    ago_ms: u64,
    peer: String,
    method: String,
    uri: String,
    status: u16,
    bytes: usize,
    /// Signed by one of the person's rabbits (else a request no rabbit
    /// signed, shown to the one running the clapier).
    rabbit: bool,
}

async fn api_status(
    State(app): State<Arc<AppState>>,
    me: Signed,
) -> Result<Json<StatusView>, ApiError> {
    let admin = me.account.admin;
    let (mine, households, owned) = {
        let mut d = app.store.read().await?;
        let mine = d.rabbits_of(&me.account.id).await?;
        let households: Vec<Id> = d
            .households_of(&me.account.id)
            .await?
            .into_iter()
            .map(|(h, _)| h.id)
            .collect();
        (mine, households, d.owned_macs().await?)
    };
    let macs: Vec<String> = mine.iter().map(|o| o.mac.clone()).collect();
    let journal = app.journal.snapshot();
    let age = |at: Option<Instant>| at.map(|at| at.elapsed().as_secs());
    let tagged = app.rabbit.filter(|_| admin).map(|ip| Tagged {
        ip: ip.to_string(),
        seen_s: journal
            .iter()
            .rev()
            .find(|h| h.peer == ip)
            .map(|h| h.at.elapsed().as_secs()),
    });
    let journal = journal
        .iter()
        .rev()
        .filter(|hit| match &hit.mac {
            Some(mac) => macs.contains(mac),
            None => admin,
        })
        .map(|hit| HitView {
            ago_ms: u64::try_from(hit.at.elapsed().as_millis()).unwrap_or(u64::MAX),
            peer: hit.peer.to_string(),
            method: hit.method.to_string(),
            uri: hit.uri.clone(),
            status: hit.status.as_u16(),
            bytes: hit.bytes,
            rabbit: hit.mac.is_some(),
        })
        .collect();
    let rabbits = mine
        .iter()
        .map(|o| {
            let r = app.fleet.get(&o.mac);
            let r = r.as_ref();
            let status = r.and_then(|r| r.status.as_ref());
            let pulse = r.and_then(|r| r.pulse.as_ref());
            RabbitView {
                mac: o.mac.clone(),
                household: o.household.clone(),
                name: app
                    .tree
                    .overlay
                    .as_deref()
                    .and_then(|overlay| read_name(overlay, &o.mac)),
                ip: r.map(|r| r.ip.to_string()),
                version: pulse.map(|p| p.version.clone()),
                boot_s: age(r.and_then(|r| r.last_boot)),
                pulse_s: age(r.and_then(|r| r.last_pulse)),
                status_s: age(r.and_then(|r| r.last_status)),
                uptime_s: pulse.map(|p| p.uptime_s),
                link: pulse.map(|p| p.link),
                rssi: status.and_then(|s| s.rssi),
                ears: status.and_then(|s| s.ears.clone()),
                ears_up: app
                    .tree
                    .overlay
                    .as_deref()
                    .and_then(|overlay| read_ears_up(overlay, &o.mac)),
                audio: status.and_then(|s| s.audio.clone()),
                choreo: status.and_then(|s| s.choreo.clone()),
                reassoc: status.and_then(|s| s.reassoc),
                tcp_retx: status.and_then(|s| s.tcp_retx),
                firmware: status.and_then(|s| s.firmware.clone()),
                fw_last: status.and_then(|s| s.fw_last.clone()),
                line: line::line_info(&app, &o.mac),
            }
        })
        .collect();
    let serving = admin.then(|| match (&app.tree.base, &app.tree.overlay) {
        (Some(base), Some(overlay)) => {
            format!("{} + overlay {}", base.display(), overlay.display())
        }
        (Some(base), None) => base.display().to_string(),
        (None, Some(overlay)) => format!("overlay {}", overlay.display()),
        (None, None) => "nothing (empty tree)".to_string(),
    });
    let mut firmwares = Vec::new();
    let mut sounds = Vec::new();
    if let Some(overlay) = app.tree.overlay.clone() {
        let shelves = std::iter::once((overlay.join("common/vl"), None)).chain(
            households
                .iter()
                .map(|h| (household_dir(&overlay, h).join("vl"), Some(h.clone()))),
        );
        for (root, household) in shelves {
            for item in firmware_library(root.join("fw")).await {
                firmwares.push(Shelf {
                    item,
                    household: household.clone(),
                });
            }
            for path in sound_library(root).await {
                sounds.push(Shelf {
                    item: SoundView { path },
                    household: household.clone(),
                });
            }
        }
    }
    Ok(Json(StatusView {
        version: env!("CARGO_PKG_VERSION"),
        uptime_s: app.started.elapsed().as_secs(),
        serving,
        tagged,
        rabbits,
        nearby: claim::nearby(&app, me.ip, &owned),
        chors: chor_library(&app, &macs).await,
        firmwares,
        sounds,
        journal,
        line_tls: app.line.tls_port.get().is_some(),
    }))
}
