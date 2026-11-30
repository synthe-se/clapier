//! Composition of the burrow: state, router, request recording.
//!
//! The pieces live in their own crates - `clapier-vl` speaks the rabbit's
//! dialect, `clapier-journal` remembers requests, `clapier-pages` renders
//! for humans. This crate only wires them together.

pub mod firmware;
pub mod orders;
pub mod terrier;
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
    extract::{ConnectInfo, Path, State},
    http::{Method, StatusCode, Uri, header},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use clapier_fleet::Fleet;
use clapier_journal::{Hit, Journal};
use clapier_pages as pages;
use clapier_vl::ContentTree;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tracing::info;

/// Number of requests kept for the status page.
const HISTORY: usize = 200;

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
    /// The lines rabbits open to this burrow (`docs/terrier.md`).
    pub terrier: terrier::Terrier,
    started: Instant,
    journal: Journal,
}

impl AppState {
    pub fn new(
        base: Option<PathBuf>,
        overlay: Option<PathBuf>,
        rabbit: Option<IpAddr>,
        garenne: Option<PathBuf>,
    ) -> Arc<Self> {
        Self::with_advertise(base, overlay, rabbit, garenne, None)
    }

    /// The same, with the address new rabbits are given (`--advertise`).
    pub fn with_advertise(
        base: Option<PathBuf>,
        overlay: Option<PathBuf>,
        rabbit: Option<IpAddr>,
        garenne: Option<PathBuf>,
        advertise: Option<String>,
    ) -> Arc<Self> {
        let keyring = terrier::keyring(overlay.as_deref());
        let terrier = terrier::Terrier::new(clapier_terrier::Config::default(), keyring, false);
        Self::with_terrier(base, overlay, rabbit, garenne, advertise, terrier)
    }

    /// The same, with the lines' settings (`--pairing`, `--behind-proxy`).
    pub fn with_terrier(
        base: Option<PathBuf>,
        overlay: Option<PathBuf>,
        rabbit: Option<IpAddr>,
        garenne: Option<PathBuf>,
        advertise: Option<String>,
        terrier: terrier::Terrier,
    ) -> Arc<Self> {
        Arc::new(Self {
            tree: ContentTree { base, overlay },
            rabbit,
            fleet: Fleet::new(),
            garenne,
            advertise,
            terrier,
            started: Instant::now(),
            journal: Journal::new(HISTORY),
        })
    }

    /// The adoption: install garenne as `bc.jsp` in the rabbit's burrow.
    /// Atomic within the overlay filesystem, so the rabbit never fetches
    /// half a brain. Returns false when adoption is off or impossible.
    fn adopt(&self, mac: &str) -> bool {
        let (Some(bin), Some(overlay)) = (&self.garenne, &self.tree.overlay) else {
            return false;
        };
        let dir = overlay.join("rabbits").join(mac).join("vl");
        let install = || -> std::io::Result<()> {
            std::fs::create_dir_all(&dir)?;
            let tmp = dir.join(".bc.jsp.tmp");
            std::fs::copy(bin, &tmp)?;
            std::fs::rename(&tmp, dir.join("bc.jsp"))
        };
        match install() {
            Ok(()) => {
                info!("🐰 adopted {mac}: garenne installed in its burrow");
                true
            }
            Err(e) => {
                info!("could not adopt {mac}: {e}");
                false
            }
        }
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
    Json(req): Json<EarsRequest>,
) -> Result<StatusCode, ApiError> {
    if !mac_ok(&req.mac) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "bad_mac"));
    }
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
        let targets: Vec<orders::Rabbit> = app
            .fleet
            .snapshot()
            .iter()
            .filter(|r| r.mac.is_some())
            .map(|r| orders::Rabbit {
                mac: r.mac.clone(),
                ip: r.ip,
            })
            .collect();
        for rabbit in targets {
            let Some(mac) = rabbit.mac.clone() else {
                continue;
            };
            if app.terrier.hub.is_up(&mac) {
                let (app, lines) = (app.clone(), lines.clone());
                tokio::spawn(async move {
                    let _turn = lines.acquire().await;
                    if let Some(body) = orders::status(&app, &rabbit).await {
                        app.fleet.status_of(
                            &mac,
                            clapier_fleet::parse_status(&body),
                            Instant::now(),
                        );
                    }
                });
            } else if let Some(body) = orders::status(&app, &rabbit).await {
                app.fleet
                    .status_of(&mac, clapier_fleet::parse_status(&body), Instant::now());
            }
        }
    }
}

