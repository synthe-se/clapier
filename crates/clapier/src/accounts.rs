//! Getting in and staying in: the first account of a burrow, new
//! accounts, signing in with a passkey or (on a plain-HTTP home clapier)
//! a password, recovery codes and links, the account's address, and
//! signing out.
//!
//! Ways in, by where the page is:
//! - a secure context at the configured public origin (HTTPS, or
//!   localhost): passkeys, the default and, hosted, the only way;
//! - plain HTTP at home: a password (passkeys cannot exist there).
//!
//! A recovery code, or a link sent to a verified address, opens a
//! *recovery* session: a quarter of an hour to add a new way in, nothing
//! else. Adding it removes the old passkeys and signs every device out:
//! whoever lost them might not be the only one holding them now.

use std::net::IpAddr;
use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use clapier_accounts::{
    Data, Id, PasskeyEntry, Purpose, RECOVERY_SESSION, Role, SESSION_MAX, SessionKind,
    audit::Entry, limits::Rule, secret, vet_email, vet_login, vet_password,
};
use serde::{Deserialize, Serialize};
use webauthn_rs::prelude::{PublicKeyCredential, RegisterPublicKeyCredential};

use crate::access::{self, Recovering, Signed, Visitor};
use crate::passkeys::{Finished, Why};
use crate::{ApiError, AppState, Registration, mail, too_many};

const SIGNIN_IP: Rule = Rule::per_minutes(20, 15);
const SIGNIN_LOGIN: Rule = Rule::per_minutes(5, 15);
const REGISTER_IP: Rule = Rule::per_minutes(5, 60);
const REGISTER_ALL: Rule = Rule::per_minutes(60, 60);
const RECOVER_IP: Rule = Rule::per_minutes(5, 60);
const RECOVER_ADDRESS: Rule = Rule::per_minutes(3, 60);
const EMAIL_CHANGE: Rule = Rule::per_minutes(5, 60);

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/session", get(api_session).delete(api_sign_out))
        .route("/api/setup", post(api_setup))
        .route("/api/register", post(api_register))
        .route("/api/signin", post(api_sign_in))
        .route("/api/signin/code", post(api_sign_in_code))
        .route(
            "/api/account/signout-everywhere",
            post(api_sign_out_everywhere),
        )
        .route("/api/account/password", post(api_password))
        .route("/api/account/locale", post(api_locale))
        .route("/api/account/recovery-codes", post(api_recovery_codes))
        .route("/api/account/email", post(api_email))
        .route("/api/email/verify", post(api_verify))
        .route("/api/recover", post(api_recover))
        .route("/api/recover/open", post(api_recover_open))
        .route("/api/passkeys/register/start", post(api_register_start))
        .route("/api/passkeys/register/finish", post(api_register_finish))
        .route("/api/passkeys/add/start", post(api_add_start))
        .route("/api/passkeys/signin/start", post(api_sign_in_start))
        .route("/api/passkeys/signin/finish", post(api_sign_in_finish))
        .route("/api/passkeys/{id}", post(api_passkey_rename))
        .route("/api/passkeys/{id}", delete(api_passkey_remove))
}

// ── what the page learns first ──

#[derive(Serialize)]
pub struct ClapierView {
    hosted: bool,
    /// Passwords are a way in here.
    passwords: bool,
    /// The origin passkeys work at, when they do.
    passkeys: Option<String>,
    registration: Registration,
    /// Mail can be sent (address checks, recovery links, invitations).
    mail: bool,
    email_required: bool,
    /// The first account needs the code printed at start.
    setup_code: bool,
    /// The first account may be made from where this page is.
    setup_here: bool,
}

#[derive(Serialize)]
pub struct PasskeyView {
    id: Id,
    name: String,
    added: u64,
    used: Option<u64>,
    /// Synced between devices by its provider (the backup flag).
    synced: bool,
}

#[derive(Serialize)]
pub struct AccountView {
    id: Id,
    login: String,
    admin: bool,
    created: u64,
    locale: String,
    email: Option<clapier_accounts::Email>,
    password: bool,
    passkeys: Vec<PasskeyView>,
    recovery_left: usize,
    /// Devices signed in, this one included.
    sessions: usize,
}

#[derive(Serialize)]
pub struct MemberView {
    id: Id,
    login: String,
    role: Role,
    since: u64,
}

#[derive(Serialize)]
pub struct InvitationView {
    id: Id,
    created: u64,
    expires: u64,
}

#[derive(Serialize)]
pub struct HouseholdView {
    id: Id,
    name: String,
    role: Role,
    members: Vec<MemberView>,
    /// Open invitations (to owners only).
    invitations: Vec<InvitationView>,
    rabbits: usize,
}

#[derive(Serialize)]
pub struct SessionView {
    /// `setup`, `signed_out`, `signed_in` or `recovering`.
    state: &'static str,
    clapier: ClapierView,
    #[serde(skip_serializing_if = "Option::is_none")]
    account: Option<AccountView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    households: Option<Vec<HouseholdView>>,
    /// Invitations to this clapier (to the one running it).
    #[serde(skip_serializing_if = "Option::is_none")]
    clapier_invitations: Option<Vec<InvitationView>>,
    /// What every request that changes something carries back.
    #[serde(skip_serializing_if = "Option::is_none")]
    csrf: Option<String>,
}

