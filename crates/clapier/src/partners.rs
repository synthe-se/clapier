//! Rabbits paired ("mariage d'oreilles"): a hand moves one rabbit's ears,
//! its partner's ears go to the same place. `docs/partners.md` is the
//! reference.
//!
//! - **What the rabbit says.** garenne finds again where a hand left its
//!   ears (it drives them to their notch and back, `garenne/ears.mtl`)
//!   and says it once: `ears A B`, an EVENT on its line, and `ears: A B`
//!   on its log channel at home. Positions are its own (0..16, `-` for an
//!   ear it does not know).
//! - **What the burrow does.** The positions are read against the
//!   rabbit's "ears up" reference (`ears-up`, the app's calibration),
//!   carried to the partner's own reference, and sent to it as one `ears`
//!   order, through `clapier::order` like every gesture. A partner away
//!   (no line, not heard on the home network for ten seconds) is passed
//!   over: nothing is kept for later.
//! - **No echo.** The partner's motors are the motors, not a hand:
//!   garenne never reports a move it drove, nor the ear's momentum just
//!   after it stopped. Here, belt and braces: whatever a rabbit says
//!   within [`GUARD`] of being moved by its partner is not carried back.
//! - **The wall.** Only an owner pairs, and only two rabbits of a
//!   household of theirs (`Db::pair_within`); across households, a
//!   relation both accepted (`relations.rs`). A rabbit nobody may drive is
//!   never named here: the refusals are the wall's (`unknown_rabbit`).

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use clapier_accounts::{Id, Role, audit::Entry};
use serde::{Deserialize, Serialize};
use tracing::info;

use crate::access::Signed;
use crate::{ApiError, AppState, mac_ok, read_ears_up, read_name};

/// How long what a rabbit says is taken for its own motors' doing after
/// its partner moved it: a full turn to calibrate, another to arrive.
pub const GUARD: Duration = Duration::from_secs(10);

/// A rabbit not heard for this long is away (the web app's own measure
/// of awake: a rabbit at home pulses every two seconds).
pub const AWAKE: Duration = Duration::from_secs(10);

/// Positions on an ear's wheel.
const HOLES: i16 = 17;

/// Two ears, each a position or unknown.
pub type Pose = [Option<u8>; 2];

/// What a rabbit says once its ears are found again: `A B`, each 0..16
/// or `-`. Anything else is not a pose.
pub fn parse_pose(text: &str) -> Option<Pose> {
    let mut words = text.split_whitespace();
    let mut ear = || -> Option<Option<u8>> {
        match words.next()? {
            "-" => Some(None),
            w => w.parse::<u8>().ok().filter(|&p| p < 17).map(Some),
        }
    };
    let pose = [ear()?, ear()?];
    words.next().is_none().then_some(pose)
}

/// A pose read against one rabbit's "ears up" and carried to another's.
pub fn carry(pose: Pose, from_up: [u8; 2], to_up: [u8; 2]) -> Pose {
    std::array::from_fn(|i| {
        pose[i].map(|p| {
            let rel = i16::from(p) - i16::from(from_up[i]) + i16::from(to_up[i]);
            u8::try_from(rel.rem_euclid(HOLES)).expect("within a turn")
        })
    })
}

/// The order that puts a rabbit's ears in `pose`.
pub fn ears_verb(pose: Pose) -> String {
    let ear = |p: Option<u8>| p.map_or_else(|| "-".to_string(), |p| p.to_string());
    format!("ears {} {}", ear(pose[0]), ear(pose[1]))
}

/// What became of a move heard from a rabbit: the live hint.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Carried {
    /// No partner.
    Alone,
    /// Its own motion, its partner having just moved it.
    Echo,
    /// The partner was away: passed over.
    Away,
    /// Sent; the answer not in yet.
    Sent,
    /// The partner took the order.
    Followed,
    /// The partner did not answer.
    Silent,
}

