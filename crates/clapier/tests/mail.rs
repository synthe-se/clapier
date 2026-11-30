//! Mail through JMAP, against a fake JMAP server in this process: the
//! session found through `/.well-known/jmap`, the identity and the
//! Drafts mailbox, then one request that creates the message and submits
//! it. And what must be handled: a session that cannot be had, no
//! identity for the From address, a refused submission, a server asking
//! to slow down, one that does not answer, a session whose state moved.
//! Then the recovery link, end to end.

mod common;

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::{
    Json, Router, extract::State, http::StatusCode, response::IntoResponse, routing::get,
    routing::post,
};
use clapier::mail::{Credentials, Jmap, MailError, Mailer, Message};
use common::authenticator::Authenticator;
use common::{Person, burrow};
use serde_json::{Value, json};

#[derive(Default)]
struct Fake {
    /// What the next submission answers: `ok`, `rejected`, `limit`, `slow`, `http429`.
    mode: Mutex<String>,
    /// The identity's address.
    identity: Mutex<String>,
    state: Mutex<String>,
    sessions: Mutex<u32>,
    sent: Mutex<Vec<Value>>,
    auth: Mutex<Vec<String>>,
}

async fn well_known() -> impl IntoResponse {
    (
        StatusCode::TEMPORARY_REDIRECT,
        [("location", "/jmap/session")],
    )
}

async fn session(State(f): State<Arc<Fake>>, headers: axum::http::HeaderMap) -> impl IntoResponse {
    *f.sessions.lock().unwrap() += 1;
    f.auth.lock().unwrap().push(
        headers
            .get("authorization")
            .map(|v| v.to_str().unwrap().to_string())
            .unwrap_or_default(),
    );
    Json(json!({
        "apiUrl": "/jmap/",
        "primaryAccounts": { "urn:ietf:params:jmap:submission": "acc", "urn:ietf:params:jmap:mail": "acc" },
        "state": f.state.lock().unwrap().clone(),
    }))
}

async fn api(State(f): State<Arc<Fake>>, Json(req): Json<Value>) -> axum::response::Response {
    let calls = req["methodCalls"].as_array().unwrap();
    let state = f.state.lock().unwrap().clone();
    if calls[0][0] == "Identity/get" {
        return Json(json!({ "sessionState": state, "methodResponses": [
            ["Identity/get", { "list": [{ "id": "id1", "email": f.identity.lock().unwrap().clone() }] }, "i"],
            ["Mailbox/query", { "ids": ["drafts1"] }, "m"],
        ]}))
        .into_response();
    }
    let mode = f.mode.lock().unwrap().clone();
    match mode.as_str() {
        "slow" => tokio::time::sleep(Duration::from_secs(5)).await,
        "http429" => return StatusCode::TOO_MANY_REQUESTS.into_response(),
        "limit" => {
            return Json(json!({ "type": "urn:ietf:params:jmap:error:limit", "limit": "maxConcurrentRequests" })).into_response();
        }
        _ => {}
    }
    let email = &calls[0][1]["create"]["e"];
    assert_eq!(email["mailboxIds"]["drafts1"], true, "in Drafts");
    assert_eq!(calls[1][1]["create"]["s"]["identityId"], "id1");
    assert_eq!(
        calls[1][1]["onSuccessDestroyEmail"][0], "#s",
        "no copy kept"
    );
    f.sent.lock().unwrap().push(email.clone());
    let submission = if mode == "rejected" {
        json!({ "notCreated": { "s": { "type": "forbiddenFrom" } } })
    } else {
        json!({ "created": { "s": { "id": "sub1" } } })
    };
    let moved = if mode == "moved" {
        "state2".to_string()
    } else {
        state
    };
    Json(json!({ "sessionState": moved, "methodResponses": [
        ["Email/set", { "created": { "e": { "id": "m1" } } }, "0"],
        ["EmailSubmission/set", submission, "1"],
    ]}))
    .into_response()
}