fn clapier_view(app: &AppState, ip: IpAddr) -> ClapierView {
    ClapierView {
        hosted: app.hosted,
        passwords: app.passwords,
        passkeys: app.passkeys.as_ref().map(|p| p.origin.clone()),
        registration: app.registration,
        mail: app.mail_ready(),
        email_required: app.email_required,
        setup_code: app.setup_code.is_some(),
        setup_here: app.setup_code.is_some() || access::is_local(ip),
    }
}

pub fn account_view(d: &Data, id: &Id) -> Option<AccountView> {
    let a = d.account(id)?;
    let now = clapier_accounts::now();
    Some(AccountView {
        id: a.id.clone(),
        login: a.login.clone(),
        admin: a.admin,
        created: a.created,
        locale: a.locale.clone(),
        email: a.email.clone(),
        password: a.password.is_some(),
        passkeys: a
            .passkeys
            .iter()
            .map(|p| PasskeyView {
                id: p.id.clone(),
                name: p.name.clone(),
                added: p.added,
                used: p.used,
                synced: serde_json::to_value(&p.key)
                    .ok()
                    .and_then(|v| v["cred"]["backup_state"].as_bool())
                    .unwrap_or(false),
            })
            .collect(),
        recovery_left: a.recovery.len(),
        sessions: d
            .sessions
            .iter()
            .filter(|s| &s.account == id && s.kind == SessionKind::Full && s.alive(now))
            .count(),
    })
}

fn households_view(d: &Data, id: &Id) -> Vec<HouseholdView> {
    d.households_of(id)
        .into_iter()
        .map(|(h, role)| HouseholdView {
            id: h.id.clone(),
            name: h.name.clone(),
            role,
            members: h
                .members
                .iter()
                .map(|m| MemberView {
                    id: m.account.clone(),
                    login: d
                        .account(&m.account)
                        .map(|a| a.login.clone())
                        .unwrap_or_default(),
                    role: m.role,
                    since: m.since,
                })
                .collect(),
            invitations: if role == Role::Owner {
                invitations_view(d, Some(&h.id))
            } else {
                Vec::new()
            },
            rabbits: d.rabbits_in(&h.id).len(),
        })
        .collect()
}

fn invitations_view(d: &Data, household: Option<&Id>) -> Vec<InvitationView> {
    let now = clapier_accounts::now();
    d.invitations
        .iter()
        .filter(|i| i.household.as_ref() == household && i.expires > now)
        .map(|i| InvitationView {
            id: i.id.clone(),
            created: i.created,
            expires: i.expires,
        })
        .collect()
}

async fn api_session(
    State(app): State<Arc<AppState>>,
    visitor: Visitor,
    headers: HeaderMap,
) -> Json<SessionView> {
    let clapier = clapier_view(&app, visitor.ip);
    let token = access::session_token(&app, &headers);
    let view = app.store.read(|d| {
        if d.accounts.is_empty() {
            return SessionView {
                state: "setup",
                clapier,
                account: None,
                households: None,
                clapier_invitations: None,
                csrf: None,
            };
        }
        let session = token.as_deref().and_then(|t| d.session(t).map(|s| (t, s)));
        match session {
            Some((token, s)) => {
                let full = s.kind == SessionKind::Full;
                let admin = d.account(&s.account).is_some_and(|a| a.admin);
                SessionView {
                    state: if full { "signed_in" } else { "recovering" },
                    clapier,
                    account: account_view(d, &s.account),
                    households: full.then(|| households_view(d, &s.account)),
                    clapier_invitations: (full && admin).then(|| invitations_view(d, None)),
                    csrf: Some(access::csrf_of(token)),
                }
            }
            None => SessionView {
                state: "signed_out",
                clapier,
                account: None,
                households: None,
                clapier_invitations: None,
                csrf: None,
            },
        }
    });
    Json(view)
}

// ── opening a session ──

/// A session opened: its cookie on the answer, and what the page needs.
fn opened(
    app: &AppState,
    account: &Id,
    kind: SessionKind,
    visitor: &Visitor,
    body: serde_json::Value,
) -> Result<Response, ApiError> {
    let ip = visitor.ip.to_string();
    let agent = visitor.agent.clone();
    let token = app.store.write(|d| {
        let (token, _) = d.open_session(account, kind, Some(ip), agent);
        Ok(token)
    })?;
    let max_age = match kind {
        SessionKind::Full => SESSION_MAX,
        SessionKind::Recovery => RECOVERY_SESSION,
    };
    Ok((
        [(
            header::SET_COOKIE,
            access::session_cookie(app, &token, max_age),
        )],
        Json(body),
    )
        .into_response())
}

fn locale_of(raw: Option<&str>) -> String {
    if raw == Some("en") { "en" } else { "fr" }.to_string()
}

/// Hashes a password off the async threads, two at a time at most.
async fn hash(app: &AppState, password: String) -> Result<String, ApiError> {
    let _permit = app
        .hashing
        .acquire()
        .await
        .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "busy"))?;
    tokio::task::spawn_blocking(move || secret::hash_password(&password))
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "hash_failed"))
}

async fn verify(app: &AppState, password: String, kept: Option<String>) -> bool {
    let Ok(_permit) = app.hashing.acquire().await else {
        return false;
    };
    tokio::task::spawn_blocking(move || match kept {
        Some(kept) => secret::verify_password(&password, &kept),
        None => {
            secret::verify_nothing(&password);
            false
        }
    })
    .await
    .unwrap_or(false)
}

