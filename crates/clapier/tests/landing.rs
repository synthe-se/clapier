//! What a visitor who is not signed in finds: the landing at `/` and
//! `/about`, open to search engines, every other page kept out of them,
//! all under the same policy; and what the landing learns of this
//! clapier from `GET /api/session`, which names nobody.

mod common;

use common::{Answer, burrow, send};

fn header<'a>(page: &'a Answer, name: &str) -> Option<&'a str> {
    page.head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

#[tokio::test]
async fn the_landing_is_for_everyone_and_the_rest_for_its_people() {
    let b = burrow(|c| {
        c.hosted = true;
        c.public_origin = Some("https://clapier.example".into());
    })
    .await;
    for path in ["/", "/about"] {
        let page = send(b.addr, "GET", path, &[], b"").await;
        assert_eq!(page.status, 200, "{path}");
        assert!(page.text().to_ascii_lowercase().contains("<!doctype html>"));
        assert_eq!(
            header(&page, "content-security-policy"),
            Some(clapier::CSP),
            "{path}"
        );
        assert_eq!(header(&page, "x-robots-tag"), None, "{path}");
    }
    for path in [
        "/signin",
        "/register",
        "/wake",
        "/account",
        "/household",
        "/join",
        "/verify",
        "/recover",
    ] {
        let page = send(b.addr, "GET", path, &[], b"").await;
        assert_eq!(page.status, 200, "{path}");
        assert_eq!(
            header(&page, "content-security-policy"),
            Some(clapier::CSP),
            "{path}"
        );
        assert_eq!(header(&page, "x-robots-tag"), Some("noindex"), "{path}");
    }
}

/// The policy stays as strict as it was: scripts from this clapier only,
/// none inline, nothing framed, nothing sent away but to a rabbit in
/// setup mode.
#[test]
fn the_policy_keeps_its_walls() {
    let csp = clapier::CSP;
    assert!(csp.contains("script-src 'self';"), "{csp}");
    assert!(!csp.contains("unsafe-eval"), "{csp}");
    assert_eq!(csp.matches("unsafe-inline").count(), 1, "{csp}");
    assert!(csp.contains("style-src 'self' 'unsafe-inline';"), "{csp}");
    assert!(csp.contains("frame-ancestors 'none'"), "{csp}");
    assert!(csp.contains("object-src 'none'"), "{csp}");
    assert!(csp.contains("base-uri 'none'"), "{csp}");
    assert_eq!(csp.matches("http").count(), 2, "{csp}");
}

#[tokio::test]
async fn the_landing_learns_the_doors_and_nothing_of_anyone() {
    let b = burrow(|c| {
        c.hosted = true;
        c.public_origin = Some("https://clapier.example".into());
        c.passwords = true;
        c.registration = clapier::Registration::Invite;
    })
    .await;
    // the first account (the operator's, with the code printed at start):
    // the clapier is past its setup
    let code = b.app.setup_code.clone().expect("a code when hosted");
    let made = send(
        b.addr,
        "POST",
        "/api/setup",
        &[
            ("x-forwarded-for", "198.51.100.1".into()),
            ("content-type", "application/json".into()),
        ],
        serde_json::json!({ "login": "lea", "password": "carotte des bois", "code": code })
            .to_string()
            .as_bytes(),
    )
    .await;
    assert_eq!(made.status, 200, "{}", made.text());

    let s = send(
        b.addr,
        "GET",
        "/api/session",
        &[("x-forwarded-for", "203.0.113.9".into())],
        b"",
    )
    .await;
    assert_eq!(s.status, 200);
    let s = s.json();
    assert_eq!(s["state"], "signed_out");
    let c = &s["clapier"];
    assert_eq!(c["hosted"], true);
    assert_eq!(c["registration"], "invite");
    assert_eq!(c["mail"], false);
    // no Piper here: the voice is not offered, the rest is
    assert_eq!(
        c["features"],
        serde_json::json!(["sleep", "weather", "pairing"]),
        "the features this clapier offers"
    );
    // signed out: the doors, never a person
    let keys: Vec<_> = s.as_object().expect("an object").keys().cloned().collect();
    assert_eq!(keys, ["clapier", "state"]);
    assert!(!s.to_string().contains("lea"));
}

/// The landing says "soon" of what this clapier does not run: the list
/// follows how it was started.
#[tokio::test]
async fn the_features_follow_the_configuration() {
    let features = |b: &common::Burrow| {
        let addr = b.addr;
        async move {
            send(addr, "GET", "/api/session", &[], b"").await.json()["clapier"]["features"].clone()
        }
    };
    // the weather turned off (--weather-url off)
    let b = burrow(|c| c.services.forecast = None).await;
    assert_eq!(features(&b).await, serde_json::json!(["sleep", "pairing"]));
    // a Piper that does not run is no voice
    let b = burrow(|c| {
        c.services.voice.piper = Some("/nonexistent/piper".into());
        c.services.voice.voices = Some("/nonexistent/voices".into());
    })
    .await;
    assert_eq!(
        features(&b).await,
        serde_json::json!(["sleep", "weather", "pairing"])
    );
}
