//! Relations between households: what pairs across two of them stand
//! on (`docs/partners.md`). One household's owner makes an invitation (a
//! code, and a link carrying it: `/friends#CODE`), shown once, used once
//! within a week; an owner of another household takes it, or turns it
//! down, blocking its maker if they wish. Then each side offers one of
//! its rabbits; when both have, they are paired. Either side ends the
//! relation whenever it likes, and every pair on it goes with it.
//!
//! Nothing is shared before the invitation is taken: its taker sees the
//! name of the household that made it, its maker sees nothing until it
//! is taken. After, each sees the other household's name and the name of
//! the rabbit it offered; never its MAC, never anything else of it.

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, post},
};
use clapier_accounts::store::{Db, Fail};
use clapier_accounts::{Id, audit::Entry, limits::Rule};
use serde::{Deserialize, Serialize};

use crate::access::Signed;
use crate::{ApiError, AppState, read_name, too_many};

/// Taking a code: a person tries a few, not thousands.
const TAKE: Rule = Rule::per_minutes(20, 15);
const PROPOSE: Rule = Rule::per_minutes(20, 60);

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/households/{id}/relations", post(api_propose))
        .route("/api/households/{id}/relations/{rel}/end", post(api_end))
        .route(
            "/api/households/{id}/relations/{rel}/offer",
            post(api_offer),
        )
        .route("/api/households/{id}/blocks/{other}", delete(api_unblock))
        .route("/api/relations/peek", post(api_peek))
        .route("/api/relations/accept", post(api_accept))
        .route("/api/relations/decline", post(api_decline))
}

fn household_id(raw: &str) -> Result<Id, ApiError> {
    Id::parse(raw).ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "unknown_household"))
}

fn relation_id(raw: &str) -> Result<Id, ApiError> {
    Id::parse(raw).ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "unknown_relation"))
}

/// A refusal of the store, said with the wall's statuses.
fn wall(f: Fail) -> ApiError {
    match f {
        Fail::Refused(
            code @ ("unknown_relation" | "unknown_rabbit" | "relation_invitation_unknown"),
        ) => ApiError::new(StatusCode::NOT_FOUND, code),
        Fail::Refused(code @ ("relation_exists" | "rabbit_paired" | "relation_blocked")) => {
            ApiError::new(StatusCode::CONFLICT, code)
        }
        f => f.into(),
    }
}

/// A relation, from one of the person's households.
#[derive(Serialize)]
pub struct RelationView {
    id: Id,
    /// The person's household it is seen from.
    household: Id,
    /// The other household's name, once the invitation was taken.
    other: Option<String>,
    /// An invitation of this household's, not taken yet.
    open: bool,
    expires: Option<u64>,
    accepted: Option<u64>,
    /// This household's rabbit on it, by MAC (its own).
    offered: Option<String>,
    /// The other side offered one: its name (if it has one).
    they_offered: bool,
    their_rabbit: Option<String>,
    /// Both offered: the two are paired.
    paired: bool,
}

#[derive(Serialize)]
pub struct BlockView {
    household: Id,
    other: Id,
    name: Option<String>,
    since: u64,
}

/// The relations and blocks of every household the person is in.
pub async fn views(
    app: &AppState,
    me: &Signed,
    d: &mut Db,
) -> Result<(Vec<RelationView>, Vec<BlockView>), Fail> {
    let overlay = app.tree.overlay.clone();
    let name_of = |mac: &str| overlay.as_deref().and_then(|o| read_name(o, mac));
    let mut relations = Vec::new();
    let mut blocks = Vec::new();
    for (h, _) in d.households_of(&me.account.id).await? {
        for r in d.relations_of(&h.id).await? {
            let other = match r.other(&h.id) {
                Some(o) => d.household(o).await?.map(|o| o.name),
                None => None,
            };
            let offers = d.offers(&r.id).await?;
            let offered = offers
                .iter()
                .find(|(oh, _)| oh == &h.id)
                .map(|(_, m)| m.clone());
            let theirs = offers
                .iter()
                .find(|(oh, _)| oh != &h.id)
                .map(|(_, m)| m.clone());
            let paired = match &offered {
                Some(m) => d.partner_of(m).await?.is_some_and(|p| p.relation.is_some()),
                None => false,
            };
            relations.push(RelationView {
                id: r.id.clone(),
                household: h.id.clone(),
                other,
                open: r.accepter.is_none(),
                expires: r.expires,
                accepted: r.accepted,
                offered,
                they_offered: theirs.is_some(),
                their_rabbit: theirs.as_deref().and_then(&name_of),
                paired,
            });
        }
        for (other, since) in d.blocks_of(&h.id).await? {
            let name = d.household(&other).await?.map(|o| o.name);
            blocks.push(BlockView {
                household: h.id.clone(),
                other,
                name,
                since,
            });
        }
    }
    Ok((relations, blocks))
}

#[derive(Serialize)]
pub struct Proposed {
    id: Id,
    /// Shown once: typed as is, or carried by `/friends#<code>`.
    code: String,
    expires: u64,
}