/// How a new account will get in.
enum FirstWay {
    Password(String),
    Passkey(Box<PasskeyEntry>),
}

/// Everything a new account comes with, in one change: the account, its
/// way in, its recovery codes, its household (its own, or the one an
/// invitation opens), its address to check. The very first account also
/// takes over the rabbits the burrow already knew.
#[allow(clippy::too_many_arguments)]
fn new_account(
    d: &mut Data,
    login: &str,
    locale: &str,
    way: FirstWay,
    invitation: Option<&str>,
    email: Option<&str>,
    existing: &[String],
) -> Result<(Id, Vec<String>), &'static str> {
    let first = d.accounts.is_empty();
    let id = d.create_account(login)?;
    let (codes, kept) = secret::recovery_codes();
    let a = d.account_mut(&id).expect("just made");
    a.locale = locale.to_string();
    a.recovery = kept;
    match way {
        FirstWay::Password(hash) => a.password = Some(hash),
        FirstWay::Passkey(entry) => a.passkeys.push(*entry),
    }
    if let Some(address) = email {
        a.email = Some(clapier_accounts::Email {
            address: address.to_string(),
            verified: false,
            since: clapier_accounts::now(),
        });
    }
    let login = a.login.clone();
    match invitation {
        Some(token) => {
            d.accept(token, &id, &login)?;
        }
        None => {
            let household = d.create_household(&login, &id);
            if first {
                for mac in existing {
                    let _ = d.claim(mac, &household, None);
                }
            }
        }
    }
    Ok((id, codes))
}

/// The rabbits a burrow already knew before it had accounts: every
/// rabbit folder of the overlay, and every rabbit heard since start.
fn known_rabbits(app: &AppState) -> Vec<String> {
    let mut macs: Vec<String> = app
        .fleet
        .snapshot()
        .into_iter()
        .filter_map(|r| r.mac)
        .collect();
    if let Some(overlay) = &app.tree.overlay
        && let Ok(entries) = std::fs::read_dir(overlay.join("rabbits"))
    {
        macs.extend(
            entries
                .filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|m| crate::mac_ok(m)),
        );
    }
    macs.sort();
    macs.dedup();
    macs
}

/// Whether the first account may be made by this visitor: with the code
/// printed at start (hosted), or from the home network.
fn may_set_up(app: &AppState, ip: IpAddr, code: Option<&str>) -> Result<(), ApiError> {
    if !app.store.read(|d| d.accounts.is_empty()) {
        return Err(ApiError::new(StatusCode::CONFLICT, "already_set_up"));
    }
    match &app.setup_code {
        Some(expected) => {
            let typed = code.unwrap_or_default().trim().to_lowercase();
            if !secret::same(&typed, expected) {
                return Err(ApiError::new(StatusCode::FORBIDDEN, "setup_code"));
            }
        }
        None if !access::is_local(ip) => {
            return Err(ApiError::new(StatusCode::FORBIDDEN, "setup_far"));
        }
        None => {}
    }
    Ok(())
}

/// Whether a new account may be made, and the address it gives.
fn may_register(
    app: &AppState,
    invitation: Option<&str>,
    email: Option<&str>,
) -> Result<Option<String>, ApiError> {
    match invitation {
        Some(token) => {
            if app.store.read(|d| d.invitation(token).is_none()) {
                return Err(ApiError::new(StatusCode::NOT_FOUND, "invitation_unknown"));
            }
        }
        None if app.registration == Registration::Invite => {
            return Err(ApiError::new(StatusCode::FORBIDDEN, "invitation_needed"));
        }
        None => {}
    }
    let email = match email.filter(|e| !e.trim().is_empty()) {
        Some(e) => Some(vet_email(e)?),
        None if app.email_required => {
            return Err(ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "email_needed",
            ));
        }
        None => None,
    };
    if email.is_some() && !app.mail_ready() {
        return Err(ApiError::new(StatusCode::CONFLICT, "no_mail"));
    }
    Ok(email)
}

/// Sends the link that checks an account's address.
fn send_verification(app: &AppState, account: &Id) {
    let Some(origin) = app.public_origin.clone() else {
        return;
    };
    if !app.mail_ready() {
        return;
    }
    let found = app.store.write(|d| {
        let a = d.account(account).cloned().ok_or("unknown_account")?;
        let email = a
            .email
            .clone()
            .filter(|e| !e.verified)
            .ok_or("nothing_to_verify")?;
        let token = d.issue_token(
            account,
            Purpose::Verify {
                address: email.address.clone(),
            },
        );
        Ok((a, email, token))
    });
    if let Ok((a, email, token)) = found {
        let url = format!("{origin}/verify#{token}");
        app.send_mail(mail::words::verify(
            &a.locale,
            &email.address,
            &a.login,
            &url,
        ));
    }
}

fn notify_passkey(app: &AppState, account: &Id, name: &str) {
    let Some(origin) = app.public_origin.clone() else {
        return;
    };
    if let Some(a) = app.store.read(|d| d.account(account).cloned())
        && let Some(email) = a.email.filter(|e| e.verified)
    {
        app.send_mail(mail::words::passkey_added(
            &a.locale,
            &email.address,
            &a.login,
            name,
            &origin,
        ));
    }
}

