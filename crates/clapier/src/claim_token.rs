//! Claiming by a token: the proof of presence that holds on the internet.
//!
//! A rabbit nobody owns has no key, so nothing it sends tells it from
//! someone calling in its name: its MAC is printed under it, any address
//! can fetch in that name or open a line in it. What a stranger cannot
//! see is the person's phone on the rabbit's own Wi-Fi, in setup mode
//! (the button held at power-on): that is where the secret goes.
//!
//! 1. Signed in, the person asks for a token (`POST /api/claim/token`):
//!    14 characters of base32, 70 bits, for them and a household, good
//!    for `Config::claim_token_ttl` (30 minutes). Only its digest is kept,
//!    in memory: a restart forgets the tokens under way.
//! 2. The phone writes the server field with the token in its path,
//!    `clapier.example.org/vl/c/<token>`, into the rabbit's setup page
//!    (the "Wake a rabbit" page does it; set up by hand, the person types
//!    it). The boot keeps 39 characters of it (`FIELD_MAX`).
//! 3. The rabbit fetches its bytecode at `/vl/c/<token>/bc.jsp` and
//!    calls its line at `/vl/c/<token>/line` (garenne takes the line's
//!    path from its server field when it has a token in it). clapier
//!    serves both as `/vl/...` (`lib.rs`, `via_token`).
//! 4. The line that comes with a live token is the rabbit's: it is
//!    claimed for the token's household (or handed its key back, when
//!    that household already owns it), the key over that very line, by
//!    its id. A token serves one rabbit: the first MAC whose line brings
//!    it. It is spent when that rabbit confirms its key.
//!
//! After that the path stays in the rabbit's settings: every fetch and
//! line comes with a spent token, served as `/vl/...`, and grants
//! nothing. Setting the rabbit up again with a new token, or with the
//! plain field, changes nothing else.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::{
    Json, Router,
    extract::{ConnectInfo, State},
    http::{HeaderMap, StatusCode, header},
    routing::post,
};
use clapier_accounts::{Id, audit::Entry, limits::Rule, secret};
use tracing::{info, warn};

use crate::orders::Road;
use crate::{ApiError, AppState, access::Signed, too_many};

/// The token's length, in base32 characters: 70 bits.
pub const TOKEN_LEN: usize = 14;
/// RFC 4648's base32, lowercased: what a person can type back.
const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
/// The server field as the rabbit's setup page keeps it: the boot's
/// `confSetstr CONF_SERVERURL val 40` writes at most 39 characters and
/// its NUL (`mtl/boot/boot.0.0.0.13.mtl`).
pub const FIELD_MAX: usize = 39;
/// How long a token waits for its rabbit, by default.
pub const TOKEN_TTL: Duration = Duration::from_secs(30 * 60);
const ISSUES: Rule = Rule::per_minutes(10, 60);
/// Tokens one account holds at once; a new one drops the oldest.
const PER_ACCOUNT: usize = 3;
/// Tokens under way in all.
const OPEN_MAX: usize = 10_000;

/// Where a token's rabbit stands, as the page shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Progress {
    /// Nothing called with it yet.
    Waiting,
    /// A rabbit fetched its bytecode with it: its line follows.
    Booted,
    /// The rabbit holds a key this clapier does not: it blinks, waiting
    /// for a press on its head before it takes a new one.
    Press,
    /// Claimed (or its key handed back), the key on its way.
    Claimed,
    /// The rabbit confirmed its key: done, the token spent.
    Keyed,
    /// Another household owns the rabbit that called with it.
    Taken,
}

#[derive(Clone, Debug)]
struct Pending {
    account: Id,
    household: Option<Id>,
    issued: Instant,
    /// The rabbit it serves, once a line brought it.
    mac: Option<String>,
    /// The rabbit that booted with it, before its line came.
    booted: Option<String>,
    progress: Progress,
    /// A line's claim is being settled for it.
    busy: bool,
}

/// The tokens under way, by digest.
pub struct Tokens {
    open: Mutex<HashMap<String, Pending>>,
    ttl: Duration,
}

enum Bind {
    Unknown,
    /// It already serves another rabbit.
    Other(String),
    Busy,
    Ready(Pending),
}

impl Tokens {
    pub fn new(ttl: Duration) -> Self {
        Self {
            open: Mutex::new(HashMap::new()),
            ttl,
        }
    }

