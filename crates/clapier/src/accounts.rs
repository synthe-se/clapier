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
use clapier_accounts::store::{Db, Fail};
use clapier_accounts::{
    Id, PasskeyEntry, Purpose, RECOVERY_SESSION, Role, SESSION_MAX, SessionKind, Token,
    audit::Entry,
    default_household_name,
    limits::{Rule, by_address},
    secret, vet_email, vet_login, vet_password,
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
    /// What this clapier offers beyond the gestures every clapier has
    /// (`AppState::features`): the landing says the others are coming.
    features: Vec<&'static str>,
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
        features: app.features(),
    }
}

pub async fn account_view(d: &mut Db, id: &Id) -> Result<Option<AccountView>, Fail> {
    let Some(a) = d.account(id).await? else {
        return Ok(None);
    };
    let sessions = d.live_sessions(id).await?;
    Ok(Some(AccountView {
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
        sessions,
    }))
}

async fn households_view(d: &mut Db, id: &Id) -> Result<Vec<HouseholdView>, Fail> {
    let mut out = Vec::new();
    for (h, role) in d.households_of(id).await? {
        let mut members = Vec::new();
        for m in &h.members {
            members.push(MemberView {
                id: m.account.clone(),
                login: d
                    .account(&m.account)
                    .await?
                    .map(|a| a.login)
                    .unwrap_or_default(),
                role: m.role,
                since: m.since,
            });
        }
        let invitations = if role == Role::Owner {
            invitations_view(d, Some(&h.id)).await?
        } else {
            Vec::new()
        };
        out.push(HouseholdView {
            rabbits: d.rabbits_in(&h.id).await?.len(),
            id: h.id,
            name: h.name,
            role,
            members,
            invitations,
        });
    }
    Ok(out)
}

async fn invitations_view(d: &mut Db, household: Option<&Id>) -> Result<Vec<InvitationView>, Fail> {
    Ok(d.invitations(household)
        .await?
        .into_iter()
        .map(|i| InvitationView {
            id: i.id,
            created: i.created,
            expires: i.expires,
        })
        .collect())
}

async fn api_session(
    State(app): State<Arc<AppState>>,
    visitor: Visitor,
    headers: HeaderMap,
) -> Result<Json<SessionView>, ApiError> {
    let clapier = clapier_view(&app, visitor.ip);
    let token = access::session_token(&app, &headers);
    let mut d = app.store.read().await?;
    let empty = SessionView {
        state: "signed_out",
        clapier,
        account: None,
        households: None,
        clapier_invitations: None,
        csrf: None,
    };
    if d.accounts_empty().await? {
        return Ok(Json(SessionView {
            state: "setup",
            ..empty
        }));
    }
    let session = match token.as_deref() {
        Some(t) => d.session(t).await?.map(|s| (t, s)),
        None => None,
    };
    let Some((token, s)) = session else {
        return Ok(Json(empty));
    };
    let full = s.kind == SessionKind::Full;
    let account = account_view(&mut d, &s.account).await?;
    let admin = account.as_ref().is_some_and(|a| a.admin);
    let households = if full {
        Some(households_view(&mut d, &s.account).await?)
    } else {
        None
    };
    let clapier_invitations = if full && admin {
        Some(invitations_view(&mut d, None).await?)
    } else {
        None
    };
    Ok(Json(SessionView {
        state: if full { "signed_in" } else { "recovering" },
        account,
        households,
        clapier_invitations,
        csrf: Some(access::csrf_of(token)),
        ..empty
    }))
}

// ── opening a session ──

/// A session opened: its cookie on the answer, and what the page needs.
async fn opened(
    app: &AppState,
    account: &Id,
    kind: SessionKind,
    visitor: &Visitor,
    body: serde_json::Value,
) -> Result<Response, ApiError> {
    let mut d = app.store.write().await?;
    let (token, _) = d
        .open_session(
            account,
            kind,
            Some(visitor.ip.to_string()),
            visitor.agent.clone(),
        )
        .await?;
    d.commit().await?;
    Ok(with_session(app, &token, kind, body))
}