/// One command over the rabbit's UDP control port, reply awaited.
pub async fn ctl_send(ip: IpAddr, cmd: &str) -> anyhow::Result<String> {
    let sock = tokio::net::UdpSocket::bind(("0.0.0.0", 0)).await?;
    // Broadcast targets are legal here, like the Python tool allowed.
    socket2::SockRef::from(&sock).set_broadcast(true)?;
    sock.send_to(format!("grn1 {cmd}").as_bytes(), (ip, 9998))
        .await?;
    let mut buf = [0u8; 2048];
    let (n, _) = tokio::time::timeout(Duration::from_secs(3), sock.recv_from(&mut buf)).await??;
    Ok(String::from_utf8_lossy(&buf[..n]).into_owned())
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

/// `host[:port][/path]`, 40 characters at most: the config sector's
/// server field. The host is a dotted quad or a name (garenne 0.16
/// resolves names, as the boot always did).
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
        }
    }
}

pub fn router(app: Arc<AppState>) -> Router {
    Router::new()
        // The web app lives at the root, its files under /assets and its
        // JSON under /api: rabbits only ever ask under /vl. The addresses
        // of before (/_clapier and all below) lead home.
        .route("/", get(web_shell))
        // the setup page has an address of its own, to be linked to
        .route("/wake", get(web_shell))
        .route("/sw.js", get(service_worker))
        .route("/health", get(|| async { "ok" }))
        .route("/api/status", get(api_status))
        // a rabbit calls home: its line, upgraded from this request
        .route(clapier_terrier::PATH, get(terrier::call_in))
        .route("/api/wake", get(api_wake))
        .route("/api/wake/lapin.sim", get(api_wake_sim))
        .route("/api/ctl", post(api_ctl))
        .route("/api/dance", post(api_dance))
        .route("/api/name", post(api_name))
        .route("/api/ears", post(api_ears))
        .route("/api/firmware", post(api_firmware))
        .route(
            "/api/firmware/{name}",
            axum::routing::put(api_firmware_upload),
        )
        .route(
            "/api/sound/{name}",
            axum::routing::put(api_sound_upload)
                .layer(axum::extract::DefaultBodyLimit::max(2 * SOUND_MAX)),
        )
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
    let cache = if asset.immutable {
        "public, max-age=31536000, immutable"
    } else {
        // the shell names the current build's files: always asked again
        "no-cache"
    };
    Response::builder()
        .header(header::CONTENT_TYPE, asset.mime)
        .header(header::CACHE_CONTROL, cache)
        .header(header::CONTENT_SECURITY_POLICY, CSP)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::REFERRER_POLICY, "no-referrer")
        .body(Body::from(asset.bytes))
        .expect("static response")
}

async fn web_shell() -> Response {
    web_response(pages::index())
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
}

async fn api_wake(
    State(app): State<Arc<AppState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: axum::http::HeaderMap,
) -> Json<WakeView> {
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok());
    let address = wake::server_address(app.advertise.as_deref(), host, peer.ip());
    let overlay = app.tree.overlay.clone();
    let lapin = match overlay {
        Some(overlay) => tokio::task::spawn_blocking(move || wake::newest_lapin(&overlay))
            .await
            .ok()
            .flatten()
            .map(|(lapin, _)| lapin),
        None => None,
    };
    Json(WakeView {
        lapin,
        server_from: address.as_ref().map(|(_, from)| *from),
        server: address.map(|(field, _)| field),
        overlay: app.tree.overlay.is_some(),
        adoption: app.garenne.is_some() && app.tree.overlay.is_some(),
    })
}

/// The newest lapin as the rabbit's update page takes it: a `.sim`.
async fn api_wake_sim(State(app): State<Arc<AppState>>) -> Result<Response, ApiError> {
    let Some(overlay) = app.tree.overlay.clone() else {
        return Err(ApiError::new(StatusCode::CONFLICT, "no_overlay"));
    };
    let found = tokio::task::spawn_blocking(move || wake::newest_lapin(&overlay))
        .await
        .ok()
        .flatten();
    let Some((lapin, bin)) = found else {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "no_lapin"));
    };
    let file = match &lapin.version {
        Some(version) => format!("lapin-{version}.sim"),
        None => lapin.name.replace(".bin", ".sim"),
    };
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{file}\""),
        )
        .header(header::CACHE_CONTROL, "no-cache")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .body(Body::from(firmware::encode_sim(&bin)))
        .expect("static response"))
}