async fn fake() -> (String, Arc<Fake>) {
    let f = Arc::new(Fake::default());
    *f.mode.lock().unwrap() = "ok".into();
    *f.identity.lock().unwrap() = "clapier@example.org".into();
    *f.state.lock().unwrap() = "state1".into();
    let router = Router::new()
        .route("/.well-known/jmap", get(well_known))
        .route("/jmap/session", get(session))
        .route("/jmap/", post(api))
        .with_state(f.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (format!("http://{addr}"), f)
}

fn message() -> Message {
    Message {
        to: "lea@example.org".into(),
        subject: "Clapier".into(),
        text: "secret link".into(),
        html: "<p>secret link</p>".into(),
    }
}

fn jmap(url: &str) -> Jmap {
    Jmap::new(
        url,
        Credentials::Bearer("API_test".into()),
        "Clapier@Example.org",
    )
    .unwrap()
    .with_timeout(Duration::from_secs(2))
}

#[tokio::test]
async fn a_message_is_created_and_submitted_in_one_request() {
    let (url, f) = fake().await;
    let m = jmap(&url);
    m.send(&message()).await.unwrap();
    m.send(&message()).await.unwrap();
    assert_eq!(*f.sessions.lock().unwrap(), 1, "the session is kept");
    assert_eq!(f.auth.lock().unwrap()[0], "Bearer API_test");
    let sent = f.sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0]["to"][0]["email"], "lea@example.org");
    assert_eq!(sent[0]["bodyValues"]["t"]["value"], "secret link");
    let basic = Jmap::new(
        &url,
        Credentials::Basic {
            user: "lea".into(),
            password: "app_x".into(),
        },
        "clapier@example.org",
    )
    .unwrap();
    basic.send(&message()).await.unwrap();
    assert!(f.auth.lock().unwrap().last().unwrap().starts_with("Basic "));
}

#[tokio::test]
async fn what_can_go_wrong_is_said() {
    let (url, f) = fake().await;
    // no session at all
    let nowhere = jmap("http://127.0.0.1:9");
    assert!(matches!(
        nowhere.send(&message()).await,
        Err(MailError::Unavailable(_))
    ));
    // no identity sends as From
    *f.identity.lock().unwrap() = "someone@else.org".into();
    assert_eq!(
        jmap(&url).send(&message()).await,
        Err(MailError::NoIdentity)
    );
    *f.identity.lock().unwrap() = "clapier@example.org".into();
    let m = jmap(&url);
    for (mode, expected) in [
        ("rejected", MailError::Rejected("forbiddenFrom".into())),
        ("limit", MailError::RateLimited),
        ("http429", MailError::RateLimited),
        ("slow", MailError::TimedOut),
    ] {
        *f.mode.lock().unwrap() = mode.into();
        assert_eq!(m.send(&message()).await, Err(expected), "{mode}");
    }
}

#[tokio::test]
async fn a_session_whose_state_moved_is_asked_again() {
    let (url, f) = fake().await;
    let m = jmap(&url);
    *f.mode.lock().unwrap() = "moved".into();
    m.send(&message()).await.unwrap();
    *f.mode.lock().unwrap() = "ok".into();
    m.send(&message()).await.unwrap();
    assert_eq!(
        *f.sessions.lock().unwrap(),
        2,
        "discovered again after the state moved"
    );
}