    fn with<T>(&self, f: impl FnOnce(&mut HashMap<String, Pending>) -> T) -> T {
        let mut open = self.open.lock().expect("claim tokens");
        let ttl = self.ttl;
        open.retain(|_, p| p.issued.elapsed() < ttl);
        f(&mut open)
    }

    fn issue(&self, account: &Id, household: Option<Id>) -> Option<String> {
        let token: String = secret::random::<TOKEN_LEN>()
            .iter()
            .map(|b| ALPHABET[(b & 31) as usize] as char)
            .collect();
        self.with(|open| {
            // the account's oldest beyond its share goes
            let mut mine: Vec<(String, Instant)> = open
                .iter()
                .filter(|(_, p)| &p.account == account)
                .map(|(d, p)| (d.clone(), p.issued))
                .collect();
            mine.sort_by_key(|(_, at)| *at);
            while mine.len() >= PER_ACCOUNT {
                open.remove(&mine.remove(0).0);
            }
            if open.len() >= OPEN_MAX {
                return None;
            }
            open.insert(
                secret::digest(&token),
                Pending {
                    account: account.clone(),
                    household,
                    issued: Instant::now(),
                    mac: None,
                    booted: None,
                    progress: Progress::Waiting,
                    busy: false,
                },
            );
            Some(token)
        })
    }

    fn look(&self, token: &str) -> Option<Pending> {
        let digest = secret::digest(token);
        self.with(|open| open.get(&digest).cloned())
    }

    fn bind(&self, token: &str, mac: &str) -> Bind {
        let digest = secret::digest(token);
        self.with(|open| match open.get_mut(&digest) {
            None => Bind::Unknown,
            Some(p) => match &p.mac {
                Some(m) if m != mac => Bind::Other(m.clone()),
                _ if p.busy => Bind::Busy,
                _ => {
                    p.mac = Some(mac.to_string());
                    p.busy = true;
                    Bind::Ready(p.clone())
                }
            },
        })
    }

    fn done(&self, token: &str, progress: Progress) {
        let digest = secret::digest(token);
        self.with(|open| {
            if let Some(p) = open.get_mut(&digest) {
                p.busy = false;
                // a rabbit that confirmed its key meanwhile stays done
                if p.progress != Progress::Keyed {
                    p.progress = progress;
                }
            }
        });
    }

    fn set(&self, token: &str, progress: Progress) {
        let digest = secret::digest(token);
        self.with(|open| {
            if let Some(p) = open.get_mut(&digest) {
                p.progress = progress;
            }
        });
    }

    /// A rabbit fetched its bytecode with `token`: its line follows.
    pub fn booted(&self, token: &str, mac: &str) {
        let digest = secret::digest(token);
        self.with(|open| {
            if let Some(p) = open.get_mut(&digest)
                && p.progress == Progress::Waiting
            {
                p.progress = Progress::Booted;
                p.booted = Some(mac.to_string());
            }
        });
    }

    /// `mac` confirmed the key it was handed: the token that serves it is
    /// spent (its claim may still be saluting the rabbit meanwhile).
    pub fn keyed(&self, mac: &str) {
        self.with(|open| {
            for p in open.values_mut() {
                if p.mac.as_deref() == Some(mac) && p.progress != Progress::Taken {
                    p.progress = Progress::Keyed;
                }
            }
        });
    }
}

/// A token as issued: the right length, the right alphabet.
pub fn well_formed(token: &str) -> bool {
    token.len() == TOKEN_LEN && token.bytes().all(|c| ALPHABET.contains(&c))
}

/// The server field carrying `token`, from the plain one (`HOST[:PORT]/vl`),
/// or `None` when it does not fit the setup page's 39 characters or is
/// not a field rabbits ask under `/vl`.
pub fn field(server: &str, token: &str) -> Option<String> {
    let server = server.trim_end_matches('/');
    let f = format!("{server}/c/{token}");
    (server.ends_with("/vl") && f.len() <= FIELD_MAX).then_some(f)
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/claim/token", post(api_issue))
        .route("/api/claim/token/state", post(api_state))
}

#[derive(serde::Deserialize)]
pub struct IssueRequest {
    /// The household the rabbit will join; unset, the person's own.
    #[serde(default)]
    household: Option<String>,
}