#[derive(Clone, Debug)]
pub struct Moved {
    pub at: Instant,
    pub pose: Pose,
    pub carried: Carried,
}

/// The burrow's memory of pairs in motion. In memory only: a restart
/// forgets the last moves, which only ever served a hint.
#[derive(Default)]
pub struct Partners {
    /// When each rabbit was last moved by its partner.
    driven: Mutex<HashMap<String, Instant>>,
    /// The last move each rabbit's hand made, and what became of it.
    moved: Mutex<HashMap<String, Moved>>,
}

/// One entry per rabbit heard: bounded by the fleet.
const KEPT: usize = 100_000;

impl Partners {
    fn note(&self, mac: &str, pose: Pose, carried: Carried) {
        let mut moved = self.moved.lock().expect("moved");
        if moved.len() < KEPT || moved.contains_key(mac) {
            moved.insert(
                mac.to_string(),
                Moved {
                    at: Instant::now(),
                    pose,
                    carried,
                },
            );
        }
    }

    fn settle(&self, mac: &str, carried: Carried) {
        if let Some(m) = self.moved.lock().expect("moved").get_mut(mac) {
            m.carried = carried;
        }
    }

    pub fn last_moved(&self, mac: &str) -> Option<Moved> {
        self.moved.lock().expect("moved").get(mac).cloned()
    }

    fn driven_lately(&self, mac: &str) -> bool {
        self.driven
            .lock()
            .expect("driven")
            .get(mac)
            .is_some_and(|at| at.elapsed() < GUARD)
    }

    fn drive(&self, mac: &str) {
        let mut driven = self.driven.lock().expect("driven");
        driven.retain(|_, at| at.elapsed() < GUARD);
        driven.insert(mac.to_string(), Instant::now());
    }
}

/// Whether an order would reach `mac` now: its line is up, or it was
/// heard on the home network within [`AWAKE`].
pub fn reachable(app: &AppState, mac: &str) -> bool {
    if app.line.hub.is_up(mac) {
        return true;
    }
    app.fleet.snapshot().iter().any(|r| {
        r.mac.as_deref() == Some(mac)
            && crate::orders::on_lan(r.ip)
            && [r.last_pulse, r.last_status, r.last_boot]
                .into_iter()
                .flatten()
                .any(|at| at.elapsed() < AWAKE)
    })
}

fn ears_up(app: &AppState, mac: &str) -> [u8; 2] {
    app.tree
        .overlay
        .as_deref()
        .and_then(|o| read_ears_up(o, mac))
        .unwrap_or([0, 0])
}

/// A rabbit says where a hand left its ears (`ears A B`, over its line):
/// carried to its partner, if it has one, now or never.
pub async fn heard(app: &Arc<AppState>, mac: &str, text: &str) {
    let Some(pose) = parse_pose(text) else {
        return;
    };
    let parts = &app.partners;
    if parts.driven_lately(mac) {
        parts.note(mac, pose, Carried::Echo);
        return;
    }
    let partner = match app.store.read().await {
        Ok(mut d) => d.partner_of(mac).await.ok().flatten(),
        Err(_) => None,
    };
    let Some(partner) = partner.map(|p| p.partner) else {
        parts.note(mac, pose, Carried::Alone);
        return;
    };
    if !reachable(app, &partner) {
        info!("🐰 {mac}: ears moved, {partner} away, passed over");
        parts.note(mac, pose, Carried::Away);
        return;
    }
    let to = carry(pose, ears_up(app, mac), ears_up(app, &partner));
    if to == [None, None] {
        parts.note(mac, pose, Carried::Alone);
        return;
    }
    let verb = ears_verb(to);
    parts.drive(&partner);
    parts.note(mac, pose, Carried::Sent);
    info!("🐰 {mac}: ears moved by hand, {partner} follows ({verb})");
    let (app, mac) = (app.clone(), mac.to_string());
    tokio::spawn(async move {
        let carried = match crate::order(&app, &partner, &verb).await {
            Ok(reply) if reply.starts_with("ok") => Carried::Followed,
            Ok(_) | Err(_) => Carried::Silent,
        };
        app.partners.settle(&mac, carried);
    });
}