#[derive(Deserialize)]
pub struct SetupRequest {
    login: String,
    password: String,
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    locale: Option<String>,
    #[serde(default)]
    email: Option<String>,
}

/// The first account, with a password (a home clapier on plain HTTP).
async fn api_setup(
    State(app): State<Arc<AppState>>,
    visitor: Visitor,
    Json(req): Json<SetupRequest>,
) -> Result<Response, ApiError> {
    if !app.passwords {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "passwords_off"));
    }
    app.limits
        .take(&format!("register:{}", visitor.ip), REGISTER_IP)
        .map_err(too_many)?;
    may_set_up(&app, visitor.ip, req.code.as_deref())?;
    let login = vet_login(&req.login)?;
    vet_password(&req.password)?;
    let email = match req.email.as_deref().filter(|e| !e.trim().is_empty()) {
        Some(e) if app.mail_ready() => Some(vet_email(e)?),
        Some(_) => return Err(ApiError::new(StatusCode::CONFLICT, "no_mail")),
        None => None,
    };
    let hashed = hash(&app, req.password).await?;
    let existing = known_rabbits(&app);
    let locale = locale_of(req.locale.as_deref());
    let (id, codes) = app.store.write(|d| {
        if !d.accounts.is_empty() {
            return Err("already_set_up");
        }
        new_account(
            d,
            &login,
            &locale,
            FirstWay::Password(hashed),
            None,
            email.as_deref(),
            &existing,
        )
    })?;
    after_creation(&app, &id, &visitor, "account.setup");
    opened(
        &app,
        &id,
        SessionKind::Full,
        &visitor,
        serde_json::json!({ "recovery_codes": codes }),
    )
}

fn after_creation(app: &AppState, id: &Id, visitor: &Visitor, action: &str) {
    app.audit(Entry::new(action).account(id).ip(visitor.ip));
    send_verification(app, id);
}

#[derive(Deserialize)]
pub struct RegisterRequest {
    login: String,
    password: String,
    #[serde(default)]
    invitation: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    locale: Option<String>,
}

async fn api_register(
    State(app): State<Arc<AppState>>,
    visitor: Visitor,
    Json(req): Json<RegisterRequest>,
) -> Result<Response, ApiError> {
    if !app.passwords {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "passwords_off"));
    }
    app.limits
        .take(&format!("register:{}", visitor.ip), REGISTER_IP)
        .map_err(too_many)?;
    app.limits
        .take("register:all", REGISTER_ALL)
        .map_err(too_many)?;
    let email = may_register(&app, req.invitation.as_deref(), req.email.as_deref())?;
    let login = vet_login(&req.login)?;
    vet_password(&req.password)?;
    let hashed = hash(&app, req.password).await?;
    let locale = locale_of(req.locale.as_deref());
    let (id, codes) = app.store.write(|d| {
        new_account(
            d,
            &login,
            &locale,
            FirstWay::Password(hashed),
            req.invitation.as_deref(),
            email.as_deref(),
            &[],
        )
    })?;
    after_creation(&app, &id, &visitor, "account.created");
    opened(
        &app,
        &id,
        SessionKind::Full,
        &visitor,
        serde_json::json!({ "recovery_codes": codes }),
    )
}

#[derive(Deserialize)]
pub struct SignInRequest {
    login: String,
    password: String,
}

async fn api_sign_in(
    State(app): State<Arc<AppState>>,
    visitor: Visitor,
    Json(req): Json<SignInRequest>,
) -> Result<Response, ApiError> {
    if !app.passwords {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "passwords_off"));
    }
    let by_login = format!("signin-login:{}", req.login.trim().to_lowercase());
    app.limits
        .take(&format!("signin-ip:{}", visitor.ip), SIGNIN_IP)
        .map_err(too_many)?;
    app.limits
        .check(&by_login, SIGNIN_LOGIN)
        .map_err(too_many)?;
    let found = app.store.read(|d| {
        d.by_login(req.login.trim())
            .map(|a| (a.id.clone(), a.password.clone()))
    });
    let kept = found.as_ref().and_then(|(_, p)| p.clone());
    if !verify(&app, req.password, kept).await {
        app.limits.hit(&by_login);
        let entry = Entry::new("signin.failed").ip(visitor.ip);
        app.audit(match &found {
            Some((id, _)) => entry.account(id),
            None => entry,
        });
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "signin_wrong"));
    }
    let (id, _) = found.expect("verified");
    app.limits.clear(&by_login);
    app.audit(Entry::new("signin.ok").account(&id).ip(visitor.ip));
    opened(
        &app,
        &id,
        SessionKind::Full,
        &visitor,
        serde_json::json!({}),
    )
}

#[derive(Deserialize)]
pub struct CodeRequest {
    login: String,
    code: String,
}

