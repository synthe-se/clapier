//! Claiming a rabbit: it becomes a household's once someone proves
//! having it at hand. Two proofs, with what garenne does today:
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
//! both on a local network: `access::nearby`), for a rabbit nobody owns.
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

use crate::{ApiError, AppState, access, access::Signed, mac_ok, order, too_many};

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

/// Its presses reach clapier: its log channel is heard (a home
/// network), or it holds a line, over which it says them.
fn heard(app: &AppState, r: &clapier_fleet::Rabbit) -> bool {
    r.last_pulse
        .is_some_and(|t| t.elapsed() < Duration::from_secs(10))
        || r.mac.as_deref().is_some_and(|m| app.line.hub.is_up(m))
}

/// `owned`: every rabbit somebody owns (`Db::owned_macs`).
pub fn nearby(app: &AppState, person: IpAddr, owned: &[String]) -> Vec<Nearby> {
    app.fleet
        .snapshot()
        .into_iter()
        .filter(|r| access::nearby(person, r.ip))
        .filter_map(|r| {
            let mac = r.mac.clone()?;
            (!owned.contains(&mac)).then(|| Nearby {
                button: heard(app, &r),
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

/// The colours of a round on the rabbit's three body lights.
async fn show(app: &AppState, mac: &str, colours: [u8; 3]) -> Result<(), ApiError> {
    for (light, c) in LIGHTS.iter().zip(colours) {
        order(app, mac, &format!("led {light} {}", PALETTE[c as usize])).await?;
    }
    Ok(())
}

async fn lights_out(app: &AppState, mac: &str) {
    for light in LIGHTS {
        let _ = order(app, mac, &format!("led {light} 000000")).await;
    }
}

/// The rabbit `mac` as a claim sees it: nobody's, near the person.
async fn claimable(
    app: &AppState,
    me: &Signed,
    mac: &str,
) -> Result<clapier_fleet::Rabbit, ApiError> {
    if !mac_ok(mac) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "bad_mac"));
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
    app.fleet
        .snapshot()
        .into_iter()
        .find(|r| r.mac.as_deref() == Some(mac) && access::nearby(me.ip, r.ip))
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "unknown_rabbit"))
}

async fn api_start(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Json(req): Json<StartRequest>,
) -> Result<Json<Started>, ApiError> {
    let rabbit = claimable(&app, &me, &req.mac).await?;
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
            show(&app, &req.mac, rounds[0]).await?;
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
            if !heard(&app, &rabbit) {
                return Err(ApiError::new(StatusCode::CONFLICT, "button_unheard"));
            }
            app.claims.put(
                &req.mac,
                Challenge {
                    account: me.account.id.clone(),
                    household,
                    proof: Proof::Button,
                    started: Instant::now(),
                },
            );
            // Over its line, the rabbit is asked to blink and wait for a
            // press (garenne's `claim` verb): its answer is the press,
            // said by the very line the rabbit opened.
            if app.line.hub.is_up(&req.mac) {
                let (app, mac) = (app.clone(), req.mac.clone());
                let nonce = clapier_accounts::secret::hex(&clapier_accounts::secret::random::<8>());
                tokio::spawn(async move {
                    if let Ok(reply) = order(&app, &mac, &format!("claim {nonce}")).await
                        && reply.starts_with("claim pressed")
                        && let Some(ip) = app.line.hub.line(&mac).map(|l| l.peer.ip())
                    {
                        pressed(&app, &mac, ip).await;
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
        if let Err(e) = show(&app, &req.mac, rounds[at + 1]).await {
            app.claims.end(&req.mac);
            return Err(e);
        }
        return Ok(Json(Answered {
            round: Some(at + 2),
            claimed: false,
        }));
    }
    app.claims.end(&req.mac);
    lights_out(&app, &req.mac).await;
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
    settle(&app, &req.mac, &c, me.ip).await?;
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
    if app
        .claims
        .get(&mac)
        .is_some_and(|c| c.account == me.account.id)
    {
        app.claims.end(&mac);
        lights_out(&app, &mac).await;
    }
    StatusCode::NO_CONTENT
}

/// A press heard on the log channel, from `ip`: the proof a button claim
/// waits for, if one does.
pub async fn button_pressed(app: &AppState, ip: IpAddr) {
    let Some(mac) = app
        .fleet
        .snapshot()
        .into_iter()
        .find(|r| r.ip == ip)
        .and_then(|r| r.mac)
    else {
        return;
    };
    pressed(app, &mac, ip).await;
}

/// A press of rabbit `mac`, heard on its log channel or said over its
/// line: the proof a button claim waits for, if one does.
pub async fn pressed(app: &AppState, mac: &str, ip: IpAddr) {
    let mac = mac.to_string();
    let Some(c) = app
        .claims
        .get(&mac)
        .filter(|c| matches!(c.proof, Proof::Button))
    else {
        return;
    };
    app.claims.end(&mac);
    if let Err(e) = settle(app, &mac, &c, ip).await {
        tracing::warn!("claim of {mac} by its button not kept: {}", e.code);
    }
}

/// The proof given: the rabbit joins the household, with a new key; or,
/// already the household's, it is handed its key again.
async fn settle(app: &AppState, mac: &str, c: &Challenge, ip: IpAddr) -> Result<(), ApiError> {
    // already the household's (paired again): its key handed back
    if app.store.rabbit_key(mac).is_some() {
        crate::line::hand_key(app, mac);
        let _ = order(app, mac, "dance").await;
        return Ok(());
    }
    let mut d = app.store.write().await?;
    let household = match &c.household {
        Some(h) if d.role(&c.account, h).await?.is_some() => h.clone(),
        Some(_) => return Err(ApiError::new(StatusCode::NOT_FOUND, "unknown_household")),
        None => match d
            .households_of(&c.account)
            .await?
            .into_iter()
            .find(|(_, role)| *role == Role::Owner)
        {
            Some((h, _)) => h.id,
            None => {
                let own = d
                    .account(&c.account)
                    .await?
                    .map(|a| clapier_accounts::default_household_name(&a.login, &a.locale))
                    .unwrap_or_default();
                d.create_household(&own, &c.account).await?
            }
        },
    };
    d.claim(mac, &household, Some(&c.account)).await?;
    d.commit().await?;
    app.limits.clear(&format!("claim-fail:{mac}"));
    app.audit(
        Entry::new("rabbit.claimed")
            .account(&c.account)
            .household(&household)
            .rabbit(mac)
            .ip(ip),
    )
    .await;
    // its key, over the line that proved it (docs/line.md)
    crate::line::hand_key(app, mac);
    // a salute: the rabbit says it understood
    let _ = order(app, mac, "dance").await;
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
