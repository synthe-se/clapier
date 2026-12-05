//! Claiming: a rabbit nobody owns becomes a household's once someone
//! near it proves having it at hand - the colours its lights show, or a
//! press on its head. And the first account of a burrow that had rabbits
//! before accounts existed takes them over.

mod common;

use std::time::Instant;

use common::{Person, burrow, control_port, invited, rabbit_calls, set_up};
use serde_json::json;

const MAC: &str = "0019db0a0b0c";

/// The colours the lights were last told, as palette places, left to right.
fn shown(heard: &[String]) -> [u8; 3] {
    let palette = clapier::claim::PALETTE;
    let mut out = [0u8; 3];
    for (place, light) in [(0, "3"), (1, "2"), (2, "1")] {
        let line = heard
            .iter()
            .rev()
            .find(|l| l.starts_with(&format!("led {light} ")) && !l.ends_with("000000"))
            .expect("a light lit");
        let hex = line.rsplit(' ').next().unwrap();
        out[place] = palette
            .iter()
            .position(|p| *p == hex)
            .expect("a palette colour") as u8;
    }
    out
}

#[tokio::test]
async fn the_rabbits_of_before_become_the_first_accounts() {
    let b = burrow(|_| {}).await;
    // a burrow with a rabbit folder, and a rabbit heard since start
    std::fs::create_dir_all(b.overlay().join("rabbits/0019db000009/vl")).unwrap();
    rabbit_calls(&b, MAC).await;
    let lea = set_up(&b, "Léa").await;
    let status = lea.get(&b, "/api/status").await.text();
    assert!(
        status.contains("0019db000009") && status.contains(MAC),
        "{status}"
    );
    // a rabbit arriving later waits to be claimed
    rabbit_calls(&b, "0019db00000a").await;
    let s = lea.get(&b, "/api/status").await.json();
    assert_eq!(s["nearby"][0]["mac"], "0019db00000a");
    assert_eq!(s["rabbits"].as_array().unwrap().len(), 2);
    // and the first account cannot be made twice
    let again = Person::default()
        .call(
            &b,
            "POST",
            "/api/setup",
            json!({ "login": "Tom", "password": "carotte des champs" }),
        )
        .await;
    assert_eq!(again.code(), "already_set_up");
}

#[tokio::test]
async fn a_rabbit_claimed_by_its_colours() {
    let port = control_port();
    let b = burrow(|c| c.ctl_port = port.port).await;
    let lea = set_up(&b, "Léa").await;
    rabbit_calls(&b, MAC).await;
    // its gestures are nobody's yet
    let a = lea
        .call(&b, "POST", "/api/ctl", json!({ "mac": MAC, "cmd": "ping" }))
        .await;
    assert_eq!(a.code(), "unknown_rabbit");

    let start = lea
        .call(
            &b,
            "POST",
            "/api/claim",
            json!({ "mac": MAC, "proof": "colours" }),
        )
        .await;
    assert_eq!(start.status, 200, "{}", start.text());
    assert_eq!(start.json()["round"], 1);
    let first = shown(&port.heard.lock().unwrap());
    let next = lea
        .call(
            &b,
            "POST",
            "/api/claim/answer",
            json!({ "mac": MAC, "colours": first }),
        )
        .await;
    assert_eq!(next.json()["round"], 2, "{}", next.text());
    let second = shown(&port.heard.lock().unwrap());
    let done = lea
        .call(
            &b,
            "POST",
            "/api/claim/answer",
            json!({ "mac": MAC, "colours": second }),
        )
        .await;
    assert_eq!(done.json()["claimed"], true, "{}", done.text());

    let heard = port.heard.lock().unwrap().clone();
    assert!(
        heard.iter().any(|l| l == "led 1 000000"),
        "the lights go out: {heard:?}"
    );
    assert_eq!(
        heard.last().map(String::as_str),
        Some("dance"),
        "it salutes"
    );
    let key = b
        .app
        .store
        .read()
        .await
        .unwrap()
        .rabbit_key(MAC)
        .await
        .unwrap()
        .expect("a key issued");
    assert_eq!(key.secret.len(), 64);
    let a = lea
        .call(&b, "POST", "/api/ctl", json!({ "mac": MAC, "cmd": "ping" }))
        .await;
    assert_eq!(a.status, 200, "now hers: {}", a.text());
    assert!(
        common::audit(&b)
            .await
            .iter()
            .any(|e| e.action == "rabbit.claimed")
    );
}