/// A recovery code: a quarter of an hour to add a new way in.
async fn api_sign_in_code(
    State(app): State<Arc<AppState>>,
    visitor: Visitor,
    Json(req): Json<CodeRequest>,
) -> Result<Response, ApiError> {
    let by_login = format!("signin-login:{}", req.login.trim().to_lowercase());
    app.limits
        .take(&format!("signin-ip:{}", visitor.ip), SIGNIN_IP)
        .map_err(too_many)?;
    app.limits
        .check(&by_login, SIGNIN_LOGIN)
        .map_err(too_many)?;
    let id = app
        .store
        .read(|d| d.by_login(req.login.trim()).map(|a| a.id.clone()));
    let taken = match &id {
        Some(id) => app
            .store
            .write(|d| Ok(d.take_recovery_code(id, &req.code)))
            .unwrap_or(false),
        None => false,
    };
    if !taken {
        app.limits.hit(&by_login);
        app.audit(Entry::new("recovery.code_failed").ip(visitor.ip));
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "code_wrong"));
    }
    let id = id.expect("taken");
    app.limits.clear(&by_login);
    app.audit(Entry::new("recovery.code_used").account(&id).ip(visitor.ip));
    opened(
        &app,
        &id,
        SessionKind::Recovery,
        &visitor,
        serde_json::json!({}),
    )
}

async fn api_sign_out(State(app): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Some(token) = access::session_token(&app, &headers) {
        let _ = app.store.write(|d| {
            if let Some(id) = d.session(&token).map(|s| s.id.clone()) {
                d.close_session(&id);
            }
            Ok(())
        });
    }
    (
        [(header::SET_COOKIE, access::closing_cookie(&app))],
        StatusCode::NO_CONTENT,
    )
        .into_response()
}

async fn api_sign_out_everywhere(
    State(app): State<Arc<AppState>>,
    me: Signed,
) -> Result<Response, ApiError> {
    app.store.write(|d| {
        d.close_sessions(&me.account.id, None);
        Ok(())
    })?;
    app.audit(
        Entry::new("signout.everywhere")
            .account(&me.account.id)
            .ip(me.ip),
    );
    Ok((
        [(header::SET_COOKIE, access::closing_cookie(&app))],
        StatusCode::NO_CONTENT,
    )
        .into_response())
}

#[derive(Deserialize)]
pub struct PasswordRequest {
    #[serde(default)]
    current: Option<String>,
    password: String,
}

