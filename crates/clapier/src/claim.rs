//! Claiming a rabbit: it becomes a household's once someone proves
//! having it at hand.
//!
//! **On a hosted clapier (`--hosted`), only a claim token proves it**
//! (`claim_token.rs`): a secret the person's phone writes into the
//! rabbit's own setup page, which the rabbit then calls with. Nothing a
//! stranger on the internet can send (a fetch in the rabbit's name, a
//! line opened in its name, an address) proves anything there, and the
//! two proofs below are off.
//!
//! **At home**, two more proofs, with what garenne does today:
//!
//! - **Colours** (anywhere the rabbit takes orders): its three body
//!   lights show three colours out of six, the person picks them out,
//!   then three more. 6⁶ = 46 656 possible answers, one try per
//!   challenge, five failed tries per rabbit an hour: guessing takes
//!   years. The lights go out whatever the outcome.
//! - **Its button** (where clapier hears the rabbit's log channel, a home
//!   network): one press on its head while the claim waits. garenne
//!   already says `button: click` there.
//!
//! Who may try: someone signed in, near the rabbit (the same address, or
//! both on a local network: `access::nearby`), for a rabbit nobody owns,
//! whose name no two lines dispute (`line::Lines::contested`). The claim
//! picks one road when it starts (`orders::Road`): the line that is up
//! then, by its id, near the person; else the LAN control port at the
//! rabbit's private address. Its lights, its `claim` verb, the press
//! that answers and the key that follows all keep to that road: a line
//! that takes over meanwhile is someone else.
//! A rabbit nobody owns meanwhile gets garenne and the tribe's files, and
//! takes no order but a claim's lights.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, post},
};
use clapier_accounts::{Id, Role, audit::Entry, limits::Rule};

use crate::orders::Road;
use crate::{ApiError, AppState, access, access::Signed, mac_ok, too_many};

/// The colours a rabbit shows, as the page names them (by their place
/// here) and as its lights take them.
pub const PALETTE: [&str; 6] = ["ff0000", "00ff00", "0000ff", "ffcc00", "ff00ff", "ffffff"];
/// The body's three lights, left to right as one faces the rabbit.
const LIGHTS: [u8; 3] = [3, 2, 1];
pub const ROUNDS: usize = 2;
/// How long a claim waits for its proof.
pub const CLAIM_TTL: Duration = Duration::from_secs(180);
const FAILS: Rule = Rule::per_minutes(5, 60);
const STARTS: Rule = Rule::per_minutes(20, 60);

#[derive(Clone, Debug)]
enum Proof {
    Colours {
        rounds: [[u8; 3]; ROUNDS],
        shown: usize,
        answers: Vec<[u8; 3]>,
    },
    Button,
}

#[derive(Clone, Debug)]
struct Challenge {
    account: Id,
    household: Option<Id>,
    proof: Proof,
    /// The one road its orders, its press and its key take.
    road: Road,
    started: Instant,
}

/// The claims under way, one per rabbit.
#[derive(Default)]
pub struct Claims {
    open: Mutex<HashMap<String, Challenge>>,
}

impl Claims {
    fn get(&self, mac: &str) -> Option<Challenge> {
        let mut open = self.open.lock().expect("claims lock");
        open.retain(|_, c| c.started.elapsed() < CLAIM_TTL);
        open.get(mac).cloned()
    }
    fn put(&self, mac: &str, c: Challenge) {
        self.open
            .lock()
            .expect("claims lock")
            .insert(mac.to_string(), c);
    }
    fn end(&self, mac: &str) -> Option<Challenge> {
        self.open.lock().expect("claims lock").remove(mac)
    }
}

/// A rabbit nobody owns, near the person asking.
#[derive(serde::Serialize, Debug)]
pub struct Nearby {
    mac: String,
    boot_s: Option<u64>,
    pulse_s: Option<u64>,
    /// Its log channel is heard: it can be claimed by its button.
    button: bool,
}

/// Its presses reach clapier over `road`: the line it holds (it says
/// them there), or its log channel, heard on the LAN.
fn heard(app: &AppState, mac: &str, road: Road) -> bool {
    match road {
        Road::Line(_) => true,
        Road::Lan(ip) => app.fleet.get(mac).is_some_and(|r| {
            r.ip == ip
                && r.last_pulse
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(10))
        }),
    }
}

/// The road a claim of `mac` by a person at `person` would take, if the
/// rabbit is near them: its line (the one up now, its caller near the
/// person), else its private address on the LAN. `None` on a hosted
/// clapier, where no address proves anything, and for a MAC two lines
/// dispute.
fn road_to(app: &AppState, person: IpAddr, mac: &str) -> Option<Road> {
    if app.hosted || app.line.contested(mac) {
        return None;
    }
    if let Some(line) = app.line.hub.line(mac) {
        return access::nearby(person, line.peer.ip()).then_some(Road::Line(line.id));
    }
    app.fleet
        .get(mac)
        .filter(|r| access::nearby(person, r.ip) && crate::orders::on_lan(r.ip))
        .map(|r| Road::Lan(r.ip))
}

