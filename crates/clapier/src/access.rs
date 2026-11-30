//! Who is asking: the address a request comes from, the session its
//! cookie opens, and the checks an unsafe request must pass.
//!
//! The session cookie is `HttpOnly`, `SameSite=Lax`, `Path=/`, and on a
//! clapier whose public origin is HTTPS also `Secure` with the `__Host-`
//! prefix (no domain may set or read it but this one). Over plain HTTP at
//! home it cannot be `Secure`: the browser would never send it back.
//!
//! Against cross-site requests, every request that changes something
//! (POST, PUT, PATCH, DELETE) must:
//! - not be announced by the browser as cross-site (`Sec-Fetch-Site`);
//! - carry an `Origin`, when it has one, that is this clapier's;
//! - once signed in, carry `x-clapier-csrf`, a value derived from the
//!   session's token that only this page was given (`GET /api/session`).
//!
//! JSON bodies add a fourth wall: a cross-site form cannot send
//! `application/json` without a preflight this server never grants.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::{
    extract::{ConnectInfo, FromRequestParts},
    http::{HeaderMap, Method, StatusCode, header, request::Parts},
};
use clapier_accounts::{Account, Id, Role, SessionKind, secret};

use crate::{ApiError, AppState};

pub const CSRF_HEADER: &str = "x-clapier-csrf";

/// The address a request comes from. Behind a proxy (`--hosted`, the
/// peer a loopback or private address), the last address the proxy
/// added to `X-Forwarded-For`; anywhere else the peer itself, whatever
/// the headers say.
pub fn client_ip(app: &AppState, peer: IpAddr, headers: &HeaderMap) -> IpAddr {
    if app.hosted && is_local(peer) {
        let forwarded = headers
            .get_all("x-forwarded-for")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .filter_map(|s| s.trim().parse::<IpAddr>().ok())
            .next_back();
        if let Some(ip) = forwarded {
            return ip.to_canonical();
        }
    }
    peer.to_canonical()
}

/// An address on a network of one's own: loopback, private, link-local,
/// unique-local. Not the carrier-grade NAT range, shared by strangers.
pub fn is_local(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

/// Two addresses close enough for a rabbit seen at one to be within
/// reach of a person at the other: the same address (one household
/// behind one router), or both on a local network (a clapier at home).
pub fn nearby(person: IpAddr, rabbit: IpAddr) -> bool {
    person.to_canonical() == rabbit.to_canonical() || (is_local(person) && is_local(rabbit))
}

pub fn cookie_name(app: &AppState) -> &'static str {
    if app.secure_cookies() {
        "__Host-clapier"
    } else {
        "clapier"
    }
}

/// The session cookie's value, if the request has one.
pub fn session_token(app: &AppState, headers: &HeaderMap) -> Option<String> {
    let name = cookie_name(app);
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.to_string())
        .filter(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// The `Set-Cookie` that opens a session; `max_age` 0 closes it.
pub fn session_cookie(app: &AppState, token: &str, max_age: u64) -> String {
    let secure = if app.secure_cookies() { "; Secure" } else { "" };
    format!(
        "{}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age}{secure}",
        cookie_name(app)
    )
}

pub fn closing_cookie(app: &AppState) -> String {
    session_cookie(app, "", 0)
}

/// The CSRF token of the session a cookie opens.
pub fn csrf_of(token: &str) -> String {
    secret::derive(token, "clapier csrf")
}

fn unsafe_method(method: &Method) -> bool {
    !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// The checks any unsafe request passes, signed in or not.
pub fn same_site(app: &AppState, method: &Method, headers: &HeaderMap) -> Result<(), ApiError> {
    if !unsafe_method(method) {
        return Ok(());
    }
    let forbidden = || ApiError::new(StatusCode::FORBIDDEN, "cross_site");
    if let Some(site) = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok())
        && !matches!(site, "same-origin" | "none")
    {
        return Err(forbidden());
    }
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        let ours = match &app.public_origin {
            Some(public) => origin == public,
            None => headers
                .get(header::HOST)
                .and_then(|h| h.to_str().ok())
                .is_some_and(|host| {
                    origin == format!("http://{host}") || origin == format!("https://{host}")
                }),
        };
        if !ours {
            return Err(forbidden());
        }
    }
    Ok(())
}

/// Anybody, as far as cross-site requests go: what the doors that need
/// no session (sign in, register) take.
pub struct Visitor {
    pub ip: IpAddr,
    pub agent: Option<String>,
}

impl FromRequestParts<Arc<AppState>> for Visitor {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<AppState>) -> Result<Self, ApiError> {
        same_site(app, &parts.method, &parts.headers)?;
        let peer = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|c| c.0.ip())
            .unwrap_or(IpAddr::from([127, 0, 0, 1]));
        Ok(Self {
            ip: client_ip(app, peer, &parts.headers),
            agent: short_agent(&parts.headers),
        })
    }
}

