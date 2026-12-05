//! The wall between households: two accounts, two rabbits, every route
//! tried across. Léa owns Garen (in "Chez Léa"), Tom owns Pompon (in
//! "Chez Tom"). Tom tries everything on Garen and on Léa's household;
//! nothing goes through, and nothing he is answered says what is behind.
//! Léa doing the same things to Garen shows the routes do work.

mod common;

use common::{
    Burrow, Person, burrow, control_port, give, household, invited, rabbit_calls, send, set_up,
};
use serde_json::json;

const GAREN: &str = "0019db000001";
const POMPON: &str = "0019db000002";

struct Wall {
    b: Burrow,
    lea: Person,
    tom: Person,
    chez_lea: String,
    chez_tom: String,
    heard: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

async fn wall() -> Wall {
    let port = control_port();
    let b = burrow(|c| c.ctl_port = port.port).await;
    let lea = set_up(&b, "Léa").await;
    let tom = invited(&b, &lea, "Tom").await;
    let (chez_lea, chez_tom) = (household(&b, &lea).await, household(&b, &tom).await);
    assert_ne!(chez_lea, chez_tom);
    rabbit_calls(&b, GAREN).await;
    rabbit_calls(&b, POMPON).await;
    give(&b, GAREN, &chez_lea).await;
    give(&b, POMPON, &chez_tom).await;
    // what each household keeps: a sound, an image, a name
    let o = b.overlay();
    for (h, file) in [(&chez_lea, "lea.mp3"), (&chez_tom, "tom.mp3")] {
        let dir = o.join("households").join(h).join("vl/sound");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(file), b"ID3 a sound").unwrap();
    }
    std::fs::create_dir_all(o.join("rabbits").join(GAREN)).unwrap();
    std::fs::write(o.join("rabbits").join(GAREN).join("name"), "Garen\n").unwrap();
    Wall {
        b,
        lea,
        tom,
        chez_lea,
        chez_tom,
        heard: port.heard,
    }
}

/// Every way Tom could reach Garen or Léa's household, with what he must
/// get back: the status and the code.
fn attempts(w: &Wall) -> Vec<(&'static str, String, serde_json::Value, u16, &'static str)> {
    let h = &w.chez_lea;
    vec![
        (
            "POST",
            "/api/ctl".into(),
            json!({ "mac": GAREN, "cmd": "ping" }),
            404,
            "unknown_rabbit",
        ),
        (
            "POST",
            "/api/ctl".into(),
            json!({ "mac": GAREN, "cmd": "reboot" }),
            404,
            "unknown_rabbit",
        ),
        (
            "POST",
            "/api/dance".into(),
            json!({ "mac": GAREN, "cdl": "fps,t,led,4,124,92,255" }),
            404,
            "unknown_rabbit",
        ),
        (
            "POST",
            "/api/name".into(),
            json!({ "mac": GAREN, "name": "Mine now" }),
            404,
            "unknown_rabbit",
        ),
        (
            "POST",
            "/api/ears".into(),
            json!({ "mac": GAREN, "up": [1, 2] }),
            404,
            "unknown_rabbit",
        ),
        (
            "POST",
            "/api/firmware".into(),
            json!({ "mac": GAREN, "name": "lapin-0.1.bin", "flash": true }),
            404,
            "unknown_rabbit",
        ),
        (
            "POST",
            format!("/api/rabbits/{GAREN}/partner"),
            json!({ "partner": POMPON }),
            404,
            "unknown_rabbit",
        ),
        (
            "POST",
            format!("/api/rabbits/{POMPON}/partner"),
            json!({ "partner": GAREN }),
            404,
            "unknown_rabbit",
        ),
        (
            "DELETE",
            format!("/api/rabbits/{GAREN}/partner"),
            json!({}),
            404,
            "unknown_rabbit",
        ),
        (
            "POST",
            format!("/api/households/{h}/relations"),
            json!({}),
            404,
            "unknown_household",
        ),
        (
            "POST",
            format!("/api/rabbits/{GAREN}/release"),
            json!({}),
            404,
            "unknown_rabbit",
        ),
        (
            "DELETE",
            format!("/api/sound/lea.mp3?household={h}"),
            json!({}),
            404,
            "unknown_household",
        ),
        (
            "DELETE",
            format!("/api/firmware/lapin-0.1.bin?household={h}"),
            json!({}),
            404,
            "unknown_household",
        ),
        (
            "POST",
            format!("/api/households/{h}"),
            json!({ "name": "Taken" }),
            404,
            "unknown_household",
        ),
        (
            "POST",
            format!("/api/households/{h}/invitations"),
            json!({}),
            404,
            "unknown_household",
        ),
        // what Garen does by itself: seen, set, tried, said, put to sleep
        (
            "GET",
            format!("/api/rabbits/{GAREN}/services"),
            json!({}),
            404,
            "unknown_rabbit",
        ),
        (
            "PUT",
            format!("/api/rabbits/{GAREN}/clock"),
            json!({ "tz": "Europe/Paris", "lang": "fr" }),
            404,
            "unknown_rabbit",
        ),
        (
            "PUT",
            format!("/api/rabbits/{GAREN}/services/sleep"),
            json!({ "enabled": true, "settings": { "days": vec![json!({ "wake": "07:00", "sleep": "22:00" }); 7] } }),
            404,
            "unknown_rabbit",
        ),
        (
            "PUT",
            format!("/api/rabbits/{GAREN}/services/weather"),
            json!({ "enabled": true, "settings": { "place": { "name": "Rennes", "lat": 48.11, "lon": -1.67 } } }),
            404,
            "unknown_rabbit",
        ),
        (
            "PUT",
            format!("/api/rabbits/{GAREN}/services/clock"),
            json!({ "enabled": true }),
            404,
            "unknown_rabbit",
        ),
        (
            "POST",
            format!("/api/rabbits/{GAREN}/sleep"),
            json!({ "asleep": true }),
            404,
            "unknown_rabbit",
        ),
        (
            "POST",
            format!("/api/rabbits/{GAREN}/try/weather"),
            json!({}),
            404,
            "unknown_rabbit",
        ),
        (
            "POST",
            format!("/api/rabbits/{GAREN}/try/clock"),
            json!({}),
            404,
            "unknown_rabbit",
        ),
        (
            "POST",
            format!("/api/rabbits/{GAREN}/say"),
            json!({ "text": "Bonjour Léa" }),
            404,
            "unknown_rabbit",
        ),
        (
            "POST",
            "/api/claim".to_string(),
            json!({ "mac": GAREN, "proof": "colours" }),
            409,
            "claim_taken",
        ),
        (
            "POST",
            "/api/claim".to_string(),
            json!({ "mac": POMPON, "proof": "colours", "household": h }),
            409,
            "claim_taken",
        ),
    ]
}