/// `owned`: every rabbit somebody owns (`Db::owned_macs`). Empty on a
/// hosted clapier: an address proves nothing there, and what one would
/// list is whoever last asked in a rabbit's name.
pub fn nearby(app: &AppState, person: IpAddr, owned: &[String]) -> Vec<Nearby> {
    if app.hosted {
        return Vec::new();
    }
    app.fleet
        .snapshot()
        .into_iter()
        .filter_map(|r| {
            let mac = r.mac.clone()?;
            if owned.contains(&mac) {
                return None;
            }
            let road = road_to(app, person, &mac)?;
            Some(Nearby {
                button: heard(app, &mac, road),
                boot_s: r.last_boot.map(|t| t.elapsed().as_secs()),
                pulse_s: r.last_pulse.map(|t| t.elapsed().as_secs()),
                mac,
            })
        })
        .take(20)
        .collect()
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/claim", post(api_start))
        .route("/api/claim/answer", post(api_answer))
        .route("/api/claim/{mac}", delete(api_cancel))
}

#[derive(serde::Deserialize)]
pub struct StartRequest {
    mac: String,
    /// The household it will join; unset, the person's own.
    #[serde(default)]
    household: Option<String>,
    proof: String,
}

#[derive(serde::Serialize, Debug, PartialEq, Eq)]
pub struct Started {
    proof: &'static str,
    /// For colours: the round showing now, from 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    round: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rounds: Option<usize>,
    expires_s: u64,
    /// For colours: the palette the page offers, in order.
    #[serde(skip_serializing_if = "Option::is_none")]
    palette: Option<&'static [&'static str]>,
}

fn draw() -> [u8; 3] {
    let r = clapier_accounts::secret::random::<3>();
    // 256 is not a multiple of 6: draw again what would favour a colour
    r.map(|b| {
        let mut b = b;
        while b >= 252 {
            b = clapier_accounts::secret::random::<1>()[0];
        }
        b % PALETTE.len() as u8
    })
}

/// One order of a claim, over its road only.
async fn order_on(app: &AppState, mac: &str, road: Road, cmd: &str) -> Result<String, ApiError> {
    crate::orders::send_on(app, mac, road, cmd)
        .await
        .map_err(|why| match why {
            crate::orders::NoReply::Unreachable => {
                ApiError::new(StatusCode::CONFLICT, "rabbit_away")
            }
            crate::orders::NoReply::Silent => {
                ApiError::new(StatusCode::GATEWAY_TIMEOUT, "no_reply")
            }
        })
}

/// The colours of a round on the rabbit's three body lights.
async fn show(app: &AppState, mac: &str, road: Road, colours: [u8; 3]) -> Result<(), ApiError> {
    for (light, c) in LIGHTS.iter().zip(colours) {
        order_on(
            app,
            mac,
            road,
            &format!("led {light} {}", PALETTE[c as usize]),
        )
        .await?;
    }
    Ok(())
}

async fn lights_out(app: &AppState, mac: &str, road: Road) {
    for light in LIGHTS {
        let _ = order_on(app, mac, road, &format!("led {light} 000000")).await;
    }
}

/// The rabbit `mac` as a claim sees it: nobody's (or the person's
/// household's, its key lost), near the person, and the road to it.
async fn claimable(app: &AppState, me: &Signed, mac: &str) -> Result<Road, ApiError> {
    if !mac_ok(mac) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "bad_mac"));
    }
    if app.hosted {
        // an address, a line in a name, a press said on it: nothing a
        // stranger cannot send proves anything here (docs/accounts.md)
        return Err(ApiError::new(StatusCode::FORBIDDEN, "claim_by_token"));
    }
    let owner = app.store.read().await?.household_of(mac).await?;
    if let Some(household) = owner {
        // its own household pairs it again when it lost its key (its
        // setup page forgot it, or it was claimed elsewhere meanwhile):
        // its line is up and not keyed (docs/line.md)
        let lost = app.line.hub.line(mac).is_some_and(|l| !l.keyed);
        if !(lost && me.role_in(app, &household).await.is_ok()) {
            return Err(ApiError::new(StatusCode::CONFLICT, "claim_taken"));
        }
    }
    if app.line.contested(mac) {
        return Err(ApiError::new(StatusCode::CONFLICT, "claim_contested"));
    }
    road_to(app, me.ip, mac).ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "unknown_rabbit"))
}