/// Sets or changes the password. Signed in with one already, the
/// current one is asked; in a recovery session it is the new way in.
async fn api_password(
    State(app): State<Arc<AppState>>,
    me: Recovering,
    Json(req): Json<PasswordRequest>,
) -> Result<Response, ApiError> {
    if !app.passwords {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "passwords_off"));
    }
    vet_password(&req.password)?;
    let recovering = me.kind == SessionKind::Recovery;
    if !recovering && me.account.password.is_some() {
        let by = format!("password:{}", me.account.id);
        app.limits.check(&by, SIGNIN_LOGIN).map_err(too_many)?;
        if !verify(
            &app,
            req.current.unwrap_or_default(),
            me.account.password.clone(),
        )
        .await
        {
            app.limits.hit(&by);
            return Err(ApiError::new(StatusCode::UNAUTHORIZED, "password_wrong"));
        }
    }
    let hashed = hash(&app, req.password).await?;
    app.store.write(|d| {
        let a = d.account_mut(&me.account.id).ok_or("unknown_account")?;
        a.password = Some(hashed);
        if recovering {
            a.passkeys.clear();
        }
        // a new password ends the other sessions
        d.close_sessions(&me.account.id, Some(&me.session));
        Ok(())
    })?;
    app.audit(
        Entry::new(if recovering {
            "recovery.completed"
        } else {
            "password.changed"
        })
        .account(&me.account.id)
        .ip(me.ip),
    );
    if recovering {
        return reopen(&app, &me);
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// A recovery done: the recovery session gives way to a full one.
fn reopen(app: &AppState, me: &Recovering) -> Result<Response, ApiError> {
    let visitor = Visitor {
        ip: me.ip,
        agent: None,
    };
    app.store.write(|d| {
        d.close_sessions(&me.account.id, None);
        Ok(())
    })?;
    opened(
        app,
        &me.account.id,
        SessionKind::Full,
        &visitor,
        serde_json::json!({}),
    )
}

#[derive(Deserialize)]
pub struct LocaleRequest {
    locale: String,
}

async fn api_locale(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Json(req): Json<LocaleRequest>,
) -> Result<StatusCode, ApiError> {
    let locale = locale_of(Some(&req.locale));
    app.store.write(|d| {
        d.account_mut(&me.account.id)
            .ok_or("unknown_account")?
            .locale = locale;
        Ok(())
    })?;
    Ok(StatusCode::NO_CONTENT)
}

/// New recovery codes, shown once; the old ones stop working.
async fn api_recovery_codes(
    State(app): State<Arc<AppState>>,
    me: Signed,
) -> Result<Json<serde_json::Value>, ApiError> {
    let (codes, kept) = secret::recovery_codes();
    app.store.write(|d| {
        d.account_mut(&me.account.id)
            .ok_or("unknown_account")?
            .recovery = kept;
        Ok(())
    })?;
    app.audit(
        Entry::new("recovery.codes_renewed")
            .account(&me.account.id)
            .ip(me.ip),
    );
    Ok(Json(serde_json::json!({ "recovery_codes": codes })))
}

// ── the account's address ──

#[derive(Deserialize)]
pub struct EmailRequest {
    address: Option<String>,
}

async fn api_email(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Json(req): Json<EmailRequest>,
) -> Result<StatusCode, ApiError> {
    if !app.mail_ready() {
        return Err(ApiError::new(StatusCode::CONFLICT, "no_mail"));
    }
    app.limits
        .take(&format!("email:{}", me.account.id), EMAIL_CHANGE)
        .map_err(too_many)?;
    let address = match req.address.as_deref().filter(|a| !a.trim().is_empty()) {
        Some(a) => Some(vet_email(a)?),
        None if app.email_required => {
            return Err(ApiError::new(
                StatusCode::UNPROCESSABLE_ENTITY,
                "email_needed",
            ));
        }
        None => None,
    };
    let old = me.account.email.clone();
    if old.as_ref().map(|e| e.address.as_str()) == address.as_deref() {
        // the same address again: the link again, if it is not proven yet
        send_verification(&app, &me.account.id);
        return Ok(StatusCode::ACCEPTED);
    }
    app.store.write(|d| {
        let a = d.account_mut(&me.account.id).ok_or("unknown_account")?;
        a.email = address.clone().map(|address| clapier_accounts::Email {
            address,
            verified: false,
            since: clapier_accounts::now(),
        });
        Ok(())
    })?;
    app.audit(
        Entry::new("email.changed")
            .account(&me.account.id)
            .ip(me.ip),
    );
    if let Some(old) = old.filter(|e| e.verified) {
        let new = address.clone().unwrap_or_else(|| "—".to_string());
        app.send_mail(mail::words::address_changed(
            &me.account.locale,
            &old.address,
            &me.account.login,
            &new,
        ));
    }
    send_verification(&app, &me.account.id);
    Ok(StatusCode::ACCEPTED)
}

#[derive(Deserialize)]
pub struct TokenRequest {
    token: String,
}

/// A link opened: the address it was sent to is proven.
async fn api_verify(
    State(app): State<Arc<AppState>>,
    visitor: Visitor,
    Json(req): Json<TokenRequest>,
) -> Result<StatusCode, ApiError> {
    app.limits
        .take(&format!("verify:{}", visitor.ip), RECOVER_IP)
        .map_err(too_many)?;
    let id = app.store.write(|d| {
        let t = d.take_token(&req.token).ok_or("link_unknown")?;
        let Purpose::Verify { address } = t.purpose else {
            return Err("link_unknown");
        };
        let a = d.account_mut(&t.account).ok_or("link_unknown")?;
        match a.email.as_mut() {
            Some(e) if e.address == address => e.verified = true,
            _ => return Err("link_unknown"),
        }
        Ok(t.account)
    })?;
    app.audit(Entry::new("email.verified").account(&id).ip(visitor.ip));
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct RecoverRequest {
    address: String,
}

/// Asks for a recovery link. The answer is the same whether an account
/// has this address or not.
async fn api_recover(
    State(app): State<Arc<AppState>>,
    visitor: Visitor,
    Json(req): Json<RecoverRequest>,
) -> Result<StatusCode, ApiError> {
    if !app.mail_ready() {
        return Err(ApiError::new(StatusCode::CONFLICT, "no_mail"));
    }
    app.limits
        .take(&format!("recover-ip:{}", visitor.ip), RECOVER_IP)
        .map_err(too_many)?;
    let address = req.address.trim().to_lowercase();
    if app
        .limits
        .take(&format!("recover-address:{address}"), RECOVER_ADDRESS)
        .is_err()
    {
        return Ok(StatusCode::ACCEPTED);
    }
    let origin = app.public_origin.clone().unwrap_or_default();
    let found = app.store.write(|d| {
        let a = d.by_email(&address).cloned().ok_or("none")?;
        let token = d.issue_token(&a.id, Purpose::Recover);
        Ok((a, token))
    });
    if let Ok((a, token)) = found {
        app.audit(
            Entry::new("recovery.link_sent")
                .account(&a.id)
                .ip(visitor.ip),
        );
        let to = a
            .email
            .as_ref()
            .map(|e| e.address.clone())
            .unwrap_or_default();
        app.send_mail(mail::words::recover(
            &a.locale,
            &to,
            &a.login,
            &format!("{origin}/recover#{token}"),
        ));
    }
    Ok(StatusCode::ACCEPTED)
}

async fn api_recover_open(
    State(app): State<Arc<AppState>>,
    visitor: Visitor,
    Json(req): Json<TokenRequest>,
) -> Result<Response, ApiError> {
    app.limits
        .take(&format!("recover-ip:{}", visitor.ip), RECOVER_IP)
        .map_err(too_many)?;
    let id = app.store.write(|d| {
        let t = d.take_token(&req.token).ok_or("link_unknown")?;
        if t.purpose != Purpose::Recover {
            return Err("link_unknown");
        }
        Ok(t.account)
    })?;
    app.audit(Entry::new("recovery.link_used").account(&id).ip(visitor.ip));
    opened(
        &app,
        &id,
        SessionKind::Recovery,
        &visitor,
        serde_json::json!({}),
    )
}

// ── passkeys ──

fn passkeys(app: &AppState) -> Result<&crate::passkeys::Passkeys, ApiError> {
    app.passkeys
        .as_ref()
        .ok_or_else(|| ApiError::new(StatusCode::CONFLICT, "passkeys_off"))
}

#[derive(Deserialize)]
pub struct RegisterStart {
    /// `setup` or `register`.
    why: String,
    #[serde(default)]
    login: Option<String>,
    #[serde(default)]
    invitation: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    locale: Option<String>,
}

#[derive(Serialize)]
pub struct Ceremony<T> {
    ceremony: String,
    options: T,
}

async fn api_register_start(
    State(app): State<Arc<AppState>>,
    visitor: Visitor,
    Json(req): Json<RegisterStart>,
) -> Result<Json<Ceremony<webauthn_rs::prelude::CreationChallengeResponse>>, ApiError> {
    let pk = passkeys(&app)?;
    let locale = locale_of(req.locale.as_deref());
    let (handle, login, exclude, why) = match req.why.as_str() {
        "setup" | "register" => {
            app.limits
                .take(&format!("register:{}", visitor.ip), REGISTER_IP)
                .map_err(too_many)?;
            let login = vet_login(req.login.as_deref().unwrap_or_default())?;
            if app.store.read(|d| d.by_login(&login).is_some()) {
                return Err(ApiError::new(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "login_taken",
                ));
            }
            let why = if req.why == "setup" {
                may_set_up(&app, visitor.ip, req.code.as_deref())?;
                Why::Setup {
                    login: login.clone(),
                    locale,
                }
            } else {
                app.limits
                    .take("register:all", REGISTER_ALL)
                    .map_err(too_many)?;
                let email = may_register(&app, req.invitation.as_deref(), req.email.as_deref())?;
                Why::Register {
                    login: login.clone(),
                    locale,
                    invitation: req.invitation.clone(),
                    email,
                }
            };
            let handle = uuid::Builder::from_random_bytes(secret::random::<16>()).into_uuid();
            (handle, login, Vec::new(), why)
        }
        _ => return Err(ApiError::new(StatusCode::BAD_REQUEST, "passkey_why")),
    };
    let (ceremony, options) = pk
        .start_register(handle, &login, exclude, why)
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "passkey_failed"))?;
    Ok(Json(Ceremony { ceremony, options }))
}

