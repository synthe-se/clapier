//! Claiming by a token, the proof of presence on a hosted clapier: the
//! person's phone writes a server field with a token in it into the
//! rabbit's own setup page; the rabbit that calls with it is theirs.

mod common;

use std::time::Duration;

use clapier_line::auth::Key;
use clapier_line::frame::Kind;
use common::rabbit::{Rabbit, Someone, hosted, invite, until};
use common::send;
use serde_json::json;

const MAC: &str = "0019db9c2815";
const ATTACKER_IP: &str = "203.0.113.9";
const HOME_IP: &str = "198.51.100.4";

async fn token(b: &common::Burrow, who: &Someone) -> (String, serde_json::Value) {
    let a = who.call(b, "POST", "/api/claim/token", json!({})).await;
    assert_eq!(a.status, 200, "{}", a.text());
    let j = a.json();
    (j["token"].as_str().unwrap().to_string(), j)
}

async fn state(b: &common::Burrow, who: &Someone, token: &str) -> serde_json::Value {
    who.call(
        b,
        "POST",
        "/api/claim/token/state",
        json!({ "token": token }),
    )
    .await
    .json()
}

fn line_path(token: &str) -> String {
    format!("/vl/c/{token}/line")
}

async fn owner(b: &common::Burrow, mac: &str) -> Option<String> {
    b.app
        .store
        .read()
        .await
        .unwrap()
        .household_of(mac)
        .await
        .unwrap()
        .map(|h| h.as_str().to_string())
}

fn stored_key(b: &common::Burrow, mac: &str) -> Option<Key> {
    b.app
        .store
        .rabbit_key(mac)
        .and_then(|k| Key::from_hex(&k.secret))
}