#[derive(serde::Serialize)]
pub struct Issued {
    token: String,
    /// The server field to write into the rabbit's setup page, when this
    /// clapier knows its own address and the token fits in it.
    field: Option<String>,
    expires_s: u64,
}

async fn api_issue(
    State(app): State<Arc<AppState>>,
    me: Signed,
    ConnectInfo(peer): ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<IssueRequest>,
) -> Result<Json<Issued>, ApiError> {
    // an open clapier's doors: a rabbit is claimed from a proven address
    me.verified(&app)?;
    let household = match req.household.as_deref() {
        Some(raw) => {
            let id = Id::parse(raw)
                .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "unknown_household"))?;
            me.role_in(&app, &id).await?;
            Some(id)
        }
        None => None,
    };
    app.limits
        .take(&format!("claim-token:{}", me.account.id), ISSUES)
        .map_err(too_many)?;
    let token = app
        .claim_tokens
        .issue(&me.account.id, household)
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "claims_full"))?;
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok());
    let field = crate::wake::server_address(app.advertise.as_deref(), host, peer.ip())
        .and_then(|(server, _)| field(&server, &token));
    Ok(Json(Issued {
        token,
        field,
        expires_s: app.claim_tokens.ttl.as_secs(),
    }))
}

#[derive(serde::Deserialize)]
pub struct StateRequest {
    token: String,
}

#[derive(serde::Serialize, Debug)]
pub struct TokenState {
    /// `waiting`, `booted`, `press`, `claimed`, `keyed`, `taken`; or
    /// `expired` for a token this clapier does not hold (spent long ago,
    /// expired, forgotten at a restart, another person's).
    state: &'static str,
    /// The rabbit that called with it.
    mac: Option<String>,
    expires_s: u64,
}

async fn api_state(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Json(req): Json<StateRequest>,
) -> Json<TokenState> {
    let found = well_formed(&req.token)
        .then(|| app.claim_tokens.look(&req.token))
        .flatten()
        .filter(|p| p.account == me.account.id);
    Json(match found {
        None => TokenState {
            state: "expired",
            mac: None,
            expires_s: 0,
        },
        Some(p) => TokenState {
            state: match p.progress {
                Progress::Waiting => "waiting",
                Progress::Booted => "booted",
                Progress::Press => "press",
                Progress::Claimed => "claimed",
                Progress::Keyed => "keyed",
                Progress::Taken => "taken",
            },
            mac: p.mac.or(p.booted),
            expires_s: app
                .claim_tokens
                .ttl
                .saturating_sub(p.issued.elapsed())
                .as_secs(),
        },
    })
}

/// A line came up with `token` in its path (`line::follow`): if the
/// token is live and serves this MAC, the rabbit is claimed for it over
/// that line (`id`), or handed its key back when the token's household
/// already owns it.
pub async fn line_up(app: &AppState, mac: &str, id: u64, keyed: bool, token: &str) {
    if !well_formed(token) {
        return;
    }
    let p = match app.claim_tokens.bind(token, mac) {
        Bind::Unknown => {
            info!(
                "🐰 {mac} called with a claim token this clapier does not hold (spent, expired or never issued)"
            );
            return;
        }
        Bind::Other(first) => {
            warn!("🐰 {mac} called with a claim token that serves {first}: refused");
            app.audit(Entry::new("rabbit.claim_token_reused").rabbit(mac))
                .await;
            return;
        }
        Bind::Busy => return,
        Bind::Ready(p) => p,
    };
    let progress = settle(app, mac, id, keyed, token, &p).await;
    app.claim_tokens.done(token, progress);
}