#[derive(Deserialize)]
pub struct AddStart {
    /// `add` (signed in) or `recover` (in a recovery session).
    why: String,
}

/// A passkey more, for the session's own account: never a name sent in
/// the body.
async fn api_add_start(
    State(app): State<Arc<AppState>>,
    me: Recovering,
    Json(req): Json<AddStart>,
) -> Result<Json<Ceremony<webauthn_rs::prelude::CreationChallengeResponse>>, ApiError> {
    let pk = passkeys(&app)?;
    let why = match (req.why.as_str(), me.kind) {
        ("add", SessionKind::Full) => Why::Add {
            account: me.account.id.clone(),
        },
        ("recover", SessionKind::Recovery) => Why::Recover {
            account: me.account.id.clone(),
            session: me.session.clone(),
        },
        _ => return Err(ApiError::new(StatusCode::UNAUTHORIZED, "signed_out")),
    };
    let exclude = match why {
        Why::Add { .. } => me
            .account
            .passkeys
            .iter()
            .map(|p| p.key.cred_id().clone())
            .collect(),
        _ => Vec::new(),
    };
    let (ceremony, options) = pk
        .start_register(me.account.handle, &me.account.login, exclude, why)
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "passkey_failed"))?;
    Ok(Json(Ceremony { ceremony, options }))
}

#[derive(Deserialize)]
pub struct RegisterFinish {
    ceremony: String,
    credential: RegisterPublicKeyCredential,
    #[serde(default)]
    name: Option<String>,
}

fn passkey_name(raw: Option<&str>) -> String {
    let name: String = raw
        .unwrap_or_default()
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(48)
        .collect();
    if name.is_empty() {
        "Passkey".to_string()
    } else {
        name
    }
}

async fn api_register_finish(
    State(app): State<Arc<AppState>>,
    visitor: Visitor,
    Json(req): Json<RegisterFinish>,
) -> Result<Response, ApiError> {
    let pk = passkeys(&app)?;
    let Finished::Registered { key, handle, why } = pk
        .finish_register(&req.ceremony, &req.credential)
        .map_err(|code| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, code))?
    else {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "ceremony_unknown",
        ));
    };
    let name = passkey_name(req.name.as_deref());
    let entry = PasskeyEntry {
        id: Id::new(),
        name: name.clone(),
        added: clapier_accounts::now(),
        used: None,
        key,
    };
    match why {
        Why::Setup { login, locale } => {
            let existing = known_rabbits(&app);
            let (id, codes) = app.store.write(|d| {
                if !d.accounts.is_empty() {
                    return Err("already_set_up");
                }
                let (id, codes) = new_account(
                    d,
                    &login,
                    &locale,
                    FirstWay::Passkey(Box::new(entry)),
                    None,
                    None,
                    &existing,
                )?;
                d.account_mut(&id).expect("made").handle = handle;
                Ok((id, codes))
            })?;
            after_creation(&app, &id, &visitor, "account.setup");
            opened(
                &app,
                &id,
                SessionKind::Full,
                &visitor,
                serde_json::json!({ "recovery_codes": codes }),
            )
        }
        Why::Register {
            login,
            locale,
            invitation,
            email,
        } => {
            let (id, codes) = app.store.write(|d| {
                if d.passkey_taken(entry.key.cred_id()) {
                    return Err("passkey_taken");
                }
                let (id, codes) = new_account(
                    d,
                    &login,
                    &locale,
                    FirstWay::Passkey(Box::new(entry)),
                    invitation.as_deref(),
                    email.as_deref(),
                    &[],
                )?;
                d.account_mut(&id).expect("made").handle = handle;
                Ok((id, codes))
            })?;
            after_creation(&app, &id, &visitor, "account.created");
            opened(
                &app,
                &id,
                SessionKind::Full,
                &visitor,
                serde_json::json!({ "recovery_codes": codes }),
            )
        }
        Why::Add { account } => {
            app.store.write(|d| {
                if d.passkey_taken(entry.key.cred_id()) {
                    return Err("passkey_taken");
                }
                d.account_mut(&account)
                    .ok_or("unknown_account")?
                    .passkeys
                    .push(entry);
                Ok(())
            })?;
            app.audit(Entry::new("passkey.added").account(&account).ip(visitor.ip));
            notify_passkey(&app, &account, &name);
            Ok(StatusCode::NO_CONTENT.into_response())
        }
        Why::Recover { account, session } => {
            app.store.write(|d| {
                // the session that started it must still be the one
                if !d.sessions.iter().any(|s| s.id == session) {
                    return Err("signed_out");
                }
                if d.accounts
                    .iter()
                    .filter(|a| a.id != account)
                    .flat_map(|a| &a.passkeys)
                    .any(|p| p.key.cred_id() == entry.key.cred_id())
                {
                    return Err("passkey_taken");
                }
                let a = d.account_mut(&account).ok_or("unknown_account")?;
                // whoever lost the old ones may not be the only one holding them
                a.passkeys = vec![entry];
                d.close_sessions(&account, None);
                Ok(())
            })?;
            app.audit(
                Entry::new("recovery.completed")
                    .account(&account)
                    .ip(visitor.ip),
            );
            notify_passkey(&app, &account, &name);
            opened(
                &app,
                &account,
                SessionKind::Full,
                &visitor,
                serde_json::json!({}),
            )
        }
    }
}

