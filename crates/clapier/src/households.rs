//! A household: its name, its members and their roles, the invitations
//! its owners hand out. An invitation is a link (`/join#<token>`), used
//! once within a week; it may also be sent by mail. The one running the
//! clapier invites people to the clapier itself (where registration is
//! by invitation), each with a household of their own.

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, post},
};
use clapier_accounts::{
    Id, Role,
    audit::Entry,
    limits::{Rule, by_address},
    vet_email, vet_household_name,
};
use serde::{Deserialize, Serialize};

use crate::access::{Signed, Visitor};
use crate::{ApiError, AppState, leave, mail, too_many};

const PEEK: Rule = Rule::per_minutes(30, 15);
const INVITE: Rule = Rule::per_minutes(20, 60);

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/households/{id}", post(api_rename))
        .route("/api/households/{id}/invitations", post(api_invite))
        .route("/api/households/{id}/invitations/{inv}", delete(api_revoke))
        .route(
            "/api/households/{id}/members/{account}",
            post(api_role).delete(api_remove),
        )
        .route("/api/join/peek", post(api_peek))
        .route("/api/join", post(api_join))
        .route("/api/clapier/invitations", post(api_invite_clapier))
        .route("/api/clapier/invitations/{inv}", delete(api_revoke_clapier))
}

fn household_id(raw: &str) -> Result<Id, ApiError> {
    Id::parse(raw).ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "unknown_household"))
}

#[derive(Deserialize)]
pub struct RenameRequest {
    name: String,
}

async fn api_rename(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path(id): Path<String>,
    Json(req): Json<RenameRequest>,
) -> Result<StatusCode, ApiError> {
    let id = household_id(&id)?;
    me.owner_of(&app, &id).await?;
    let name = vet_household_name(&req.name)?;
    let mut d = app.store.write().await?;
    d.rename_household(&id, &name).await?;
    d.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, Default)]
pub struct InviteRequest {
    /// Sent there too, when mail can be sent.
    #[serde(default)]
    email: Option<String>,
    /// The language of that mail.
    #[serde(default)]
    locale: Option<String>,
}

#[derive(Serialize)]
pub struct Invited {
    id: Id,
    /// Shown once: the link is `/join#<token>`.
    token: String,
    expires: u64,
    /// It went by mail too.
    mailed: bool,
}

async fn invite(
    app: &AppState,
    me: &Signed,
    household: Option<&Id>,
    req: InviteRequest,
) -> Result<Invited, ApiError> {
    // an open clapier's doors: invitations (and their mail) from a proven address
    me.verified(app)?;
    app.limits
        .take(&format!("invite:{}", me.account.id), INVITE)
        .map_err(too_many)?;
    let email = match req.email.as_deref().filter(|e| !e.trim().is_empty()) {
        Some(e) if app.mail_ready() => Some(vet_email(e)?),
        Some(_) => return Err(ApiError::new(StatusCode::CONFLICT, "no_mail")),
        None => None,
    };
    let mut d = app.store.write().await?;
    let name = match household {
        Some(h) => d.household(h).await?.map(|h| h.name),
        None => None,
    }
    .unwrap_or_else(|| "Clapier".into());
    let (token, i) = d.invite(household, &me.account.id).await?;
    d.commit().await?;
    let (id, expires) = (i.id, i.expires);
    let mut entry = Entry::new("invitation.created")
        .account(&me.account.id)
        .ip(me.ip);
    if let Some(h) = household {
        entry = entry.household(h);
    }
    app.audit(entry).await;
    if let (Some(to), Some(origin)) = (&email, &app.public_origin) {
        let locale = req.locale.as_deref().unwrap_or(&me.account.locale);
        let url = format!("{origin}/join#{token}");
        app.send_mail(mail::words::invitation(
            locale,
            to,
            &me.account.login,
            &name,
            &url,
        ));
    }
    Ok(Invited {
        id,
        token,
        expires,
        mailed: email.is_some(),
    })
}

async fn api_invite(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path(id): Path<String>,
    body: Option<Json<InviteRequest>>,
) -> Result<Json<Invited>, ApiError> {
    let id = household_id(&id)?;
    me.owner_of(&app, &id).await?;
    Ok(Json(
        invite(&app, &me, Some(&id), body.map(|b| b.0).unwrap_or_default()).await?,
    ))
}