async fn web_asset(Path(path): Path<String>) -> Response {
    match pages::asset(&path) {
        Some(asset) if path != "index.html" => web_response(asset),
        _ => (StatusCode::NOT_FOUND, "not found").into_response(),
    }
}

/// Every .chor the overlay can serve, as the /vl paths the rabbits ask.
async fn chor_library(app: &AppState) -> Vec<String> {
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
        for rabbit in app.fleet.snapshot() {
            if let Some(mac) = rabbit.mac {
                collect(
                    overlay.join("rabbits").join(&mac).join("vl/chor"),
                    "/vl/chor",
                    &mut out,
                )
                .await;
            }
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
    fn new(status: StatusCode, code: &'static str) -> Self {
        Self {
            status,
            code,
            detail: None,
        }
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

/// A rabbit the fleet knows, or a refusal: the pilot never aims the
/// radio at an address it was handed. By its MAC when the request names
/// one (several rabbits behind one router share an address), else by
/// its address.
fn known_rabbit(app: &AppState, ip: &str, mac: Option<&str>) -> Result<orders::Rabbit, ApiError> {
    let ip: IpAddr = ip
        .parse()
        .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "bad_ip"))?;
    if mac.is_some_and(|m| !mac_ok(m)) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "bad_mac"));
    }
    let fleet = app.fleet.snapshot();
    let found = match mac {
        Some(mac) => fleet.iter().find(|r| r.mac.as_deref() == Some(mac)),
        None => fleet.iter().find(|r| r.ip == ip),
    };
    let rabbit = found.ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "unknown_rabbit"))?;
    Ok(orders::Rabbit {
        mac: rabbit.mac.clone(),
        ip: rabbit.ip,
    })
}

#[derive(serde::Deserialize)]
pub struct CtlRequest {
    ip: String,
    /// The rabbit's MAC, which names it where its address does not.
    #[serde(default)]
    mac: Option<String>,
    cmd: String,
}

async fn api_ctl(
    State(app): State<Arc<AppState>>,
    Json(req): Json<CtlRequest>,
) -> Result<Json<Reply>, ApiError> {
    let rabbit = known_rabbit(&app, &req.ip, req.mac.as_deref())?;
    let cmd = vet_ctl(&req.cmd)?;
    match orders::send(&app, &rabbit, &cmd).await {
        Ok(reply) => Ok(Json(Reply {
            reply: Some(reply),
            bytes: None,
        })),
        Err(_) => Err(ApiError::new(StatusCode::GATEWAY_TIMEOUT, "no_reply")),
    }
}

impl From<firmware::Rejected> for ApiError {
    fn from(rejected: firmware::Rejected) -> Self {
        Self::new(StatusCode::UNPROCESSABLE_ENTITY, rejected.code())
    }
}

#[derive(serde::Deserialize)]
pub struct FirmwareRequest {
    ip: String,
    #[serde(default)]
    mac: Option<String>,
    /// An image's file name, as the status lists it.
    name: String,
    /// `false` has the rabbit fetch and verify, and write nothing.
    flash: bool,
}

/// Hands a rabbit one of the overlay's images: the length and checksum
/// it must find are computed from the file as it is served right now.
async fn api_firmware(
    State(app): State<Arc<AppState>>,
    Json(req): Json<FirmwareRequest>,
) -> Result<Json<Reply>, ApiError> {
    let rabbit = known_rabbit(&app, &req.ip, req.mac.as_deref())?;
    let Some(overlay) = app.tree.overlay.clone() else {
        return Err(ApiError::new(StatusCode::CONFLICT, "no_overlay"));
    };
    let name = firmware::listed_name(&req.name).ok_or(firmware::Rejected::Name)?;
    let bin = tokio::fs::read(firmware::dir(&overlay).join(name))
        .await
        .map_err(|_| ApiError::new(StatusCode::NOT_FOUND, "fw_missing"))?;
    firmware::check(&bin)?;
    let verb = if req.flash { "fw" } else { "fwcheck" };
    let cmd = vet_ctl(&format!("{verb} {}", firmware::verb_args(name, &bin)))?;
    match orders::send(&app, &rabbit, &cmd).await {
        Ok(reply) => Ok(Json(Reply {
            reply: Some(reply),
            bytes: Some(bin.len()),
        })),
        Err(_) => Err(ApiError::new(StatusCode::GATEWAY_TIMEOUT, "no_reply")),
    }
}