async fn api_propose(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path(id): Path<String>,
) -> Result<Json<Proposed>, ApiError> {
    let id = household_id(&id)?;
    me.owner_of(&app, &id).await?;
    me.verified(&app)?;
    app.limits
        .take(&format!("relate:{}", me.account.id), PROPOSE)
        .map_err(too_many)?;
    let mut d = app.store.write().await?;
    let (code, r) = d.propose(&id, &me.account.id).await?;
    d.commit().await?;
    app.audit(
        Entry::new("relation.proposed")
            .account(&me.account.id)
            .household(&id)
            .ip(me.ip),
    )
    .await;
    Ok(Json(Proposed {
        id: r.id,
        code,
        expires: r.expires.unwrap_or_default(),
    }))
}

#[derive(Deserialize)]
pub struct CodeRequest {
    code: String,
}

#[derive(Serialize)]
pub struct Peek {
    /// The household that made it: all its taker learns before saying yes.
    household: String,
    expires: u64,
}

fn take_limit(app: &AppState, me: &Signed) -> Result<(), ApiError> {
    app.limits
        .take(&format!("relation-code:{}", me.account.id), TAKE)
        .and_then(|()| app.limits.take(&format!("relation-code:{}", me.ip), TAKE))
        .map_err(too_many)
}

async fn api_peek(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Json(req): Json<CodeRequest>,
) -> Result<Json<Peek>, ApiError> {
    take_limit(&app, &me)?;
    let mut d = app.store.read().await?;
    let r = d
        .proposal(&req.code)
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "relation_invitation_unknown"))?;
    let household = d
        .household(&r.proposer)
        .await?
        .map(|h| h.name)
        .unwrap_or_default();
    Ok(Json(Peek {
        household,
        expires: r.expires.unwrap_or_default(),
    }))
}

#[derive(Deserialize)]
pub struct TakeRequest {
    code: String,
    /// The person's household that takes it.
    household: String,
    #[serde(default)]
    block: bool,
}

async fn api_accept(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Json(req): Json<TakeRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let h = household_id(&req.household)?;
    me.owner_of(&app, &h).await?;
    take_limit(&app, &me)?;
    let mut d = app.store.write().await?;
    let r = d.accept_relation(&req.code, &h).await.map_err(wall)?;
    d.commit().await?;
    app.audit(
        Entry::new("relation.accepted")
            .account(&me.account.id)
            .household(&h)
            .ip(me.ip),
    )
    .await;
    Ok(Json(serde_json::json!({ "id": r.id })))
}

async fn api_decline(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Json(req): Json<TakeRequest>,
) -> Result<StatusCode, ApiError> {
    let h = household_id(&req.household)?;
    me.owner_of(&app, &h).await?;
    take_limit(&app, &me)?;
    let mut d = app.store.write().await?;
    d.decline_relation(&req.code, &h, req.block)
        .await
        .map_err(wall)?;
    d.commit().await?;
    app.audit(
        Entry::new(if req.block {
            "relation.blocked"
        } else {
            "relation.declined"
        })
        .account(&me.account.id)
        .household(&h)
        .ip(me.ip),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, Default)]
pub struct EndRequest {
    #[serde(default)]
    block: bool,
}

/// Ends a relation (or withdraws an invitation not taken yet).
async fn api_end(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path((id, rel)): Path<(String, String)>,
    body: Option<Json<EndRequest>>,
) -> Result<StatusCode, ApiError> {
    let h = household_id(&id)?;
    me.owner_of(&app, &h).await?;
    let rel = relation_id(&rel)?;
    let block = body.is_some_and(|b| b.block);
    let mut d = app.store.write().await?;
    d.end_relation(&rel, &h, block).await.map_err(wall)?;
    d.commit().await?;
    app.audit(
        Entry::new(if block {
            "relation.blocked"
        } else {
            "relation.ended"
        })
        .account(&me.account.id)
        .household(&h)
        .ip(me.ip),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct OfferRequest {
    /// One of the household's rabbits; `null` withdraws the offer.
    mac: Option<String>,
}

async fn api_offer(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path((id, rel)): Path<(String, String)>,
    Json(req): Json<OfferRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let h = household_id(&id)?;
    me.owner_of(&app, &h).await?;
    let rel = relation_id(&rel)?;
    if req.mac.as_deref().is_some_and(|m| !crate::mac_ok(m)) {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "unknown_rabbit"));
    }
    let mut d = app.store.write().await?;
    let pair = d
        .offer(&rel, &h, req.mac.as_deref(), &me.account.id)
        .await
        .map_err(wall)?;
    d.commit().await?;
    // paired: a hold on their heads talks from now on
    if let (Some(_), Some(mac)) = (&pair, &req.mac) {
        crate::messages::tell_pair(&app, mac);
    }
    let mut entry = Entry::new(if pair.is_some() {
        "partner.paired"
    } else {
        "relation.offer"
    })
    .account(&me.account.id)
    .household(&h)
    .ip(me.ip);
    if let Some(mac) = &req.mac {
        entry = entry.rabbit(mac);
    }
    app.audit(entry).await;
    Ok(Json(serde_json::json!({ "paired": pair.is_some() })))
}

async fn api_unblock(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path((id, other)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let h = household_id(&id)?;
    me.owner_of(&app, &h).await?;
    let other =
        Id::parse(&other).ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "unknown_block"))?;
    let mut d = app.store.write().await?;
    d.unblock(&h, &other)
        .await
        .map_err(|_| ApiError::new(StatusCode::NOT_FOUND, "unknown_block"))?;
    d.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