/// A user agent, cut to what tells one device from another.
fn short_agent(headers: &HeaderMap) -> Option<String> {
    let ua = headers.get(header::USER_AGENT)?.to_str().ok()?;
    Some(ua.chars().filter(|c| !c.is_control()).take(120).collect())
}

/// A signed-in person: a live session, and for an unsafe request its
/// CSRF token. A recovery session is not one (see [`Recovering`]).
pub struct Signed {
    pub account: Account,
    pub session: Id,
    pub ip: IpAddr,
}

/// A session of either kind: what adding a new way in takes.
pub struct Recovering {
    pub account: Account,
    pub session: Id,
    pub kind: SessionKind,
    pub ip: IpAddr,
}

async fn session_of(parts: &mut Parts, app: &Arc<AppState>) -> Result<Recovering, ApiError> {
    let visitor = Visitor::from_request_parts(parts, app).await?;
    let signed_out = || ApiError::new(StatusCode::UNAUTHORIZED, "signed_out");
    let token = session_token(app, &parts.headers).ok_or_else(signed_out)?;
    let found = {
        let mut d = app.store.read().await?;
        match d.session(&token).await? {
            Some(s) => d
                .account(&s.account)
                .await?
                .map(|a| (a, s.id, s.kind, s.seen)),
            None => None,
        }
    };
    let (account, session, kind, seen) = found.ok_or_else(signed_out)?;
    if unsafe_method(&parts.method) {
        let sent = parts
            .headers
            .get(CSRF_HEADER)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        if !secret::same(sent, &csrf_of(&token)) {
            return Err(ApiError::new(StatusCode::FORBIDDEN, "csrf"));
        }
    }
    // the last use, kept to the quarter of an hour: not a write per request
    let now = clapier_accounts::now();
    if now >= seen + 900 {
        let touched = async {
            let mut d = app.store.write().await?;
            d.touch_session(&session, now).await?;
            d.commit().await
        }
        .await;
        if touched.is_err() {
            tracing::warn!("a session's last use was not kept");
        }
    }
    Ok(Recovering {
        account,
        session,
        kind,
        ip: visitor.ip,
    })
}

impl FromRequestParts<Arc<AppState>> for Recovering {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<AppState>) -> Result<Self, ApiError> {
        session_of(parts, app).await
    }
}

impl FromRequestParts<Arc<AppState>> for Signed {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<AppState>) -> Result<Self, ApiError> {
        let s = session_of(parts, app).await?;
        if s.kind != SessionKind::Full {
            return Err(ApiError::new(StatusCode::UNAUTHORIZED, "recovering"));
        }
        Ok(Self {
            account: s.account,
            session: s.session,
            ip: s.ip,
        })
    }
}

impl Signed {
    /// The person's role in `household`, or the refusal that hides
    /// whether it exists.
    pub async fn role_in(&self, app: &AppState, household: &Id) -> Result<Role, ApiError> {
        app.store
            .read()
            .await?
            .role(&self.account.id, household)
            .await?
            .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "unknown_household"))
    }

    /// Owner of `household`, or refused.
    pub async fn owner_of(&self, app: &AppState, household: &Id) -> Result<(), ApiError> {
        match self.role_in(app, household).await? {
            Role::Owner => Ok(()),
            Role::Member => Err(ApiError::new(StatusCode::FORBIDDEN, "owners_only")),
        }
    }

    /// The rabbit `mac`, when this person may see and drive it. A rabbit
    /// of another household and one that does not exist are the same
    /// `unknown_rabbit`: the wall says nothing of what is behind it.
    pub async fn rabbit(
        &self,
        app: &AppState,
        mac: &str,
    ) -> Result<clapier_accounts::Ownership, ApiError> {
        app.store
            .read()
            .await?
            .rabbit_for(&self.account.id, mac)
            .await?
            .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "unknown_rabbit"))
    }

    /// Where an account must prove its address first (a hosted clapier
    /// with open doors): its address verified, or refused. The one who
    /// runs the clapier (who made the first account with the code printed
    /// at start) is not asked.
    pub fn verified(&self, app: &AppState) -> Result<(), ApiError> {
        if app.email_required
            && !self.account.admin
            && !self.account.email.as_ref().is_some_and(|e| e.verified)
        {
            return Err(ApiError::new(StatusCode::FORBIDDEN, "email_unverified"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_and_nearby() {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        assert!(is_local(ip("192.168.1.10")));
        assert!(is_local(ip("::ffff:10.0.0.2")));
        assert!(is_local(ip("fd00::1")));
        assert!(
            !is_local(ip("100.64.0.1")),
            "carrier-grade NAT is shared by strangers"
        );
        assert!(!is_local(ip("203.0.113.9")));
        assert!(nearby(ip("192.168.1.42"), ip("192.168.1.155")));
        assert!(nearby(ip("203.0.113.9"), ip("203.0.113.9")));
        assert!(!nearby(ip("203.0.113.9"), ip("198.51.100.4")));
        assert!(!nearby(ip("192.168.1.42"), ip("203.0.113.9")));
    }
}