#[tokio::test]
async fn nothing_crosses_the_wall() {
    let w = wall().await;
    for (method, path, body, status, code) in attempts(&w) {
        let a = w.tom.call(&w.b, method, &path, body).await;
        assert_eq!(
            (a.status, a.code().as_str()),
            (status, code),
            "Tom {method} {path}: {}",
            a.text()
        );
    }
    // uploads into Léa's household
    for path in [
        format!("/api/sound/x.mp3?household={}", w.chez_lea),
        format!("/api/firmware/x.sim?household={}", w.chez_lea),
    ] {
        let a = w.tom.put(&w.b, &path, b"ID3 not his").await;
        assert_eq!(
            (a.status, a.code().as_str()),
            (404, "unknown_household"),
            "Tom PUT {path}"
        );
    }
    // members of Léa's household: removing her, changing her role
    let lea_id = w.lea.get(&w.b, "/api/session").await.json()["account"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    for method in ["DELETE", "POST"] {
        let a = w
            .tom
            .call(
                &w.b,
                method,
                &format!("/api/households/{}/members/{lea_id}", w.chez_lea),
                json!({ "role": "member" }),
            )
            .await;
        assert_eq!(
            (a.status, a.code().as_str()),
            (404, "unknown_household"),
            "Tom {method} member"
        );
    }
    // the radio was never aimed at Garen for Tom
    assert!(
        w.heard.lock().unwrap().is_empty(),
        "orders reached a rabbit: {:?}",
        w.heard.lock().unwrap()
    );
    // and nothing of Léa's changed
    assert_eq!(
        std::fs::read_to_string(w.b.overlay().join("rabbits").join(GAREN).join("name")).unwrap(),
        "Garen\n"
    );
    assert!(common::owned(&w.b, GAREN).await);
    // nor any of Garen's services
    let mut d = w.b.app.store.read().await.unwrap();
    assert!(d.services_of(GAREN).await.unwrap().is_empty());
    assert!(d.clock_of(GAREN).await.unwrap().is_none());
}

#[tokio::test]
async fn what_each_sees_is_their_own() {
    let w = wall().await;
    let tom = w.tom.get(&w.b, "/api/status").await.text();
    assert!(tom.contains(POMPON), "{tom}");
    for secret in [GAREN, "Garen", "lea.mp3", &w.chez_lea] {
        assert!(!tom.contains(secret), "Tom sees {secret}: {tom}");
    }
    assert!(
        tom.contains(r#""serving":null"#),
        "where the burrow lives is for the one running it"
    );
    let lea = w.lea.get(&w.b, "/api/status").await.text();
    assert!(
        lea.contains(GAREN)
            && lea.contains("lea.mp3")
            && !lea.contains(POMPON)
            && !lea.contains("tom.mp3"),
        "{lea}"
    );
    // the journal: Tom sees Pompon's requests, never Garen's
    let journal = w.tom.get(&w.b, "/api/status").await.json()["journal"].to_string();
    assert!(
        journal.contains(POMPON) && !journal.contains(GAREN),
        "{journal}"
    );
    // what Tom takes away is his own
    let export = w.tom.get(&w.b, "/api/account/export").await;
    assert_eq!(export.status, 200);
    let tar = String::from_utf8_lossy(&export.body).into_owned();
    assert!(
        tar.contains("tom.mp3") && tar.contains(POMPON),
        "the export carries Tom's"
    );
    for secret in [GAREN, "lea.mp3", "Garen"] {
        assert!(!tar.contains(secret), "Tom's export carries {secret}");
    }
    // the session names Tom's households only
    let session = w.tom.get(&w.b, "/api/session").await.text();
    assert!(!session.contains(&w.chez_lea) && session.contains(&w.chez_tom));
}

#[tokio::test]
async fn the_same_gestures_work_for_the_owner() {
    let w = wall().await;
    let a = w
        .lea
        .call(
            &w.b,
            "POST",
            "/api/ctl",
            json!({ "mac": GAREN, "cmd": "ping" }),
        )
        .await;
    assert_eq!(a.status, 200, "{}", a.text());
    assert_eq!(w.heard.lock().unwrap().as_slice(), ["ping"]);
    let a = w
        .lea
        .call(
            &w.b,
            "POST",
            "/api/name",
            json!({ "mac": GAREN, "name": "Garenne" }),
        )
        .await;
    assert_eq!(a.status, 204, "{}", a.text());
    let a = w
        .lea
        .put(
            &w.b,
            &format!("/api/sound/chime.mp3?household={}", w.chez_lea),
            b"ID3 chime",
        )
        .await;
    assert_eq!(a.status, 200, "{}", a.text());
    let a = w
        .lea
        .call(
            &w.b,
            "DELETE",
            &format!("/api/sound/chime.mp3?household={}", w.chez_lea),
            json!({}),
        )
        .await;
    assert_eq!(a.status, 204, "{}", a.text());
}

#[tokio::test]
async fn the_rabbits_get_their_own_household_files_only() {
    let w = wall().await;
    assert_eq!(
        send(
            w.b.addr,
            "GET",
            &format!("/vl/sound/lea.mp3?m={GAREN}"),
            &[],
            b""
        )
        .await
        .status,
        200,
        "Garen gets Léa's sound"
    );
    assert_eq!(
        send(
            w.b.addr,
            "GET",
            &format!("/vl/sound/lea.mp3?m={POMPON}"),
            &[],
            b""
        )
        .await
        .status,
        404,
        "Pompon does not"
    );
    assert_eq!(
        send(w.b.addr, "GET", "/vl/sound/lea.mp3", &[], b"")
            .await
            .status,
        404,
        "nor does a request no rabbit signs"
    );
    assert_eq!(
        send(
            w.b.addr,
            "GET",
            &format!("/vl/sound/tom.mp3?m={POMPON}"),
            &[],
            b""
        )
        .await
        .status,
        200
    );
    // what the burrow keeps about a rabbit is not for the wire
    assert_eq!(
        send(w.b.addr, "GET", &format!("/name?m={GAREN}"), &[], b"")
            .await
            .status,
        404
    );
    assert_eq!(
        send(w.b.addr, "GET", &format!("/ears-up?m={GAREN}"), &[], b"")
            .await
            .status,
        404
    );
}

#[tokio::test]
async fn nobody_signed_in_gets_nothing() {
    let w = wall().await;
    let nobody = Person::default();
    for (method, path, body, _, _) in attempts(&w) {
        let a = nobody.call(&w.b, method, &path, body).await;
        assert_eq!(
            (a.status, a.code().as_str()),
            (401, "signed_out"),
            "{method} {path}"
        );
    }
    for path in [
        "/api/status",
        "/api/wake",
        "/api/wake/lapin.sim",
        "/api/account/export",
    ] {
        let a = nobody.get(&w.b, path).await;
        assert_eq!(a.status, 401, "GET {path}");
    }
    // the page itself, and the doors, stay open
    assert_eq!(nobody.get(&w.b, "/").await.status, 200);
    assert_eq!(
        nobody.get(&w.b, "/api/session").await.json()["state"],
        "signed_out"
    );
}

#[tokio::test]
async fn a_request_from_elsewhere_is_refused() {
    let w = wall().await;
    // no CSRF token: refused, though the cookie is right
    let mut forged = w.lea.clone();
    forged.csrf = None;
    let a = forged
        .call(
            &w.b,
            "POST",
            "/api/name",
            json!({ "mac": GAREN, "name": "x" }),
        )
        .await;
    assert_eq!((a.status, a.code().as_str()), (403, "csrf"));
    // Tom's token with Léa's cookie: refused
    forged.csrf = w.tom.csrf.clone();
    let a = forged
        .call(
            &w.b,
            "POST",
            "/api/name",
            json!({ "mac": GAREN, "name": "x" }),
        )
        .await;
    assert_eq!(a.code(), "csrf");
    // the browser says the request comes from another site
    let cookie = format!("clapier={}", w.lea.cookie.clone().unwrap());
    let a = send(
        w.b.addr,
        "POST",
        "/api/name",
        &[
            ("cookie", cookie.clone()),
            ("x-clapier-csrf", w.lea.csrf.clone().unwrap()),
            ("sec-fetch-site", "cross-site".into()),
            ("content-type", "application/json".into()),
        ],
        br#"{"mac":"0019db000001","name":"x"}"#,
    )
    .await;
    assert_eq!((a.status, a.code().as_str()), (403, "cross_site"));
    let a = send(
        w.b.addr,
        "POST",
        "/api/signin",
        &[
            ("origin", "http://evil.example".into()),
            ("content-type", "application/json".into()),
        ],
        r#"{"login":"Lea","password":"carotte des bois"}"#.as_bytes(),
    )
    .await;
    assert_eq!((a.status, a.code().as_str()), (403, "cross_site"));
}

#[tokio::test]
async fn letting_go_and_leaving_remove_what_they_say() {
    let w = wall().await;
    let o = w.b.overlay();
    // Léa lets Garen go: nobody's again, its name and key gone
    let a = w
        .lea
        .call(
            &w.b,
            "POST",
            &format!("/api/rabbits/{GAREN}/release"),
            json!({}),
        )
        .await;
    assert_eq!(a.status, 204, "{}", a.text());
    assert!(
        !common::owned(&w.b, GAREN).await,
        "nobody's, its key gone with it"
    );
    assert!(!o.join("rabbits").join(GAREN).join("name").exists());
    let status = w.lea.get(&w.b, "/api/status").await.text();
    assert!(
        !status.contains(r#""mac":"0019db000001","household""#),
        "{status}"
    );
    // near it, Léa sees it waiting to be claimed again
    assert!(
        status.contains(r#""nearby":[{"mac":"0019db000001""#),
        "{status}"
    );

    // Tom deletes his account: his household, its rabbit and files go
    let a = w
        .tom
        .call(
            &w.b,
            "POST",
            "/api/account/delete",
            json!({ "confirm": "tom", "password": "carotte des champs" }),
        )
        .await;
    assert_eq!(a.status, 204, "{}", a.text());
    assert!(!o.join("households").join(&w.chez_tom).exists());
    assert!(!common::owned(&w.b, POMPON).await && common::account(&w.b, "Tom").await.is_none());
    assert_eq!(w.tom.get(&w.b, "/api/status").await.status, 401);
    // the audit trail keeps what happened, not who nor from where
    let tom_lines = common::audit(&w.b)
        .await
        .into_iter()
        .filter(|e| e.action == "account.created")
        .collect::<Vec<_>>();
    assert!(
        tom_lines
            .iter()
            .all(|e| e.account.is_none() && e.ip.is_none()),
        "{tom_lines:?}"
    );
}

#[tokio::test]
async fn an_owner_with_members_must_hand_over_first() {
    let w = wall().await;
    let inv = w
        .lea
        .call(
            &w.b,
            "POST",
            &format!("/api/households/{}/invitations", w.chez_lea),
            json!({}),
        )
        .await
        .json();
    let joined = w
        .tom
        .call(&w.b, "POST", "/api/join", json!({ "token": inv["token"] }))
        .await;
    assert_eq!(joined.status, 200, "{}", joined.text());
    // Tom, a member now, sees and drives Garen
    let a = w
        .tom
        .call(
            &w.b,
            "POST",
            "/api/ctl",
            json!({ "mac": GAREN, "cmd": "ping" }),
        )
        .await;
    assert_eq!(a.status, 200, "{}", a.text());
    // but may not let it go, nor invite
    let a = w
        .tom
        .call(
            &w.b,
            "POST",
            &format!("/api/rabbits/{GAREN}/release"),
            json!({}),
        )
        .await;
    assert_eq!((a.status, a.code().as_str()), (403, "owners_only"));
    let a = w
        .tom
        .call(
            &w.b,
            "POST",
            &format!("/api/households/{}/invitations", w.chez_lea),
            json!({}),
        )
        .await;
    assert_eq!((a.status, a.code().as_str()), (403, "owners_only"));
    // Léa cannot leave him without an owner
    let a = w
        .lea
        .call(
            &w.b,
            "POST",
            "/api/account/delete",
            json!({ "confirm": "Léa", "password": "carotte des bois" }),
        )
        .await;
    assert_eq!(a.code(), "household_has_members");
}

/// A member drives a rabbit, but only its owners may send it to another
/// server or write it a firmware; who ordered either, or a restart, is in
/// the audit trail.
#[tokio::test]
async fn only_owners_move_or_flash_a_rabbit_and_the_trail_says_who() {
    let w = wall().await;
    let inv = w
        .lea
        .call(
            &w.b,
            "POST",
            &format!("/api/households/{}/invitations", w.chez_lea),
            json!({}),
        )
        .await
        .json();
    let joined = w
        .tom
        .call(&w.b, "POST", "/api/join", json!({ "token": inv["token"] }))
        .await;
    assert_eq!(joined.status, 200, "{}", joined.text());
    let ctl = |p: &Person, cmd: &str| {
        let (p, cmd) = (p.clone(), cmd.to_string());
        let b = &w.b;
        async move {
            p.call(b, "POST", "/api/ctl", json!({ "mac": GAREN, "cmd": cmd }))
                .await
        }
    };
    // Tom, a member: not to another server, no firmware, not even its check
    for cmd in [
        "server 203.0.113.5/vl",
        "fw /vl/fw/x.bin 4096 0011aabb",
        "fwcheck /vl/fw/x.bin 4096 0011aabb",
    ] {
        let a = ctl(&w.tom, cmd).await;
        assert_eq!((a.status, a.code().as_str()), (403, "owners_only"), "{cmd}");
    }
    for flash in [true, false] {
        let a = w
            .tom
            .call(
                &w.b,
                "POST",
                "/api/firmware",
                json!({ "mac": GAREN, "name": "lapin-0.1.bin", "flash": flash }),
            )
            .await;
        assert_eq!((a.status, a.code().as_str()), (403, "owners_only"));
    }
    // a gesture and a restart he may
    assert_eq!(ctl(&w.tom, "ping").await.status, 200);
    assert_eq!(ctl(&w.tom, "reboot").await.status, 200);
    // Léa, an owner, may move it
    let a = ctl(&w.lea, "server 192.168.1.10/vl").await;
    assert_eq!(a.status, 200, "{}", a.text());
    let heard = w.heard.lock().unwrap().clone();
    assert!(
        heard.iter().all(|h| !h.contains("203.0.113.5")),
        "{heard:?}"
    );
    assert!(heard.contains(&"server 192.168.1.10/vl".to_string()));
    // the trail: who restarted it, who moved it; no gesture
    let (lea, tom) = (
        common::account(&w.b, "Léa").await.unwrap().id,
        common::account(&w.b, "Tom").await.unwrap().id,
    );
    let kept: Vec<_> = common::audit(&w.b)
        .await
        .into_iter()
        .filter(|e| e.action.starts_with("rabbit."))
        .map(|e| (e.action, e.account, e.rabbit))
        .collect();
    let garen = Some(GAREN.to_string());
    assert_eq!(
        kept,
        [
            ("rabbit.rebooted".to_string(), Some(tom), garen.clone()),
            ("rabbit.moved".to_string(), Some(lea), garen),
        ]
    );
}