async fn api_sign_in_start(
    State(app): State<Arc<AppState>>,
    visitor: Visitor,
) -> Result<Json<Ceremony<webauthn_rs::prelude::RequestChallengeResponse>>, ApiError> {
    let pk = passkeys(&app)?;
    app.limits
        .take(&format!("signin-ip:{}", visitor.ip), SIGNIN_IP)
        .map_err(too_many)?;
    let (ceremony, options) = pk
        .start_sign_in()
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "passkey_failed"))?;
    Ok(Json(Ceremony { ceremony, options }))
}

#[derive(Deserialize)]
pub struct SignInFinish {
    ceremony: String,
    credential: PublicKeyCredential,
}

async fn api_sign_in_finish(
    State(app): State<Arc<AppState>>,
    visitor: Visitor,
    Json(req): Json<SignInFinish>,
) -> Result<Response, ApiError> {
    let pk = passkeys(&app)?;
    let finished = pk.finish_sign_in(&req.ceremony, &req.credential, |handle, cred| {
        app.store.read(|d| {
            d.by_handle(handle)?
                .passkeys
                .iter()
                .find(|p| p.key.cred_id().as_slice() == cred)
                .map(|p| p.key.clone())
        })
    });
    let Ok(Finished::SignedIn { handle, result }) = finished else {
        app.audit(Entry::new("signin.failed").ip(visitor.ip));
        let code = finished.err().unwrap_or("passkey_refused");
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, code));
    };
    let id = app.store.write(|d| {
        let a = d
            .accounts
            .iter_mut()
            .find(|a| a.handle == handle)
            .ok_or("passkey_unknown")?;
        if let Some(p) = a
            .passkeys
            .iter_mut()
            .find(|p| p.key.cred_id() == result.cred_id())
        {
            // the counter and backup flags as the authenticator now says
            p.key.update_credential(&result);
            p.used = Some(clapier_accounts::now());
        }
        Ok(a.id.clone())
    })?;
    app.audit(Entry::new("signin.ok").account(&id).ip(visitor.ip));
    opened(
        &app,
        &id,
        SessionKind::Full,
        &visitor,
        serde_json::json!({}),
    )
}

#[derive(Deserialize)]
pub struct RenameRequest {
    name: String,
}

async fn api_passkey_rename(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path(id): Path<String>,
    Json(req): Json<RenameRequest>,
) -> Result<StatusCode, ApiError> {
    let id =
        Id::parse(&id).ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "passkey_unknown"))?;
    let name = passkey_name(Some(&req.name));
    app.store.write(|d| {
        let a = d.account_mut(&me.account.id).ok_or("unknown_account")?;
        a.passkeys
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or("passkey_unknown")?
            .name = name;
        Ok(())
    })?;
    Ok(StatusCode::NO_CONTENT)
}

/// Removes a passkey, never the last way in.
async fn api_passkey_remove(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id =
        Id::parse(&id).ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "passkey_unknown"))?;
    let passwords = app.passwords;
    app.store.write(|d| {
        if !d
            .account(&me.account.id)
            .is_some_and(|a| a.passkeys.iter().any(|p| p.id == id))
        {
            return Err("passkey_unknown");
        }
        if !d.has_way_in(&me.account.id, passwords, Some(&id)) {
            return Err("last_way_in");
        }
        d.account_mut(&me.account.id)
            .expect("found")
            .passkeys
            .retain(|p| p.id != id);
        Ok(())
    })?;
    app.audit(
        Entry::new("passkey.removed")
            .account(&me.account.id)
            .ip(me.ip),
    );
    Ok(StatusCode::NO_CONTENT)
}