/// The same said on the home network's log channel (`ears: A B`), by the
/// rabbit living at `ip`. A rabbit whose line is up says it there too:
/// the line is the one heard then (it is keyed; the broadcast is not).
pub async fn heard_on_lan(app: &Arc<AppState>, ip: IpAddr, text: &str) {
    if !crate::orders::on_lan(ip) {
        return;
    }
    // the rabbit living there without a line (one with a line is heard
    // on it); a home network gives each rabbit its own address
    let Some(mac) = app
        .fleet
        .snapshot()
        .into_iter()
        .filter(|r| r.ip == ip)
        .filter_map(|r| r.mac)
        .find(|mac| !app.line.hub.is_up(mac))
    else {
        return;
    };
    heard(app, &mac, text).await;
}

// ── the web app's side ──

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/partners", get(api_partners))
        .route(
            "/api/rabbits/{mac}/partner",
            post(api_pair).delete(api_unpair),
        )
}

/// A partner as the person may see it: a rabbit of their own household
/// by its MAC; one of another household by its name only.
#[derive(Serialize)]
pub struct PartnerView {
    /// Its MAC, when it is one of the person's own rabbits.
    mac: Option<String>,
    name: Option<String>,
    /// The other household's name, when the pair crosses two.
    household: Option<String>,
    relation: Option<Id>,
    /// Heard lately, or holding its line: a move would reach it.
    awake: bool,
    since: u64,
    /// Seconds since a hand last moved its ears.
    moved_s: Option<u64>,
}

#[derive(Serialize)]
pub struct PairView {
    mac: String,
    partner: Option<PartnerView>,
    /// Seconds since a hand last moved this rabbit's ears, and what
    /// became of it.
    moved_s: Option<u64>,
    carried: Option<Carried>,
}

#[derive(Serialize)]
pub struct PartnersView {
    /// A voice can be sent (the burrow has LAME); else library sounds only.
    voice: bool,
    rabbits: Vec<PairView>,
    relations: Vec<crate::relations::RelationView>,
    blocks: Vec<crate::relations::BlockView>,
}

async fn api_partners(
    State(app): State<Arc<AppState>>,
    me: Signed,
) -> Result<Json<PartnersView>, ApiError> {
    let overlay = app.tree.overlay.clone();
    let name_of = |mac: &str| overlay.as_deref().and_then(|o| read_name(o, mac));
    let mut d = app.store.read().await?;
    let mine = d.rabbits_of(&me.account.id).await?;
    let mut rabbits = Vec::with_capacity(mine.len());
    for o in &mine {
        let partner = match d.partner_of(&o.mac).await? {
            Some(p) => {
                let own = mine.iter().any(|m| m.mac == p.partner);
                let household = match (&p.relation, own) {
                    (Some(_), false) => match d.household_of(&p.partner).await? {
                        Some(h) => d.household(&h).await?.map(|h| h.name),
                        None => None,
                    },
                    _ => None,
                };
                let moved = app.partners.last_moved(&p.partner);
                Some(PartnerView {
                    mac: own.then(|| p.partner.clone()),
                    name: name_of(&p.partner),
                    household,
                    relation: p.relation,
                    awake: reachable(&app, &p.partner),
                    since: p.since,
                    moved_s: moved.map(|m| m.at.elapsed().as_secs()),
                })
            }
            None => None,
        };
        let moved = app.partners.last_moved(&o.mac);
        rabbits.push(PairView {
            mac: o.mac.clone(),
            partner,
            moved_s: moved.as_ref().map(|m| m.at.elapsed().as_secs()),
            carried: moved.map(|m| m.carried),
        });
    }
    let (relations, blocks) = crate::relations::views(&app, &me, &mut d).await?;
    Ok(Json(PartnersView {
        voice: app.messages.ready(),
        rabbits,
        relations,
        blocks,
    }))
}