/// Keeps an uploaded firmware (a `.sim`, or a raw image) where the
/// rabbits can fetch it. Nothing that is not a firmware is kept.
async fn api_firmware_upload(
    State(app): State<Arc<AppState>>,
    Path(name): Path<String>,
    body: axum::body::Bytes,
) -> Result<Json<Reply>, ApiError> {
    let Some(overlay) = app.tree.overlay.clone() else {
        return Err(ApiError::new(StatusCode::CONFLICT, "no_overlay"));
    };
    let name = firmware::file_name(&name)?;
    let bin = firmware::image(&body)?;
    let dir = firmware::dir(&overlay);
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
    Path(name): Path<String>,
    body: axum::body::Bytes,
) -> Result<Json<Reply>, ApiError> {
    let unprocessable = |code| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, code);
    let Some(overlay) = app.tree.overlay.clone() else {
        return Err(ApiError::new(StatusCode::CONFLICT, "no_overlay"));
    };
    let name = sound_name(&name).ok_or_else(|| unprocessable("sound_name"))?;
    if body.len() > SOUND_MAX {
        return Err(unprocessable("sound_size"));
    }
    if !looks_like_mp3(&body) {
        return Err(unprocessable("sound_shape"));
    }
    let dir = overlay.join("common/vl/sound");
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

/// Every .mp3 the overlay can serve, as the /vl paths the rabbits ask:
/// the tribe's, then each rabbit's own.
async fn sound_library(app: &AppState) -> Vec<String> {
    let mut out = Vec::new();
    let Some(overlay) = &app.tree.overlay else {
        return out;
    };
    let mut roots = vec![overlay.join("common/vl")];
    for rabbit in app.fleet.snapshot() {
        if let Some(mac) = rabbit.mac {
            roots.push(overlay.join("rabbits").join(mac).join("vl"));
        }
    }
    for root in roots {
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

/// Every image the overlay holds, by file name.
async fn firmware_library(app: &AppState) -> Vec<FirmwareView> {
    let mut out = Vec::new();
    let Some(overlay) = &app.tree.overlay else {
        return out;
    };
    if let Ok(mut entries) = tokio::fs::read_dir(firmware::dir(overlay)).await {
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

#[derive(serde::Serialize)]
pub struct FirmwareView {
    name: String,
    bytes: u64,
}

#[derive(serde::Deserialize)]
pub struct DanceRequest {
    mac: String,
    ip: String,
    cdl: String,
}

async fn api_dance(
    State(app): State<Arc<AppState>>,
    Json(req): Json<DanceRequest>,
) -> Result<Json<Reply>, ApiError> {
    if !mac_ok(&req.mac) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "bad_mac"));
    }
    let rabbit = known_rabbit(&app, &req.ip, Some(&req.mac))?;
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
    let reply = orders::send(&app, &rabbit, "chor /vl/chor/pilot.chor")
        .await
        .ok();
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
    Json(req): Json<NameRequest>,
) -> Result<StatusCode, ApiError> {
    if !mac_ok(&req.mac) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "bad_mac"));
    }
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
    method: Method,
    uri: Uri,
) -> Response {
    let mut resp = clapier_vl::respond(&app.tree, &method, &uri).await;
    if let Some(mac) = clapier_vl::rabbit_id(&uri) {
        let boot = uri.path().ends_with("bc.jsp");
        // A rabbit asking for its bytecode and finding an empty burrow
        // gets garenne installed on the spot, then served normally.
        if boot
            && method == Method::GET
            && resp.status() == axum::http::StatusCode::NOT_FOUND
            && app.adopt(&mac)
        {
            resp = clapier_vl::respond(&app.tree, &method, &uri).await;
        }
        app.fleet.seen_http(&mac, peer.ip(), boot, Instant::now());
    }
    record(&app, peer.ip(), method.clone(), &uri, &resp);
    if method == Method::HEAD {
        *resp.body_mut() = Body::empty();
    }
    resp
}

fn record(app: &AppState, peer: IpAddr, method: Method, uri: &Uri, resp: &Response) {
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
    info!("{tag}{peer} {method} {uri} → {} {bytes} B", status.as_u16());
    app.journal.record(Hit {
        at: Instant::now(),
        peer,
        method,
        uri: uri.to_string(),
        status,
        bytes,
    });
}

