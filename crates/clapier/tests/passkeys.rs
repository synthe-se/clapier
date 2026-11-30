//! Passkeys, the whole ceremony, against a software authenticator: an
//! account made with one, signing in, and what must be refused - an
//! answer replayed, an answer for another origin, a code used twice, the
//! last way in removed.

mod common;

use common::authenticator::Authenticator;
use common::{Burrow, Person, burrow};
use serde_json::json;

const ORIGIN: &str = "http://localhost:8080";

async fn hosted() -> Burrow {
    burrow(|c| {
        c.public_origin = Some(ORIGIN.into());
        c.passwords = false;
    })
    .await
}

/// The first account, made with a passkey. Returns the person, signed
/// in, its authenticator and its recovery codes.
async fn first_account(b: &Burrow) -> (Person, Authenticator, Vec<String>) {
    let p = Person::default();
    let start = p
        .call(
            b,
            "POST",
            "/api/passkeys/register/start",
            json!({ "why": "setup", "login": "Léa" }),
        )
        .await;
    assert_eq!(start.status, 200, "{}", start.text());
    let start = start.json();
    // a discoverable credential, user verification required
    let sel = &start["options"]["publicKey"]["authenticatorSelection"];
    assert_eq!(sel["residentKey"], "required");
    assert_eq!(sel["userVerification"], "required");
    assert_eq!(start["options"]["publicKey"]["rp"]["id"], "localhost");
    let mut auth = Authenticator::new(ORIGIN);
    let credential = auth.create(&start["options"]);
    let done = p
        .call(
            b,
            "POST",
            "/api/passkeys/register/finish",
            json!({ "ceremony": start["ceremony"], "credential": credential, "name": "Pixel" }),
        )
        .await;
    assert_eq!(done.status, 200, "{}", done.text());
    let codes: Vec<String> = done.json()["recovery_codes"]
        .as_array()
        .expect("codes")
        .iter()
        .map(|c| c.as_str().unwrap().to_string())
        .collect();
    assert_eq!(codes.len(), 10, "ten recovery codes, shown once");
    let p = Person::default().signed(b, &done).await;
    (p, auth, codes)
}

async fn sign_in(b: &Burrow, auth: &mut Authenticator) -> (common::Answer, serde_json::Value) {
    let start = Person::default()
        .call(b, "POST", "/api/passkeys/signin/start", json!({}))
        .await;
    assert_eq!(start.status, 200, "{}", start.text());
    let start = start.json();
    let answer = auth.get(&start["options"]);
    let body = json!({ "ceremony": start["ceremony"], "credential": answer });
    (
        Person::default()
            .call(b, "POST", "/api/passkeys/signin/finish", body.clone())
            .await,
        body,
    )
}

#[tokio::test]
async fn an_account_made_and_entered_with_a_passkey() {
    let b = hosted().await;
    let session = Person::default().get(&b, "/api/session").await.json();
    assert_eq!(session["state"], "setup");
    assert_eq!(session["clapier"]["passkeys"], ORIGIN);
    assert_eq!(session["clapier"]["passwords"], false);

    let (lea, mut auth, _) = first_account(&b).await;
    let me = lea.get(&b, "/api/session").await.json();
    assert_eq!(me["state"], "signed_in");
    assert_eq!(me["account"]["login"], "Léa");
    assert_eq!(me["account"]["passkeys"][0]["name"], "Pixel");
    assert_eq!(me["account"]["recovery_left"], 10);

    let (signed, _) = sign_in(&b, &mut auth).await;
    assert_eq!(signed.status, 200, "{}", signed.text());
    assert!(signed.cookie().is_some(), "a session opened");
    let used = common::account(&b, "Léa").await.unwrap().passkeys[0].used;
    assert!(used.is_some(), "its last use is kept");
}

#[tokio::test]
async fn a_replayed_answer_is_refused() {
    let b = hosted().await;
    let (_, mut auth, _) = first_account(&b).await;
    let (first, body) = sign_in(&b, &mut auth).await;
    assert_eq!(first.status, 200);
    // the same answer again: its ceremony is spent
    let again = Person::default()
        .call(&b, "POST", "/api/passkeys/signin/finish", body.clone())
        .await;
    assert_eq!(again.status, 401);
    assert_eq!(again.code(), "ceremony_unknown");
    // the same answer to a new ceremony: its challenge is not that one
    let start = Person::default()
        .call(&b, "POST", "/api/passkeys/signin/start", json!({}))
        .await
        .json();
    let replay = json!({ "ceremony": start["ceremony"], "credential": body["credential"] });
    let refused = Person::default()
        .call(&b, "POST", "/api/passkeys/signin/finish", replay)
        .await;
    assert_eq!(refused.status, 401, "{}", refused.text());
    assert!(refused.cookie().is_none());
}

#[tokio::test]
async fn a_counter_going_backwards_is_refused() {
    let b = hosted().await;
    let (_, mut auth, _) = first_account(&b).await;
    assert_eq!(sign_in(&b, &mut auth).await.0.status, 200);
    assert_eq!(sign_in(&b, &mut auth).await.0.status, 200);
    // a clone of the authenticator, behind by one
    auth.counter -= 2;
    let (cloned, _) = sign_in(&b, &mut auth).await;
    assert_eq!(cloned.status, 401, "{}", cloned.text());
}