#[tokio::test]
async fn wrong_colours_claim_nothing_and_tries_run_out() {
    let port = control_port();
    let b = burrow(|c| c.ctl_port = port.port).await;
    let lea = set_up(&b, "Léa").await;
    rabbit_calls(&b, MAC).await;
    for attempt in 0..5 {
        let start = lea
            .call(
                &b,
                "POST",
                "/api/claim",
                json!({ "mac": MAC, "proof": "colours" }),
            )
            .await;
        assert_eq!(start.status, 200, "attempt {attempt}: {}", start.text());
        let right = shown(&port.heard.lock().unwrap());
        let wrong = right.map(|c| (c + 1) % 6);
        // the first round answered wrong is not said: the second shows anyway
        let next = lea
            .call(
                &b,
                "POST",
                "/api/claim/answer",
                json!({ "mac": MAC, "colours": wrong }),
            )
            .await;
        assert_eq!(next.json()["round"], 2);
        let second = shown(&port.heard.lock().unwrap());
        let done = lea
            .call(
                &b,
                "POST",
                "/api/claim/answer",
                json!({ "mac": MAC, "colours": second }),
            )
            .await;
        assert_eq!(done.code(), "claim_wrong");
        // a spent challenge takes no more answers
        let late = lea
            .call(
                &b,
                "POST",
                "/api/claim/answer",
                json!({ "mac": MAC, "colours": second }),
            )
            .await;
        assert_eq!(late.code(), "claim_gone");
    }
    let locked = lea
        .call(
            &b,
            "POST",
            "/api/claim",
            json!({ "mac": MAC, "proof": "colours" }),
        )
        .await;
    assert_eq!((locked.status, locked.code().as_str()), (429, "too_many"));
    // the lock is the rabbit's: another account gets no more tries
    let tom = invited(&b, &lea, "Tom").await;
    let locked = tom
        .call(
            &b,
            "POST",
            "/api/claim",
            json!({ "mac": MAC, "proof": "colours" }),
        )
        .await;
    assert_eq!(locked.code(), "too_many");
    assert!(!common::owned(&b, MAC).await);
}

#[tokio::test]
async fn a_rabbit_claimed_by_its_button() {
    let port = control_port();
    let b = burrow(|c| c.ctl_port = port.port).await;
    let lea = set_up(&b, "Léa").await;
    rabbit_calls(&b, MAC).await;
    let ip = "127.0.0.1".parse().unwrap();
    // not heard on the log channel: the button cannot prove anything
    let a = lea
        .call(
            &b,
            "POST",
            "/api/claim",
            json!({ "mac": MAC, "proof": "button" }),
        )
        .await;
    assert_eq!(a.code(), "button_unheard");
    let pulse =
        clapier_fleet::parse_pulse(&format!("garenne 0.15.0 up=3s link=1 mac={MAC}")).unwrap();
    b.app.fleet.pulse(ip, pulse, Instant::now());
    let s = lea.get(&b, "/api/status").await.json();
    assert_eq!(s["nearby"][0]["button"], true);
    let a = lea
        .call(
            &b,
            "POST",
            "/api/claim",
            json!({ "mac": MAC, "proof": "button" }),
        )
        .await;
    assert_eq!(a.status, 200, "{}", a.text());
    clapier::claim::button_pressed(&b.app, ip).await;
    assert!(common::owned(&b, MAC).await, "claimed by the press");
}

/// Hosted, no rabbit is offered by address, far or near: anyone may
/// fetch in any MAC's name from their own address (claims there go by a
/// token, `tests/claim_token.rs`).
#[tokio::test]
async fn hosted_no_rabbit_is_offered_by_its_address() {
    let port = control_port();
    let b = burrow(|c| {
        c.ctl_port = port.port;
        c.hosted = true;
        c.public_origin = Some("https://clapier.example".into());
        c.passwords = true;
    })
    .await;
    let code = b.app.setup_code.clone().expect("a code when hosted");
    // hosted, from loopback: the proxy says who asks
    let far = [
        ("x-forwarded-for", "203.0.113.9".to_string()),
        ("content-type", "application/json".to_string()),
    ];
    let a = common::send(
        b.addr,
        "POST",
        "/api/setup",
        &far,
        json!({ "login": "Léa", "password": "carotte des bois" })
            .to_string()
            .as_bytes(),
    )
    .await;
    assert_eq!(a.code(), "setup_code");
    let a = common::send(
        b.addr,
        "POST",
        "/api/setup",
        &far,
        json!({ "login": "Léa", "password": "carotte des bois", "code": code })
            .to_string()
            .as_bytes(),
    )
    .await;
    assert_eq!(a.status, 200, "{}", a.text());
    let token = a.cookie().unwrap();
    // a rabbit calling from another household's address
    common::send(
        b.addr,
        "GET",
        &format!("/vl/bc.jsp?m={MAC}"),
        &[("x-forwarded-for", "198.51.100.4".into())],
        b"",
    )
    .await;
    let cookie = [
        ("cookie", format!("__Host-clapier={token}")),
        ("x-forwarded-for", "203.0.113.9".into()),
    ];
    let s = common::send(b.addr, "GET", "/api/status", &cookie, b"")
        .await
        .json();
    assert_eq!(s["nearby"], json!([]), "{s}");
    // nor one at Léa's own address: whoever asked in its name from there
    common::send(
        b.addr,
        "GET",
        "/vl/bc.jsp?m=0019db00000b",
        &[("x-forwarded-for", "203.0.113.9".into())],
        b"",
    )
    .await;
    let s = common::send(b.addr, "GET", "/api/status", &cookie, b"")
        .await
        .json();
    assert_eq!(s["nearby"], json!([]), "{s}");
}