async fn wait_for(f: &Fake, n: usize) -> Vec<Value> {
    for _ in 0..100 {
        if f.sent.lock().unwrap().len() >= n {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    f.sent.lock().unwrap().clone()
}

fn link_in(email: &Value, path: &str) -> String {
    let text = email["bodyValues"]["t"]["value"].as_str().unwrap();
    let at = text.find(&format!("{path}#")).expect("a link");
    text[at + path.len() + 1..]
        .split_whitespace()
        .next()
        .unwrap()
        .to_string()
}

#[tokio::test]
async fn back_in_through_a_link_sent_to_a_verified_address() {
    const ORIGIN: &str = "http://localhost:8080";
    let (url, f) = fake().await;
    let b = burrow(|c| {
        c.public_origin = Some(ORIGIN.into());
        c.passwords = false;
        c.mailer = Some(Arc::new(jmap(&url)));
    })
    .await;
    // Léa, with a passkey and an address
    let p = Person::default();
    let start = p
        .call(
            &b,
            "POST",
            "/api/passkeys/register/start",
            json!({ "why": "setup", "login": "Léa" }),
        )
        .await
        .json();
    let mut lost = Authenticator::new(ORIGIN);
    let credential = lost.create(&start["options"]);
    let done = p
        .call(
            &b,
            "POST",
            "/api/passkeys/register/finish",
            json!({ "ceremony": start["ceremony"], "credential": credential }),
        )
        .await;
    let lea = Person::default().signed(&b, &done).await;
    let a = lea
        .call(
            &b,
            "POST",
            "/api/account/email",
            json!({ "address": "lea@example.org" }),
        )
        .await;
    assert_eq!(a.status, 202, "{}", a.text());
    let sent = wait_for(&f, 1).await;
    assert!(sent[0]["subject"].as_str().unwrap().contains("confirme"));
    let token = link_in(&sent[0], "/verify");
    assert!(
        sent[0]["bodyValues"]["t"]["value"]
            .as_str()
            .unwrap()
            .contains(&format!("{ORIGIN}/verify#")),
        "links from the configured origin"
    );
    assert_eq!(
        Person::default()
            .call(&b, "POST", "/api/email/verify", json!({ "token": token }))
            .await
            .status,
        204
    );
    assert_eq!(
        Person::default()
            .call(&b, "POST", "/api/email/verify", json!({ "token": token }))
            .await
            .status,
        422,
        "once"
    );

    // an address nobody has: the same answer, and nothing sent
    let a = Person::default()
        .call(
            &b,
            "POST",
            "/api/recover",
            json!({ "address": "nobody@example.org" }),
        )
        .await;
    assert_eq!(a.status, 202);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(f.sent.lock().unwrap().len(), 1);
    // hers: a link
    let a = Person::default()
        .call(
            &b,
            "POST",
            "/api/recover",
            json!({ "address": "LEA@example.org" }),
        )
        .await;
    assert_eq!(a.status, 202);
    let sent = wait_for(&f, 2).await;
    let token = link_in(&sent[1], "/recover");
    let opened = Person::default()
        .call(&b, "POST", "/api/recover/open", json!({ "token": token }))
        .await;
    assert_eq!(opened.status, 200, "{}", opened.text());
    let again = Person::default()
        .call(&b, "POST", "/api/recover/open", json!({ "token": token }))
        .await;
    assert_eq!(again.status, 422, "a link serves once");
    let recovering = Person::default().signed(&b, &opened).await;
    let start = recovering
        .call(
            &b,
            "POST",
            "/api/passkeys/add/start",
            json!({ "why": "recover" }),
        )
        .await
        .json();
    let mut fresh = Authenticator::new(ORIGIN);
    let credential = fresh.create(&start["options"]);
    let done = recovering
        .call(
            &b,
            "POST",
            "/api/passkeys/register/finish",
            json!({ "ceremony": start["ceremony"], "credential": credential }),
        )
        .await;
    assert_eq!(done.status, 200, "{}", done.text());
    assert_eq!(
        lea.get(&b, "/api/status").await.status,
        401,
        "the old sessions are over"
    );
    assert_eq!(
        common::account(&b, "Léa").await.unwrap().passkeys.len(),
        1,
        "the lost passkey is gone"
    );
    let sent = wait_for(&f, 3).await;
    assert!(
        sent[2]["subject"].as_str().unwrap().contains("clé d’accès"),
        "the notice of a new passkey"
    );
}