#[tokio::test]
async fn an_answer_for_another_origin_is_refused() {
    let b = hosted().await;
    let (_, mut auth, _) = first_account(&b).await;
    auth.origin = "https://clapier.evil.example".into();
    let (refused, _) = sign_in(&b, &mut auth).await;
    assert_eq!(refused.status, 401, "{}", refused.text());
    // and a registration made at another origin
    let mut far = Authenticator::new("https://clapier.evil.example");
    let p = Person::default();
    let inv = {
        let by = common::account(&b, "Léa").await.unwrap().id;
        let mut d = b.app.store.write().await.unwrap();
        let (token, _) = d.invite(None, &by).await.unwrap();
        d.commit().await.unwrap();
        Ok::<_, ()>(token)
    };
    let start = p
        .call(
            &b,
            "POST",
            "/api/passkeys/register/start",
            json!({ "why": "register", "login": "Tom", "invitation": inv.unwrap() }),
        )
        .await
        .json();
    let credential = far.create(&start["options"]);
    let done = p
        .call(
            &b,
            "POST",
            "/api/passkeys/register/finish",
            json!({ "ceremony": start["ceremony"], "credential": credential }),
        )
        .await;
    assert_eq!(done.status, 422, "{}", done.text());
    assert!(
        common::account(&b, "Tom").await.is_none(),
        "no account made"
    );
}

#[tokio::test]
async fn a_recovery_code_serves_once_and_replaces_the_passkeys() {
    let b = hosted().await;
    let (lea, _lost, codes) = first_account(&b).await;
    let code = Person::default()
        .call(
            &b,
            "POST",
            "/api/signin/code",
            json!({ "login": "léa", "code": codes[0] }),
        )
        .await;
    assert_eq!(code.status, 200, "{}", code.text());
    let recovering = Person::default().signed(&b, &code).await;
    let s = recovering.get(&b, "/api/session").await.json();
    assert_eq!(s["state"], "recovering");
    // a recovery session drives nothing
    assert_eq!(recovering.get(&b, "/api/status").await.status, 401);
    let again = Person::default()
        .call(
            &b,
            "POST",
            "/api/signin/code",
            json!({ "login": "Léa", "code": codes[0] }),
        )
        .await;
    assert_eq!(again.status, 401, "a code serves once");

    // a new passkey, from the recovery session
    let start = recovering
        .call(
            &b,
            "POST",
            "/api/passkeys/add/start",
            json!({ "why": "recover" }),
        )
        .await;
    assert_eq!(start.status, 200, "{}", start.text());
    let start = start.json();
    let mut fresh = Authenticator::new(ORIGIN);
    let credential = fresh.create(&start["options"]);
    let done = recovering
        .call(
            &b,
            "POST",
            "/api/passkeys/register/finish",
            json!({ "ceremony": start["ceremony"], "credential": credential, "name": "New phone" }),
        )
        .await;
    assert_eq!(done.status, 200, "{}", done.text());
    let names: Vec<String> = common::account(&b, "Léa")
        .await
        .unwrap()
        .passkeys
        .iter()
        .map(|p| p.name.clone())
        .collect();
    assert_eq!(names, ["New phone"], "the lost passkey is gone");
    assert_eq!(
        lea.get(&b, "/api/status").await.status,
        401,
        "every device signed out"
    );
    let back = Person::default().signed(&b, &done).await;
    assert_eq!(back.get(&b, "/api/status").await.status, 200);
    assert_eq!(sign_in(&b, &mut fresh).await.0.status, 200);
}

#[tokio::test]
async fn the_last_way_in_stays() {
    let b = hosted().await;
    let (lea, _, _) = first_account(&b).await;
    let id = lea.get(&b, "/api/session").await.json()["account"]["passkeys"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let refused = lea
        .call(&b, "DELETE", &format!("/api/passkeys/{id}"), json!({}))
        .await;
    assert_eq!(refused.status, 422);
    assert_eq!(refused.code(), "last_way_in");
    // with a second one, the first may go
    let start = lea
        .call(
            &b,
            "POST",
            "/api/passkeys/add/start",
            json!({ "why": "add" }),
        )
        .await
        .json();
    let mut second = Authenticator::new(ORIGIN);
    let credential = second.create(&start["options"]);
    let added = lea
        .call(
            &b,
            "POST",
            "/api/passkeys/register/finish",
            json!({ "ceremony": start["ceremony"], "credential": credential }),
        )
        .await;
    assert_eq!(added.status, 204, "{}", added.text());
    let removed = lea
        .call(&b, "DELETE", &format!("/api/passkeys/{id}"), json!({}))
        .await;
    assert_eq!(removed.status, 204, "{}", removed.text());
}

#[tokio::test]
async fn passwords_off_means_off() {
    let b = hosted().await;
    let a = Person::default()
        .call(
            &b,
            "POST",
            "/api/setup",
            json!({ "login": "Léa", "password": "carotte des bois" }),
        )
        .await;
    assert_eq!(a.status, 403);
    assert_eq!(a.code(), "passwords_off");
}