/// Everything the web app shows, in one answer: it asks every few
/// seconds while it is looked at.
#[derive(serde::Serialize)]
pub struct StatusView {
    version: &'static str,
    uptime_s: u64,
    serving: String,
    /// The `--rabbit` IP, and how long ago it last asked anything.
    tagged: Option<Tagged>,
    rabbits: Vec<RabbitView>,
    chors: Vec<String>,
    /// The firmware images a rabbit can be handed.
    firmwares: Vec<FirmwareView>,
    /// The MP3s a rabbit can stream, as /vl paths.
    sounds: Vec<String>,
    journal: Vec<HitView>,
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
    mac: Option<String>,
    /// What the person called it; `None` until named.
    name: Option<String>,
    ip: String,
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
    line: Option<terrier::LineInfo>,
}

#[derive(serde::Serialize)]
pub struct HitView {
    ago_ms: u64,
    peer: String,
    method: String,
    uri: String,
    status: u16,
    bytes: usize,
    /// The peer is a rabbit of the fleet (or the `--rabbit` one).
    rabbit: bool,
}

async fn api_status(State(app): State<Arc<AppState>>) -> Json<StatusView> {
    let journal = app.journal.snapshot();
    let fleet = app.fleet.snapshot();
    let age = |at: Option<Instant>| at.map(|at| at.elapsed().as_secs());
    let tagged = app.rabbit.map(|ip| Tagged {
        ip: ip.to_string(),
        seen_s: journal
            .iter()
            .rev()
            .find(|h| h.peer == ip)
            .map(|h| h.at.elapsed().as_secs()),
    });
    let is_rabbit = |peer: IpAddr| Some(peer) == app.rabbit || fleet.iter().any(|r| r.ip == peer);
    let journal = journal
        .iter()
        .rev()
        .map(|hit| HitView {
            ago_ms: u64::try_from(hit.at.elapsed().as_millis()).unwrap_or(u64::MAX),
            peer: hit.peer.to_string(),
            method: hit.method.to_string(),
            uri: hit.uri.clone(),
            status: hit.status.as_u16(),
            bytes: hit.bytes,
            rabbit: is_rabbit(hit.peer),
        })
        .collect();
    let rabbits = fleet
        .iter()
        .map(|r| {
            let status = r.status.as_ref();
            RabbitView {
                mac: r.mac.clone(),
                name: match (&app.tree.overlay, &r.mac) {
                    (Some(overlay), Some(mac)) => read_name(overlay, mac),
                    _ => None,
                },
                ip: r.ip.to_string(),
                version: r.pulse.as_ref().map(|p| p.version.clone()),
                boot_s: age(r.last_boot),
                pulse_s: age(r.last_pulse),
                status_s: age(r.last_status),
                uptime_s: r.pulse.as_ref().map(|p| p.uptime_s),
                link: r.pulse.as_ref().map(|p| p.link),
                rssi: status.and_then(|s| s.rssi),
                ears: status.and_then(|s| s.ears.clone()),
                ears_up: match (&app.tree.overlay, &r.mac) {
                    (Some(overlay), Some(mac)) => read_ears_up(overlay, mac),
                    _ => None,
                },
                audio: status.and_then(|s| s.audio.clone()),
                choreo: status.and_then(|s| s.choreo.clone()),
                reassoc: status.and_then(|s| s.reassoc),
                tcp_retx: status.and_then(|s| s.tcp_retx),
                firmware: status.and_then(|s| s.firmware.clone()),
                fw_last: status.and_then(|s| s.fw_last.clone()),
                line: r
                    .mac
                    .as_deref()
                    .and_then(|mac| terrier::line_info(&app, mac)),
            }
        })
        .collect();
    let serving = match (&app.tree.base, &app.tree.overlay) {
        (Some(base), Some(overlay)) => {
            format!("{} + overlay {}", base.display(), overlay.display())
        }
        (Some(base), None) => base.display().to_string(),
        (None, Some(overlay)) => format!("overlay {}", overlay.display()),
        (None, None) => "nothing (empty tree)".to_string(),
    };
    Json(StatusView {
        version: env!("CARGO_PKG_VERSION"),
        uptime_s: app.started.elapsed().as_secs(),
        serving,
        tagged,
        rabbits,
        chors: chor_library(&app).await,
        firmwares: firmware_library(&app).await,
        sounds: sound_library(&app).await,
        journal,
    })
}