async fn api_revoke(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path((id, inv)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let id = household_id(&id)?;
    me.owner_of(&app, &id).await?;
    let inv = Id::parse(&inv)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "invitation_unknown"))?;
    let mut d = app.store.write().await?;
    d.revoke(&inv, Some(&id)).await?;
    d.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct RoleRequest {
    role: Role,
}

async fn api_role(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path((id, account)): Path<(String, String)>,
    Json(req): Json<RoleRequest>,
) -> Result<StatusCode, ApiError> {
    let id = household_id(&id)?;
    me.owner_of(&app, &id).await?;
    let account = Id::parse(&account)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "unknown_member"))?;
    let mut d = app.store.write().await?;
    d.set_role(&id, &account, req.role).await?;
    d.commit().await?;
    app.audit(
        Entry::new("member.role")
            .account(&me.account.id)
            .household(&id)
            .ip(me.ip),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

/// An owner removes a member; anyone removes themself (leaves).
async fn api_remove(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path((id, account)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let id = household_id(&id)?;
    let account = Id::parse(&account)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "unknown_member"))?;
    if account != me.account.id {
        me.owner_of(&app, &id).await?;
    } else {
        me.role_in(&app, &id).await?;
    }
    let mut d = app.store.write().await?;
    let removed = d.leave(&id, &account).await?;
    d.commit().await?;
    app.audit(
        Entry::new(if account == me.account.id {
            "member.left"
        } else {
            "member.removed"
        })
        .account(&me.account.id)
        .household(&id)
        .ip(me.ip),
    )
    .await;
    leave::clean(&app, &removed).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct TokenRequest {
    token: String,
}

#[derive(Serialize)]
pub struct Peek {
    /// The household it opens; `None` for one to this clapier.
    household: Option<String>,
    by: String,
    expires: u64,
}

/// What an invitation opens, before one signs in or up for it.
async fn api_peek(
    State(app): State<Arc<AppState>>,
    visitor: Visitor,
    Json(req): Json<TokenRequest>,
) -> Result<Json<Peek>, ApiError> {
    app.limits
        .take(&by_address("peek", visitor.ip), PEEK)
        .map_err(too_many)?;
    let mut d = app.store.read().await?;
    let i = d
        .invitation(&req.token)
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "invitation_unknown"))?;
    let household = match &i.household {
        Some(h) => d.household(h).await?.map(|h| h.name),
        None => None,
    };
    let by = d.account(&i.by).await?.map(|a| a.login).unwrap_or_default();
    Ok(Json(Peek {
        household,
        by,
        expires: i.expires,
    }))
}

/// A signed-in person takes an invitation into a household.
async fn api_join(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Json(req): Json<TokenRequest>,
) -> Result<Json<serde_json::Value>, ApiError> {
    app.limits
        .take(&by_address("peek", me.ip), PEEK)
        .map_err(too_many)?;
    let mut d = app.store.write().await?;
    let i = d
        .invitation(&req.token)
        .await?
        .ok_or("invitation_unknown")?;
    if i.household.is_none() {
        // an invitation to the clapier is for someone without an account
        return Err("invitation_unknown".into());
    }
    let household = d
        .accept(&req.token, &me.account.id, &me.account.login)
        .await?;
    d.commit().await?;
    app.audit(
        Entry::new("invitation.accepted")
            .account(&me.account.id)
            .household(&household)
            .ip(me.ip),
    )
    .await;
    Ok(Json(serde_json::json!({ "household": household })))
}

async fn api_invite_clapier(
    State(app): State<Arc<AppState>>,
    me: Signed,
    body: Option<Json<InviteRequest>>,
) -> Result<Json<Invited>, ApiError> {
    if !me.account.admin {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "admins_only"));
    }
    Ok(Json(
        invite(&app, &me, None, body.map(|b| b.0).unwrap_or_default()).await?,
    ))
}

async fn api_revoke_clapier(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path(inv): Path<String>,
) -> Result<StatusCode, ApiError> {
    if !me.account.admin {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "admins_only"));
    }
    let inv = Id::parse(&inv)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "invitation_unknown"))?;
    let mut d = app.store.write().await?;
    d.revoke(&inv, None).await?;
    d.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