async fn settle(
    app: &AppState,
    mac: &str,
    id: u64,
    keyed: bool,
    token: &str,
    p: &Pending,
) -> Progress {
    if p.progress == Progress::Keyed {
        // spent: the rabbit has its key
        return Progress::Keyed;
    }
    let Some(line) = app.line.hub.line(mac).filter(|l| l.id == id) else {
        return p.progress;
    };
    let ip: IpAddr = line.peer.ip();
    let owner = match app.store.read().await {
        Ok(mut d) => match d.household_of(mac).await {
            Ok(owner) => owner,
            Err(_) => return p.progress,
        },
        Err(_) => return p.progress,
    };
    match &owner {
        // a key this clapier kept aside (let go while away): the rabbit is
        // told to forget it (line::follow), and calls back open
        None if keyed => return p.progress,
        None => {}
        Some(h) => {
            let ours = match &p.household {
                Some(mine) => mine == h,
                None => match app.store.read().await {
                    Ok(mut d) => d.role(&p.account, h).await.ok().flatten().is_some(),
                    Err(_) => false,
                },
            };
            if !ours {
                warn!("🐰 {mac} called with a claim token, but another household owns it: refused");
                app.audit(
                    Entry::new("rabbit.claim_refused")
                        .account(&p.account)
                        .rabbit(mac)
                        .ip(ip),
                )
                .await;
                return Progress::Taken;
            }
            if keyed {
                // its household's already, with its key: nothing to do
                return Progress::Keyed;
            }
        }
    }
    // A rabbit holding a key this clapier does not know takes a new one
    // only within two minutes of a press during a `claim` (garenne): it
    // blinks, the person presses.
    if line.stale_key {
        app.claim_tokens.set(token, Progress::Press);
        let nonce = secret::hex(&secret::random::<8>());
        let pressed = crate::orders::send_on(app, mac, Road::Line(id), &format!("claim {nonce}"))
            .await
            .is_ok_and(|reply| reply.starts_with("claim pressed"));
        if !pressed {
            return Progress::Waiting;
        }
    }
    match crate::claim::settle(app, mac, &p.account, p.household.as_ref(), ip, Some(id)).await {
        Ok(()) => {
            info!("🐰 {mac} claimed by its token");
            Progress::Claimed
        }
        Err(e) => {
            warn!("🐰 {mac}: its token's claim not kept: {}", e.code);
            if e.code == "claim_taken" {
                Progress::Taken
            } else {
                Progress::Waiting
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_seventy_bits_of_base32() {
        let t = Tokens::new(TOKEN_TTL);
        let a = Id::new();
        let token = t.issue(&a, None).unwrap();
        assert!(well_formed(&token), "{token}");
        assert_eq!(token.len() * 5, 70);
        assert!(!well_formed("ABCDEFGHIJKLMN"));
        assert!(!well_formed("abcdefghijklm1"));
        assert!(!well_formed("abcdefghijklm"));
    }

    #[test]
    fn the_field_fits_the_setup_page() {
        let token = "abcdefghijklmn";
        assert_eq!(
            field("clapier.synthe.se/vl", token).as_deref(),
            Some("clapier.synthe.se/vl/c/abcdefghijklmn")
        );
        assert_eq!(
            field("192.168.1.103:8080/vl/", token).as_deref(),
            Some("192.168.1.103:8080/vl/c/abcdefghijklmn")
        );
        // 39 characters fit, 40 do not
        let fits = format!("{}/vl", "a".repeat(39 - 3 - 3 - TOKEN_LEN));
        assert_eq!(field(&fits, token).map(|f| f.len()), Some(39));
        let over = format!("{}/vl", "a".repeat(40 - 3 - 3 - TOKEN_LEN));
        assert_eq!(field(&over, token), None);
        assert_eq!(field("192.168.1.103", token), None, "not under /vl");
    }

    #[test]
    fn a_token_serves_one_rabbit_and_expires() {
        let t = Tokens::new(Duration::from_millis(50));
        let a = Id::new();
        let token = t.issue(&a, None).unwrap();
        assert!(matches!(t.bind(&token, "0019db000001"), Bind::Ready(_)));
        assert!(matches!(t.bind(&token, "0019db000001"), Bind::Busy));
        t.done(&token, Progress::Claimed);
        assert!(matches!(t.bind(&token, "0019db000002"), Bind::Other(_)));
        assert!(matches!(t.bind(&token, "0019db000001"), Bind::Ready(_)));
        std::thread::sleep(Duration::from_millis(60));
        assert!(matches!(t.bind(&token, "0019db000001"), Bind::Unknown));
    }

    #[test]
    fn an_account_holds_a_few_tokens_at_most() {
        let t = Tokens::new(TOKEN_TTL);
        let a = Id::new();
        let first = t.issue(&a, None).unwrap();
        for _ in 0..PER_ACCOUNT {
            t.issue(&a, None).unwrap();
        }
        assert!(t.look(&first).is_none(), "the oldest went");
    }
}