/// The whole road: a token, the rabbit's boot and line with it, the
/// claim, its key over that line, the token spent.
#[tokio::test]
async fn a_token_claims_the_rabbit_that_calls_with_it() {
    let (b, admin) = hosted(|c| c.advertise = Some("clapier.example.org/vl".into())).await;
    let alice = invite(&b, &admin, "alice", HOME_IP).await;
    let (t, issued) = token(&b, &alice).await;
    assert_eq!(t.len(), 14);
    assert_eq!(
        issued["field"].as_str(),
        Some(format!("clapier.example.org/vl/c/{t}").as_str())
    );
    assert!(issued["field"].as_str().unwrap().len() <= 39);
    assert_eq!(state(&b, &alice, &t).await["state"], "waiting");

    // its boot, from the field: served as /vl/bc.jsp
    let boot = send(
        b.addr,
        "GET",
        &format!("/vl/c/{t}/bc.jsp?v=0.0.0.13&m={MAC}"),
        &[("x-forwarded-for", HOME_IP.into())],
        b"",
    )
    .await;
    let plain = send(
        b.addr,
        "GET",
        "/vl/bc.jsp?v=0.0.0.13&m=0019db000099",
        &[],
        b"",
    )
    .await;
    assert_eq!(boot.status, plain.status, "the same answer as /vl/bc.jsp");
    let s = state(&b, &alice, &t).await;
    assert_eq!(
        (s["state"].as_str(), s["mac"].as_str()),
        (Some("booted"), Some(MAC))
    );

    // its line, from the field
    let mut real = Rabbit::call(b.addr, &line_path(&t), MAC, Some(HOME_IP), None)
        .await
        .unwrap();
    let key = real
        .until(Kind::Key, Duration::from_secs(3))
        .await
        .expect("its key, over its line");
    assert_eq!(owner(&b, MAC).await, Some(alice.household(&b).await));
    let k = real.keep(&key).await;
    assert_eq!(Some(k.clone()), stored_key(&b, MAC));
    for _ in 0..100 {
        if state(&b, &alice, &t).await["state"] == "keyed" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(state(&b, &alice, &t).await["state"], "keyed");
    assert!(
        common::audit(&b)
            .await
            .iter()
            .any(|e| e.action == "rabbit.claimed")
    );
    // it calls back keyed, with the spent token in its path: nothing
    // changes, and it is the rabbit
    let _keyed = Rabbit::call(b.addr, &line_path(&t), MAC, Some(HOME_IP), Some(&k))
        .await
        .unwrap();
    until("the keyed line", || {
        b.app.line.hub.line(MAC).is_some_and(|l| l.keyed)
    })
    .await;
}

/// A stranger's open line in the rabbit's name, before and after: no
/// token, nothing. The key goes to the line that came with the token.
#[tokio::test]
async fn a_line_without_the_token_gets_nothing() {
    let (b, admin) = hosted(|_| {}).await;
    let alice = invite(&b, &admin, "alice", HOME_IP).await;
    let (t, _) = token(&b, &alice).await;
    let mut fake = Rabbit::call(b.addr, "/vl/line", MAC, Some(ATTACKER_IP), None)
        .await
        .unwrap();
    // a token of the right shape, but not this one
    let mut guess = Rabbit::call(
        b.addr,
        &line_path("abcdefghijklmn"),
        MAC,
        Some(ATTACKER_IP),
        None,
    )
    .await
    .unwrap();
    assert!(
        guess
            .until(Kind::Key, Duration::from_millis(500))
            .await
            .is_none()
    );
    assert!(owner(&b, MAC).await.is_none());
    let mut real = Rabbit::call(b.addr, &line_path(&t), MAC, Some(HOME_IP), None)
        .await
        .unwrap();
    assert!(
        real.until(Kind::Key, Duration::from_secs(3))
            .await
            .is_some()
    );
    assert!(
        fake.until(Kind::Key, Duration::from_millis(300))
            .await
            .is_none()
    );
}

/// A token serves one rabbit: another MAC calling with it gets nothing.
#[tokio::test]
async fn a_token_serves_one_rabbit() {
    let (b, admin) = hosted(|_| {}).await;
    let alice = invite(&b, &admin, "alice", HOME_IP).await;
    let (t, _) = token(&b, &alice).await;
    let mut real = Rabbit::call(b.addr, &line_path(&t), MAC, Some(HOME_IP), None)
        .await
        .unwrap();
    assert!(
        real.until(Kind::Key, Duration::from_secs(3))
            .await
            .is_some()
    );
    let other = "0019db000002";
    let mut second = Rabbit::call(b.addr, &line_path(&t), other, Some(HOME_IP), None)
        .await
        .unwrap();
    assert!(
        second
            .until(Kind::Key, Duration::from_millis(600))
            .await
            .is_none()
    );
    assert!(owner(&b, other).await.is_none());
}

/// A token waits a while, not forever.
#[tokio::test]
async fn a_token_expires() {
    let (b, admin) = hosted(|c| c.claim_token_ttl = Duration::from_millis(300)).await;
    let alice = invite(&b, &admin, "alice", HOME_IP).await;
    let (t, _) = token(&b, &alice).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(state(&b, &alice, &t).await["state"], "expired");
    let mut late = Rabbit::call(b.addr, &line_path(&t), MAC, Some(HOME_IP), None)
        .await
        .unwrap();
    assert!(
        late.until(Kind::Key, Duration::from_millis(600))
            .await
            .is_none()
    );
    assert!(owner(&b, MAC).await.is_none());
}

/// Spent, a token grants nothing more: the rabbit let go and calling
/// again with the same path is nobody's.
#[tokio::test]
async fn a_spent_token_grants_nothing() {
    let (b, admin) = hosted(|_| {}).await;
    let alice = invite(&b, &admin, "alice", HOME_IP).await;
    let (t, _) = token(&b, &alice).await;
    let mut real = Rabbit::call(b.addr, &line_path(&t), MAC, Some(HOME_IP), None)
        .await
        .unwrap();
    let key = real.until(Kind::Key, Duration::from_secs(3)).await.unwrap();
    real.keep(&key).await;
    for _ in 0..100 {
        if state(&b, &alice, &t).await["state"] == "keyed" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // let go (it is away: its key is kept aside, it will be told)
    drop(real);
    until("its line down", || !b.app.line.hub.is_up(MAC)).await;
    let a = alice
        .call(
            &b,
            "POST",
            &format!("/api/rabbits/{MAC}/release"),
            json!({}),
        )
        .await;
    assert!(a.status < 300, "{}", a.text());
    assert!(owner(&b, MAC).await.is_none());
    // the same path, open: nobody's, and stays so
    let mut again = Rabbit::call(b.addr, &line_path(&t), MAC, Some(HOME_IP), None)
        .await
        .unwrap();
    assert!(
        again
            .until(Kind::Key, Duration::from_millis(600))
            .await
            .is_none()
    );
    assert!(owner(&b, MAC).await.is_none());
}

/// A rabbit another household owns, set up with someone else's token:
/// refused, said to the token's holder.
#[tokio::test]
async fn a_rabbit_of_another_household_stays_theirs() {
    let (b, admin) = hosted(|_| {}).await;
    let alice = invite(&b, &admin, "alice", HOME_IP).await;
    let bob = invite(&b, &admin, "bob", ATTACKER_IP).await;
    common::give(&b, MAC, &bob.household(&b).await).await;
    let bobs_key = stored_key(&b, MAC);
    let (t, _) = token(&b, &alice).await;
    let mut line = Rabbit::call(b.addr, &line_path(&t), MAC, Some(HOME_IP), None)
        .await
        .unwrap();
    assert!(
        line.until(Kind::Key, Duration::from_millis(800))
            .await
            .is_none()
    );
    assert_eq!(state(&b, &alice, &t).await["state"], "taken");
    assert_eq!(owner(&b, MAC).await, Some(bob.household(&b).await));
    assert_eq!(stored_key(&b, MAC), bobs_key);
}

/// Its household pairs it again (its setup page forgot its key): a
/// token of that household, and its key comes back over that line.
#[tokio::test]
async fn a_rabbit_that_lost_its_key_gets_it_back_by_a_token() {
    let (b, admin) = hosted(|_| {}).await;
    let alice = invite(&b, &admin, "alice", HOME_IP).await;
    common::give(&b, MAC, &alice.household(&b).await).await;
    let k = stored_key(&b, MAC).unwrap();
    let (t, _) = token(&b, &alice).await;
    let mut line = Rabbit::call(b.addr, &line_path(&t), MAC, Some(HOME_IP), None)
        .await
        .unwrap();
    let key = line.until(Kind::Key, Duration::from_secs(3)).await.unwrap();
    assert_eq!(key.body, k.0, "the key it had");
    assert!(
        common::audit(&b)
            .await
            .iter()
            .any(|e| e.action == "rabbit.key_handed_back")
    );
}

/// Set up by hand: the person asks for a token in the web app, which
/// says the field to type into the setup page; the same road follows.
/// What a token's state says is its holder's only.
#[tokio::test]
async fn a_rabbit_set_up_by_hand() {
    let (b, admin) = hosted(|c| c.advertise = Some("clapier.example.org/vl".into())).await;
    let alice = invite(&b, &admin, "alice", HOME_IP).await;
    let mallory = invite(&b, &admin, "mallory", ATTACKER_IP).await;
    let (t, issued) = token(&b, &alice).await;
    let field = issued["field"].as_str().unwrap().to_string();
    let path = field.strip_prefix("clapier.example.org").unwrap();
    assert_eq!(state(&b, &mallory, &t).await["state"], "expired");
    // a file of the tribe, by the field's path as by /vl
    std::fs::create_dir_all(b.overlay().join("common/vl")).unwrap();
    std::fs::write(b.overlay().join("common/vl/motd.txt"), "bonjour").unwrap();
    let motd = send(
        b.addr,
        "GET",
        &format!("{path}/motd.txt?m={MAC}"),
        &[("x-forwarded-for", HOME_IP.into())],
        b"",
    )
    .await;
    assert_eq!((motd.status, motd.text().as_str()), (200, "bonjour"));
    let mut line = Rabbit::call(b.addr, &format!("{path}/line"), MAC, Some(HOME_IP), None)
        .await
        .unwrap();
    assert!(
        line.until(Kind::Key, Duration::from_secs(3))
            .await
            .is_some()
    );
    assert_eq!(state(&b, &alice, &t).await["mac"], MAC);
}