#[derive(Deserialize)]
pub struct PairRequest {
    /// The other rabbit, of the same household.
    partner: String,
}

/// The rabbit `mac`, when the person may drive it and owns its household.
async fn owned_rabbit(
    app: &AppState,
    me: &Signed,
    mac: &str,
) -> Result<clapier_accounts::Ownership, ApiError> {
    if !mac_ok(mac) {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "unknown_rabbit"));
    }
    let o = me.rabbit(app, mac).await?;
    match me.role_in(app, &o.household).await? {
        Role::Owner => Ok(o),
        Role::Member => Err(ApiError::new(StatusCode::FORBIDDEN, "owners_only")),
    }
}

/// An owner pairs two rabbits of a household of theirs.
async fn api_pair(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path(mac): Path<String>,
    Json(req): Json<PairRequest>,
) -> Result<StatusCode, ApiError> {
    let o = owned_rabbit(&app, &me, &mac).await?;
    if !mac_ok(&req.partner) {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "unknown_rabbit"));
    }
    let mut d = app.store.write().await?;
    d.pair_within(&o.household, &mac, &req.partner, &me.account.id)
        .await
        .map_err(|f| match f {
            // the wall: another household's rabbit is an unknown one
            clapier_accounts::store::Fail::Refused("unknown_rabbit") => {
                ApiError::new(StatusCode::NOT_FOUND, "unknown_rabbit")
            }
            f => f.into(),
        })?;
    d.commit().await?;
    // a hold on their heads talks from now on
    crate::messages::tell_talk(&app, &mac, false);
    crate::messages::tell_talk(&app, &req.partner, false);
    app.audit(
        Entry::new("partner.paired")
            .account(&me.account.id)
            .household(&o.household)
            .rabbit(&mac)
            .ip(me.ip),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

/// An owner unpairs a rabbit of theirs (the pair goes for both sides).
async fn api_unpair(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path(mac): Path<String>,
) -> Result<StatusCode, ApiError> {
    let o = owned_rabbit(&app, &me, &mac).await?;
    let mut d = app.store.write().await?;
    let partner = d.partner_of(&mac).await?.map(|p| p.partner);
    let was = d.unpair(&o.household, &mac).await?;
    d.commit().await?;
    // a hold on their heads is their reboot again
    crate::messages::tell_talk(&app, &mac, false);
    if let Some(partner) = &partner {
        crate::messages::tell_talk(&app, partner, false);
    }
    if was {
        app.audit(
            Entry::new("partner.unpaired")
                .account(&me.account.id)
                .household(&o.household)
                .rabbit(&mac)
                .ip(me.ip),
        )
        .await;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pose_is_two_ears_each_known_or_not() {
        assert_eq!(parse_pose("5 3"), Some([Some(5), Some(3)]));
        assert_eq!(parse_pose("16 -"), Some([Some(16), None]));
        assert_eq!(parse_pose("- -"), Some([None, None]));
        for bad in ["", "5", "5 3 1", "17 0", "a b", "-1 0", "5,3"] {
            assert_eq!(parse_pose(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_pose_is_carried_from_one_rabbits_up_to_the_others() {
        // the same up: the same positions
        assert_eq!(
            carry([Some(5), Some(3)], [0, 0], [0, 0]),
            [Some(5), Some(3)]
        );
        // ears up at 2,15 on one and 0,1 on the other: up stays up
        assert_eq!(
            carry([Some(2), Some(15)], [2, 15], [0, 1]),
            [Some(0), Some(1)]
        );
        // four holes down from up, on each, across the wheel's end
        assert_eq!(
            carry([Some(6), Some(2)], [2, 15], [14, 1]),
            [Some(1), Some(5)]
        );
        // an ear unknown stays unknown
        assert_eq!(carry([None, Some(4)], [3, 3], [5, 5]), [None, Some(6)]);
        assert_eq!(ears_verb([Some(1), None]), "ears 1 -");
    }
}