fn with_session(
    app: &AppState,
    token: &str,
    kind: SessionKind,
    body: serde_json::Value,
) -> Response {
    let max_age = match kind {
        SessionKind::Full => SESSION_MAX,
        SessionKind::Recovery => RECOVERY_SESSION,
    };
    (
        [(
            header::SET_COOKIE,
            access::session_cookie(app, token, max_age),
        )],
        Json(body),
    )
        .into_response()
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
    Passkey(Box<PasskeyEntry>, uuid::Uuid),
}

/// What a new account is made with.
struct NewAccount<'a> {
    login: &'a str,
    locale: &'a str,
    way: FirstWay,
    invitation: Option<&'a str>,
    email: Option<&'a str>,
    /// The burrow's first account: it takes over these rabbits.
    first: Option<&'a [String]>,
}

/// Everything a new account comes with, in one transaction: the account,
/// its way in, its recovery codes, its household (its own, or the one an
/// invitation opens), its address to check, and for the very first
/// account the rabbits the burrow already knew. A session is opened in
/// the same transaction.
async fn new_account(
    app: &AppState,
    n: NewAccount<'_>,
    visitor: &Visitor,
) -> Result<(Id, Vec<String>, String), ApiError> {
    let mut d = app.store.write().await?;
    if n.first.is_some() && !d.accounts_empty().await? {
        return Err(ApiError::new(StatusCode::CONFLICT, "already_set_up"));
    }
    let id = d.create_account(n.login).await?;
    let (codes, kept) = secret::recovery_codes();
    d.set_locale(&id, n.locale).await?;
    d.set_recovery(&id, &kept).await?;
    match n.way {
        FirstWay::Password(hash) => d.set_password(&id, Some(&hash)).await?,
        FirstWay::Passkey(entry, handle) => {
            d.set_handle(&id, &handle).await?;
            d.add_passkey(&id, &entry).await?;
        }
    }
    if let Some(address) = n.email {
        d.set_email(&id, Some(address)).await?;
    }
    let login = vet_login(n.login)?;
    let own = default_household_name(&login, n.locale);
    match n.invitation {
        Some(token) => {
            d.accept(token, &id, &own).await?;
        }
        None => {
            let household = d.create_household(&own, &id).await?;
            for mac in n.first.unwrap_or_default() {
                d.claim(mac, &household, None).await?;
            }
        }
    }
    let (token, _) = d
        .open_session(
            &id,
            SessionKind::Full,
            Some(visitor.ip.to_string()),
            visitor.agent.clone(),
        )
        .await?;
    d.commit().await?;
    Ok((id, codes, token))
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
async fn may_set_up(app: &AppState, ip: IpAddr, code: Option<&str>) -> Result<(), ApiError> {
    if !app.store.read().await?.accounts_empty().await? {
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
/// Whether this registration may go on, and the address it gives. The
/// address's own budget is taken first, for every try; the whole
/// clapier's budget only once the try is one the doors let in, so that
/// strangers knocking at an invitation-only clapier cannot spend it and
/// lock out the person who was invited.
async fn may_register(
    app: &AppState,
    visitor: &Visitor,
    invitation: Option<&str>,
    email: Option<&str>,
) -> Result<Option<String>, ApiError> {
    app.limits
        .take(&by_address("register", visitor.ip), REGISTER_IP)
        .map_err(too_many)?;
    match invitation {
        Some(token) => {
            if app.store.read().await?.invitation(token).await?.is_none() {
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
    app.limits
        .take("register:all", REGISTER_ALL)
        .map_err(too_many)?;
    Ok(email)
}

/// Sends the link that checks an account's address, if it has one to
/// check.
async fn send_verification(app: &AppState, account: &Id) {
    let Some(origin) = app.public_origin.clone() else {
        return;
    };
    if !app.mail_ready() {
        return;
    }
    let found = async {
        let mut d = app.store.write().await?;
        let a = d.account(account).await?.ok_or("unknown_account")?;
        let email = a
            .email
            .clone()
            .filter(|e| !e.verified)
            .ok_or("nothing_to_verify")?;
        let token = d
            .issue_token(
                account,
                Purpose::Verify {
                    address: email.address.clone(),
                },
            )
            .await?;
        d.commit().await?;
        Ok::<_, Fail>((a, email, token))
    }
    .await;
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

async fn notify_passkey(app: &AppState, account: &Id, name: &str) {
    let Some(origin) = app.public_origin.clone() else {
        return;
    };
    let Ok(mut d) = app.store.read().await else {
        return;
    };
    if let Ok(Some(a)) = d.account(account).await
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

async fn after_creation(app: &AppState, id: &Id, visitor: &Visitor, action: &str) {
    app.audit(Entry::new(action).account(id).ip(visitor.ip))
        .await;
    send_verification(app, id).await;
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
        .take(&by_address("register", visitor.ip), REGISTER_IP)
        .map_err(too_many)?;
    may_set_up(&app, visitor.ip, req.code.as_deref()).await?;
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
    let (id, codes, token) = new_account(
        &app,
        NewAccount {
            login: &login,
            locale: &locale,
            way: FirstWay::Password(hashed),
            invitation: None,
            email: email.as_deref(),
            first: Some(&existing),
        },
        &visitor,
    )
    .await?;
    after_creation(&app, &id, &visitor, "account.setup").await;
    Ok(with_session(
        &app,
        &token,
        SessionKind::Full,
        serde_json::json!({ "recovery_codes": codes }),
    ))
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
    let email = may_register(
        &app,
        &visitor,
        req.invitation.as_deref(),
        req.email.as_deref(),
    )
    .await?;
    let login = vet_login(&req.login)?;
    vet_password(&req.password)?;
    let hashed = hash(&app, req.password).await?;
    let locale = locale_of(req.locale.as_deref());
    let (id, codes, token) = new_account(
        &app,
        NewAccount {
            login: &login,
            locale: &locale,
            way: FirstWay::Password(hashed),
            invitation: req.invitation.as_deref(),
            email: email.as_deref(),
            first: None,
        },
        &visitor,
    )
    .await?;
    after_creation(&app, &id, &visitor, "account.created").await;
    Ok(with_session(
        &app,
        &token,
        SessionKind::Full,
        serde_json::json!({ "recovery_codes": codes }),
    ))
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
        .take(&by_address("signin-ip", visitor.ip), SIGNIN_IP)
        .map_err(too_many)?;
    app.limits
        .check(&by_login, SIGNIN_LOGIN)
        .map_err(too_many)?;
    let found = app
        .store
        .read()
        .await?
        .by_login(&req.login)
        .await?
        .map(|a| (a.id, a.password));
    let kept = found.as_ref().and_then(|(_, p)| p.clone());
    if !verify(&app, req.password, kept).await {
        app.limits.hit(&by_login);
        let entry = Entry::new("signin.failed").ip(visitor.ip);
        app.audit(match &found {
            Some((id, _)) => entry.account(id),
            None => entry,
        })
        .await;
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "signin_wrong"));
    }
    let (id, _) = found.expect("verified");
    app.limits.clear(&by_login);
    app.audit(Entry::new("signin.ok").account(&id).ip(visitor.ip))
        .await;
    opened(
        &app,
        &id,
        SessionKind::Full,
        &visitor,
        serde_json::json!({}),
    )
    .await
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
        .take(&by_address("signin-ip", visitor.ip), SIGNIN_IP)
        .map_err(too_many)?;
    app.limits
        .check(&by_login, SIGNIN_LOGIN)
        .map_err(too_many)?;
    // a look first: a login nobody has, or a code that is not one, is
    // refused without taking the write lock
    let (id, right) = {
        let mut d = app.store.read().await?;
        match d.by_login(&req.login).await?.map(|a| a.id) {
            Some(id) => {
                let right = d.has_recovery_code(&id, &req.code).await?;
                (Some(id), right)
            }
            None => (None, false),
        }
    };
    // then the code taken and the session opened in one change, the code
    // taken there for good (of two tries of one code, one wins)
    let opened = match (&id, right) {
        (Some(id), true) => {
            let mut d = app.store.write().await?;
            let opened = if d.take_recovery_code(id, &req.code).await? {
                Some(
                    d.open_session(
                        id,
                        SessionKind::Recovery,
                        Some(visitor.ip.to_string()),
                        visitor.agent.clone(),
                    )
                    .await?
                    .0,
                )
            } else {
                None
            };
            d.commit().await?;
            opened
        }
        _ => None,
    };
    let (Some(id), Some(token)) = (id.clone(), opened) else {
        app.limits.hit(&by_login);
        // a try on an account is kept, naming it, once answered (its time
        // says nothing of the login); a login nobody has names no one, and
        // is not worth a write
        if let Some(id) = id {
            let app = app.clone();
            tokio::spawn(async move {
                app.audit(
                    Entry::new("recovery.code_failed")
                        .account(&id)
                        .ip(visitor.ip),
                )
                .await;
            });
        }
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, "code_wrong"));
    };
    app.limits.clear(&by_login);
    app.audit(Entry::new("recovery.code_used").account(&id).ip(visitor.ip))
        .await;
    Ok(with_session(
        &app,
        &token,
        SessionKind::Recovery,
        serde_json::json!({}),
    ))
}

async fn api_sign_out(State(app): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    if let Some(token) = access::session_token(&app, &headers) {
        let closed = async {
            // a look first: a cookie that opens nothing takes no write lock
            let Some(s) = app.store.read().await?.session(&token).await? else {
                return Ok(());
            };
            let mut d = app.store.write().await?;
            d.close_session(&s.id).await?;
            d.commit().await
        }
        .await;
        if closed.is_err() {
            tracing::warn!("a session was not closed");
        }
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
    let mut d = app.store.write().await?;
    d.close_sessions(&me.account.id, None).await?;
    d.commit().await?;
    app.audit(
        Entry::new("signout.everywhere")
            .account(&me.account.id)
            .ip(me.ip),
    )
    .await;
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
/// current one is asked; in a recovery session it is the new way in,
/// and replaces the passkeys.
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
    let mut d = app.store.write().await?;
    d.set_password(&me.account.id, Some(&hashed)).await?;
    let token = if recovering {
        // a recovery done: the old passkeys go, every session ends, a full one opens
        d.replace_passkeys(&me.account.id, None).await?;
        d.close_sessions(&me.account.id, None).await?;
        Some(
            d.open_session(
                &me.account.id,
                SessionKind::Full,
                Some(me.ip.to_string()),
                None,
            )
            .await?
            .0,
        )
    } else {
        // a new password ends the other sessions
        d.close_sessions(&me.account.id, Some(&me.session)).await?;
        None
    };
    d.commit().await?;
    app.audit(
        Entry::new(if recovering {
            "recovery.completed"
        } else {
            "password.changed"
        })
        .account(&me.account.id)
        .ip(me.ip),
    )
    .await;
    Ok(match token {
        Some(token) => with_session(&app, &token, SessionKind::Full, serde_json::json!({})),
        None => StatusCode::NO_CONTENT.into_response(),
    })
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
    let mut d = app.store.write().await?;
    d.set_locale(&me.account.id, &locale_of(Some(&req.locale)))
        .await?;
    d.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// New recovery codes, shown once; the old ones stop working.
async fn api_recovery_codes(
    State(app): State<Arc<AppState>>,
    me: Signed,
) -> Result<Json<serde_json::Value>, ApiError> {
    let (codes, kept) = secret::recovery_codes();
    let mut d = app.store.write().await?;
    d.set_recovery(&me.account.id, &kept).await?;
    d.commit().await?;
    app.audit(
        Entry::new("recovery.codes_renewed")
            .account(&me.account.id)
            .ip(me.ip),
    )
    .await;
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
        send_verification(&app, &me.account.id).await;
        return Ok(StatusCode::ACCEPTED);
    }
    let mut d = app.store.write().await?;
    d.set_email(&me.account.id, address.as_deref()).await?;
    d.commit().await?;
    app.audit(
        Entry::new("email.changed")
            .account(&me.account.id)
            .ip(me.ip),
    )
    .await;
    if let Some(old) = old.filter(|e| e.verified) {
        let new = address.clone().unwrap_or_else(|| "—".to_string());
        app.send_mail(mail::words::address_changed(
            &me.account.locale,
            &old.address,
            &me.account.login,
            &new,
        ));
    }
    send_verification(&app, &me.account.id).await;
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
        .take(&by_address("verify", visitor.ip), RECOVER_IP)
        .map_err(too_many)?;
    // a link nobody was sent is refused without taking the write lock
    if !app.store.read().await?.token_known(&req.token).await? {
        return Err("link_unknown".into());
    }
    let mut d = app.store.write().await?;
    let t = d.take_token(&req.token).await?;
    // the link is spent whatever comes next
    d.commit().await?;
    let Some(Token {
        account,
        purpose: Purpose::Verify { address },
        ..
    }) = t
    else {
        return Err("link_unknown".into());
    };
    let mut d = app.store.write().await?;
    d.verify_email(&account, &address).await?;
    d.commit().await?;
    app.audit(
        Entry::new("email.verified")
            .account(&account)
            .ip(visitor.ip),
    )
    .await;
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
        .take(&by_address("recover-ip", visitor.ip), RECOVER_IP)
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
    // answered before the work: neither the answer nor the time it takes
    // says whether an account has this address
    tokio::spawn(async move {
        let found = async {
            // a look first: an address nobody gave takes no write lock
            let Some(a) = app.store.read().await?.by_email(&address).await? else {
                return Ok::<_, Fail>(None);
            };
            let mut d = app.store.write().await?;
            let token = d.issue_token(&a.id, Purpose::Recover).await?;
            d.commit().await?;
            Ok(Some((a, token)))
        }
        .await;
        if let Ok(Some((a, token))) = found {
            app.audit(
                Entry::new("recovery.link_sent")
                    .account(&a.id)
                    .ip(visitor.ip),
            )
            .await;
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
    });
    Ok(StatusCode::ACCEPTED)
}

async fn api_recover_open(
    State(app): State<Arc<AppState>>,
    visitor: Visitor,
    Json(req): Json<TokenRequest>,
) -> Result<Response, ApiError> {
    app.limits
        .take(&by_address("recover-ip", visitor.ip), RECOVER_IP)
        .map_err(too_many)?;
    // a link nobody was sent is refused without taking the write lock
    if !app.store.read().await?.token_known(&req.token).await? {
        return Err("link_unknown".into());
    }
    let mut d = app.store.write().await?;
    let t = d.take_token(&req.token).await?;
    let token = match &t {
        Some(t) if t.purpose == Purpose::Recover => Some(
            d.open_session(
                &t.account,
                SessionKind::Recovery,
                Some(visitor.ip.to_string()),
                visitor.agent.clone(),
            )
            .await?
            .0,
        ),
        _ => None,
    };
    d.commit().await?;
    let (Some(t), Some(token)) = (t, token) else {
        return Err("link_unknown".into());
    };
    app.audit(
        Entry::new("recovery.link_used")
            .account(&t.account)
            .ip(visitor.ip),
    )
    .await;
    Ok(with_session(
        &app,
        &token,
        SessionKind::Recovery,
        serde_json::json!({}),
    ))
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
    let login = vet_login(req.login.as_deref().unwrap_or_default())?;
    let why = match req.why.as_str() {
        "setup" => {
            app.limits
                .take(&by_address("register", visitor.ip), REGISTER_IP)
                .map_err(too_many)?;
            may_set_up(&app, visitor.ip, req.code.as_deref()).await?;
            Why::Setup {
                login: login.clone(),
                locale,
            }
        }
        "register" => {
            let email = may_register(
                &app,
                &visitor,
                req.invitation.as_deref(),
                req.email.as_deref(),
            )
            .await?;
            Why::Register {
                login: login.clone(),
                locale,
                invitation: req.invitation.clone(),
                email,
            }
        }
        _ => return Err(ApiError::new(StatusCode::BAD_REQUEST, "passkey_why")),
    };
    if app.store.read().await?.by_login(&login).await?.is_some() {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "login_taken",
        ));
    }
    let handle = uuid::Builder::from_random_bytes(secret::random::<16>()).into_uuid();
    let (ceremony, options) = pk
        .start_register(handle, &login, Vec::new(), why)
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
            let (id, codes, token) = new_account(
                &app,
                NewAccount {
                    login: &login,
                    locale: &locale,
                    way: FirstWay::Passkey(Box::new(entry), handle),
                    invitation: None,
                    email: None,
                    first: Some(&existing),
                },
                &visitor,
            )
            .await?;
            after_creation(&app, &id, &visitor, "account.setup").await;
            Ok(with_session(
                &app,
                &token,
                SessionKind::Full,
                serde_json::json!({ "recovery_codes": codes }),
            ))
        }
        Why::Register {
            login,
            locale,
            invitation,
            email,
        } => {
            let (id, codes, token) = new_account(
                &app,
                NewAccount {
                    login: &login,
                    locale: &locale,
                    way: FirstWay::Passkey(Box::new(entry), handle),
                    invitation: invitation.as_deref(),
                    email: email.as_deref(),
                    first: None,
                },
                &visitor,
            )
            .await?;
            after_creation(&app, &id, &visitor, "account.created").await;
            Ok(with_session(
                &app,
                &token,
                SessionKind::Full,
                serde_json::json!({ "recovery_codes": codes }),
            ))
        }
        Why::Add { account } => {
            let mut d = app.store.write().await?;
            d.add_passkey(&account, &entry).await?;
            d.commit().await?;
            app.audit(Entry::new("passkey.added").account(&account).ip(visitor.ip))
                .await;
            notify_passkey(&app, &account, &name).await;
            Ok(StatusCode::NO_CONTENT.into_response())
        }
        Why::Recover { account, session } => {
            let mut d = app.store.write().await?;
            // the recovery session that started it must still be open
            let still: Option<Id> = d.live_session_of(&session).await?;
            if still.as_ref() != Some(&account) {
                return Err(ApiError::new(StatusCode::UNAUTHORIZED, "signed_out"));
            }
            // whoever lost the old ones may not be the only one holding them
            d.replace_passkeys(&account, Some(&entry)).await?;
            d.close_sessions(&account, None).await?;
            let (token, _) = d
                .open_session(
                    &account,
                    SessionKind::Full,
                    Some(visitor.ip.to_string()),
                    visitor.agent.clone(),
                )
                .await?;
            d.commit().await?;
            app.audit(
                Entry::new("recovery.completed")
                    .account(&account)
                    .ip(visitor.ip),
            )
            .await;
            notify_passkey(&app, &account, &name).await;
            Ok(with_session(
                &app,
                &token,
                SessionKind::Full,
                serde_json::json!({}),
            ))
        }
    }
}

async fn api_sign_in_start(
    State(app): State<Arc<AppState>>,
    visitor: Visitor,
) -> Result<Json<Ceremony<webauthn_rs::prelude::RequestChallengeResponse>>, ApiError> {
    let pk = passkeys(&app)?;
    app.limits
        .take(&by_address("signin-ip", visitor.ip), SIGNIN_IP)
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
    // the credential the answer names, looked up before anything is trusted
    let found = match pk.identify(&req.credential) {
        Some((handle, cred)) => app
            .store
            .read()
            .await?
            .by_handle(&handle)
            .await?
            .and_then(|a| {
                let entry = a
                    .passkeys
                    .into_iter()
                    .find(|p| p.key.cred_id().as_slice() == cred)?;
                Some((a.id, entry))
            }),
        None => None,
    };
    let finished = pk.finish_sign_in(
        &req.ceremony,
        &req.credential,
        found.as_ref().map(|(_, e)| e.key.clone()),
    );
    let (Ok(Finished::SignedIn { result, .. }), Some((id, mut entry))) = (&finished, found) else {
        let code = finished.err().unwrap_or("passkey_unknown");
        // a ceremony was spent: a try worth a line; an answer to none is
        // nobody's try, and not worth a write (ceremonies are begun within
        // the sign-in limit, answers are not)
        if code != "ceremony_unknown" {
            app.audit(Entry::new("signin.failed").ip(visitor.ip)).await;
        }
        return Err(ApiError::new(StatusCode::UNAUTHORIZED, code));
    };
    // the counter and backup flags as the authenticator now says
    entry.key.update_credential(result);
    entry.used = Some(clapier_accounts::now());
    let mut d = app.store.write().await?;
    d.update_passkey(&id, &entry).await?;
    let (token, _) = d
        .open_session(
            &id,
            SessionKind::Full,
            Some(visitor.ip.to_string()),
            visitor.agent.clone(),
        )
        .await?;
    d.commit().await?;
    app.audit(Entry::new("signin.ok").account(&id).ip(visitor.ip))
        .await;
    Ok(with_session(
        &app,
        &token,
        SessionKind::Full,
        serde_json::json!({}),
    ))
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
    let mut d = app.store.write().await?;
    d.rename_passkey(&me.account.id, &id, &passkey_name(Some(&req.name)))
        .await?;
    d.commit().await?;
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
    let mut d = app.store.write().await?;
    d.remove_passkey(&me.account.id, &id, app.passwords).await?;
    d.commit().await?;
    app.audit(
        Entry::new("passkey.removed")
            .account(&me.account.id)
            .ip(me.ip),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}