async fn api_start(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Json(req): Json<StartRequest>,
) -> Result<Json<Started>, ApiError> {
    let road = claimable(&app, &me, &req.mac).await?;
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
        .check(&format!("claim-fail:{}", req.mac), FAILS)
        .map_err(too_many)?;
    app.limits
        .take(&format!("claim-start:{}", me.account.id), STARTS)
        .map_err(too_many)?;
    if let Some(other) = app.claims.get(&req.mac)
        && other.account != me.account.id
    {
        return Err(ApiError::new(StatusCode::CONFLICT, "claim_busy"));
    }
    let expires_s = CLAIM_TTL.as_secs();
    let started = match req.proof.as_str() {
        "colours" => {
            let rounds = [draw(), draw()];
            show(&app, &req.mac, road, rounds[0]).await?;
            app.claims.put(
                &req.mac,
                Challenge {
                    account: me.account.id.clone(),
                    household,
                    proof: Proof::Colours {
                        rounds,
                        shown: 0,
                        answers: Vec::new(),
                    },
                    road,
                    started: Instant::now(),
                },
            );
            Started {
                proof: "colours",
                round: Some(1),
                rounds: Some(ROUNDS),
                expires_s,
                palette: Some(&PALETTE),
            }
        }
        "button" => {
            if !heard(&app, &req.mac, road) {
                return Err(ApiError::new(StatusCode::CONFLICT, "button_unheard"));
            }
            app.claims.put(
                &req.mac,
                Challenge {
                    account: me.account.id.clone(),
                    household,
                    proof: Proof::Button,
                    road,
                    started: Instant::now(),
                },
            );
            // Over its line, the rabbit is asked to blink and wait for a
            // press (garenne's `claim` verb): its answer is the press,
            // said by the very line the order went out on (by its id).
            if let Road::Line(_) = road {
                let (app, mac) = (app.clone(), req.mac.clone());
                let nonce = clapier_accounts::secret::hex(&clapier_accounts::secret::random::<8>());
                tokio::spawn(async move {
                    if let Ok(reply) = order_on(&app, &mac, road, &format!("claim {nonce}")).await
                        && reply.starts_with("claim pressed")
                    {
                        pressed(&app, &mac, road).await;
                    }
                });
            }
            Started {
                proof: "button",
                round: None,
                rounds: None,
                expires_s,
                palette: None,
            }
        }
        _ => return Err(ApiError::new(StatusCode::BAD_REQUEST, "claim_proof")),
    };
    Ok(Json(started))
}

#[derive(serde::Deserialize)]
pub struct AnswerRequest {
    mac: String,
    colours: [u8; 3],
}

#[derive(serde::Serialize)]
pub struct Answered {
    /// The next round to look at, or none: claimed.
    round: Option<usize>,
    claimed: bool,
}

async fn api_answer(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Json(req): Json<AnswerRequest>,
) -> Result<Json<Answered>, ApiError> {
    let gone = || ApiError::new(StatusCode::NOT_FOUND, "claim_gone");
    let mut c = app
        .claims
        .get(&req.mac)
        .filter(|c| c.account == me.account.id)
        .ok_or_else(gone)?;
    let Proof::Colours {
        rounds,
        shown,
        answers,
    } = &mut c.proof
    else {
        return Err(gone());
    };
    answers.push(req.colours);
    let (rounds, at, right) = (*rounds, *shown, answers.as_slice() == rounds.as_slice());
    if at + 1 < ROUNDS {
        // the next round, whatever this one's answer: nothing is said
        // before the end, so no round can be guessed alone
        if let Proof::Colours { shown, .. } = &mut c.proof {
            *shown += 1;
        }
        app.claims.put(&req.mac, c.clone());
        if let Err(e) = show(&app, &req.mac, c.road, rounds[at + 1]).await {
            app.claims.end(&req.mac);
            lights_out(&app, &req.mac, c.road).await;
            return Err(e);
        }
        return Ok(Json(Answered {
            round: Some(at + 2),
            claimed: false,
        }));
    }
    app.claims.end(&req.mac);
    lights_out(&app, &req.mac, c.road).await;
    if !right {
        app.limits.hit(&format!("claim-fail:{}", req.mac));
        app.audit(
            Entry::new("rabbit.claim_failed")
                .account(&me.account.id)
                .rabbit(&req.mac)
                .ip(me.ip),
        )
        .await;
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "claim_wrong",
        ));
    }
    settle(
        &app,
        &req.mac,
        &c.account,
        c.household.as_ref(),
        me.ip,
        match c.road {
            Road::Line(id) => Some(id),
            Road::Lan(_) => None,
        },
    )
    .await?;
    Ok(Json(Answered {
        round: None,
        claimed: true,
    }))
}

async fn api_cancel(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path(mac): Path<String>,
) -> StatusCode {
    if let Some(c) = app.claims.get(&mac).filter(|c| c.account == me.account.id) {
        app.claims.end(&mac);
        lights_out(&app, &mac, c.road).await;
    }
    StatusCode::NO_CONTENT
}

/// A press heard on the LAN's log channel, from `ip`: the proof a
/// button claim waits for, if one waits on that very address. Never on
/// a hosted clapier (its log channel is not heard at all: anyone on the
/// internet can send a datagram saying anything).
pub async fn button_pressed(app: &AppState, ip: IpAddr) {
    if app.hosted || !access::is_local(ip) {
        return;
    }
    let Some(mac) = app
        .fleet
        .snapshot()
        .into_iter()
        .find(|r| r.ip == ip)
        .and_then(|r| r.mac)
    else {
        return;
    };
    pressed(app, &mac, Road::Lan(ip)).await;
}

/// A press of rabbit `mac` that came by `road`: the proof a button claim
/// waits for, if one waits on that same road (its line by id, or its
/// LAN address). A press said by another line, one that took over since
/// the claim began, is nobody's proof.
async fn pressed(app: &AppState, mac: &str, road: Road) {
    let mac = mac.to_string();
    let Some(c) = app
        .claims
        .get(&mac)
        .filter(|c| matches!(c.proof, Proof::Button) && c.road == road)
    else {
        return;
    };
    app.claims.end(&mac);
    let (ip, line) = match road {
        Road::Line(id) => (
            app.line
                .hub
                .line(&mac)
                .filter(|l| l.id == id)
                .map(|l| l.peer.ip()),
            Some(id),
        ),
        Road::Lan(ip) => (Some(ip), None),
    };
    let Some(ip) = ip else {
        tracing::warn!("claim of {mac} by its button: its line is gone or replaced, nothing kept");
        return;
    };
    if let Err(e) = settle(app, &mac, &c.account, c.household.as_ref(), ip, line).await {
        tracing::warn!("claim of {mac} by its button not kept: {}", e.code);
    }
}

/// The proof given: the rabbit joins the household, with a new key; or,
/// already the household's, it is handed its key again. `line`: the line
/// (by its id) the proof came by, the only one the key may go over; none
/// for a proof by the LAN, whose rabbit takes its key at its next call
/// from the LAN (home only, `line::call_in`).
pub(crate) async fn settle(
    app: &AppState,
    mac: &str,
    account: &Id,
    household: Option<&Id>,
    ip: IpAddr,
    line: Option<u64>,
) -> Result<(), ApiError> {
    // already the household's (paired again): its key handed back, over
    // the line that proved it and no other
    if app.store.rabbit_key(mac).is_some() {
        let Some(id) = line else {
            return Ok(());
        };
        if !crate::line::hand_key_on(app, mac, id) {
            return Err(ApiError::new(StatusCode::CONFLICT, "rabbit_away"));
        }
        app.audit(
            Entry::new("rabbit.key_handed_back")
                .account(account)
                .rabbit(mac)
                .ip(ip),
        )
        .await;
        let _ = crate::orders::send_on(app, mac, Road::Line(id), "dance").await;
        return Ok(());
    }
    let mut d = app.store.write().await?;
    let household = match household {
        Some(h) if d.role(account, h).await?.is_some() => h.clone(),
        Some(_) => return Err(ApiError::new(StatusCode::NOT_FOUND, "unknown_household")),
        None => match d
            .households_of(account)
            .await?
            .into_iter()
            .find(|(_, role)| *role == Role::Owner)
        {
            Some((h, _)) => h.id,
            None => {
                let own = d
                    .account(account)
                    .await?
                    .map(|a| clapier_accounts::default_household_name(&a.login, &a.locale))
                    .unwrap_or_default();
                d.create_household(&own, account).await?
            }
        },
    };
    d.claim(mac, &household, Some(account)).await?;
    d.commit().await?;
    app.limits.clear(&format!("claim-fail:{mac}"));
    app.audit(
        Entry::new("rabbit.claimed")
            .account(account)
            .household(&household)
            .rabbit(mac)
            .ip(ip),
    )
    .await;
    // its key, over the line that proved it (docs/line.md), and a
    // salute: the rabbit says it understood
    match line {
        Some(id) => {
            if !crate::line::hand_key_on(app, mac, id) {
                tracing::warn!("🐰 {mac} claimed, its line gone or replaced: no key handed now");
            }
            let _ = crate::orders::send_on(app, mac, Road::Line(id), "dance").await;
        }
        None => {
            let _ = crate::orders::send_on(app, mac, Road::Lan(ip), "dance").await;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_stay_in_the_palette() {
        for _ in 0..200 {
            assert!(draw().iter().all(|&c| (c as usize) < PALETTE.len()));
        }
    }
}
