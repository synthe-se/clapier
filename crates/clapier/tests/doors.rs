//! A hosted clapier with its doors open: anybody may register, so what
//! keeps it safe must hold. An account proves its address before it may
//! claim a rabbit, keep files or invite; registrations are limited per
//! address and in all; a household keeps no more than its quota; an
//! account that never proved its address is forgotten after two days,
//! with its files.

mod common;

use std::sync::{Arc, Mutex};

use clapier::mail::{Mailer, Message, Sending};
use common::{Burrow, Person, burrow, send};
use serde_json::json;

/// A mail server that keeps what it is given.
#[derive(Default)]
struct Outbox(Mutex<Vec<Message>>);

impl Mailer for Outbox {
    fn send<'a>(&'a self, message: &'a Message) -> Sending<'a> {
        self.0.lock().unwrap().push(message.clone());
        Box::pin(async { Ok(()) })
    }
}

async fn open_doors(outbox: Arc<Outbox>, quota: Option<u64>) -> Burrow {
    burrow(|c| {
        c.hosted = true;
        c.public_origin = Some("https://clapier.example".into());
        c.passwords = true;
        c.registration = clapier::Registration::Open;
        c.email_required = true;
        c.quota = quota;
        c.mailer = Some(outbox);
    })
    .await
}

/// Someone registering from `ip` (behind the proxy).
async fn register(
    b: &Burrow,
    ip: &str,
    login: &str,
    password: &str,
    email: &str,
) -> common::Answer {
    send(
        b.addr,
        "POST",
        "/api/register",
        &[
            ("x-forwarded-for", ip.to_string()),
            ("content-type", "application/json".into()),
        ],
        json!({ "login": login, "password": password, "email": email })
            .to_string()
            .as_bytes(),
    )
    .await
}

async fn call(
    b: &Burrow,
    p: &Person,
    ip: &str,
    method: &str,
    path: &str,
    body: serde_json::Value,
) -> common::Answer {
    let h = [
        (
            "cookie",
            format!("__Host-clapier={}", p.cookie.clone().unwrap()),
        ),
        ("x-clapier-csrf", p.csrf.clone().unwrap_or_default()),
        ("x-forwarded-for", ip.to_string()),
        ("content-type", "application/json".into()),
    ];
    send(b.addr, method, path, &h, body.to_string().as_bytes()).await
}

async fn put(b: &Burrow, p: &Person, ip: &str, path: &str, bytes: &[u8]) -> common::Answer {
    let h = [
        (
            "cookie",
            format!("__Host-clapier={}", p.cookie.clone().unwrap()),
        ),
        ("x-clapier-csrf", p.csrf.clone().unwrap_or_default()),
        ("x-forwarded-for", ip.to_string()),
        ("content-type", "application/octet-stream".into()),
    ];
    send(b.addr, "PUT", path, &h, bytes).await
}

async fn csrf(b: &Burrow, cookie: &str) -> String {
    let s = send(
        b.addr,
        "GET",
        "/api/session",
        &[("cookie", format!("__Host-clapier={cookie}"))],
        b"",
    )
    .await
    .json();
    s["csrf"].as_str().unwrap_or_default().to_string()
}

#[tokio::test]
async fn an_address_is_proven_before_anything_is_kept() {
    let outbox = Arc::new(Outbox::default());
    let b = open_doors(outbox.clone(), None).await;
    const IP: &str = "203.0.113.9";
    // the first account (the operator's): with the code printed at start
    let code = b.app.setup_code.clone().unwrap();
    send(
        b.addr,
        "POST",
        "/api/setup",
        &[
            ("x-forwarded-for", "198.51.100.1".into()),
            ("content-type", "application/json".into()),
        ],
        json!({ "login": "Admin", "password": "carotte des bois", "code": code })
            .to_string()
            .as_bytes(),
    )
    .await;
    // anybody may open an account, with an address
    let a = register(&b, IP, "Léa", "carotte des bois", "").await;
    assert_eq!(a.code(), "email_needed");
    let a = register(&b, IP, "Léa", "carotte des bois", "lea@example.org").await;
    assert_eq!(a.status, 200, "{}", a.text());
    let cookie = a
        .head
        .lines()
        .find_map(|l| l.strip_prefix("set-cookie: __Host-clapier="))
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let lea = Person {
        csrf: Some(csrf(&b, &cookie).await),
        cookie: Some(cookie),
    };
    let household = send(
        b.addr,
        "GET",
        "/api/session",
        &[(
            "cookie",
            format!("__Host-clapier={}", lea.cookie.clone().unwrap()),
        )],
        b"",
    )
    .await
    .json()["households"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // not proven yet: no rabbit, no file, no invitation
    common::send(
        b.addr,
        "GET",
        "/vl/bc.jsp?m=0019db0a0b0c",
        &[("x-forwarded-for", IP.into())],
        b"",
    )
    .await;
    let a = call(
        &b,
        &lea,
        IP,
        "POST",
        "/api/claim",
        json!({ "mac": "0019db0a0b0c", "proof": "colours" }),
    )
    .await;
    assert_eq!((a.status, a.code().as_str()), (403, "email_unverified"));
    let a = put(
        &b,
        &lea,
        IP,
        &format!("/api/sound/x.mp3?household={household}"),
        b"ID3 sound",
    )
    .await;
    assert_eq!((a.status, a.code().as_str()), (403, "email_unverified"));
    let a = call(
        &b,
        &lea,
        IP,
        "POST",
        &format!("/api/households/{household}/invitations"),
        json!({}),
    )
    .await;
    assert_eq!((a.status, a.code().as_str()), (403, "email_unverified"));

    // the link that went to her address proves it
    for _ in 0..50 {
        if outbox
            .0
            .lock()
            .unwrap()
            .iter()
            .any(|m| m.to == "lea@example.org")
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let mail = outbox
        .0
        .lock()
        .unwrap()
        .iter()
        .find(|m| m.to == "lea@example.org")
        .cloned()
        .expect("a link sent");
    assert!(
        mail.text.contains("https://clapier.example/verify#"),
        "from the configured origin only"
    );
    let token = mail
        .text
        .split("/verify#")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_string();
    let a = send(
        b.addr,
        "POST",
        "/api/email/verify",
        &[("content-type", "application/json".into())],
        json!({ "token": token }).to_string().as_bytes(),
    )
    .await;
    assert_eq!(a.status, 204, "{}", a.text());
    let a = put(
        &b,
        &lea,
        IP,
        &format!("/api/sound/x.mp3?household={household}"),
        b"ID3 sound",
    )
    .await;
    assert_eq!(a.status, 200, "proven: {}", a.text());
}

#[tokio::test]
async fn registrations_are_limited_per_address_and_in_all() {
    let b = open_doors(Arc::new(Outbox::default()), None).await;
    // five an hour from one address (counted whether they succeed or not)
    for i in 0..5 {
        let a = register(
            &b,
            "203.0.113.9",
            &format!("x{i}"),
            "short",
            "x@example.org",
        )
        .await;
        assert_eq!(a.code(), "password_short");
    }
    let a = register(&b, "203.0.113.9", "x5", "short", "x@example.org").await;
    assert_eq!((a.status, a.code().as_str()), (429, "too_many"));
    // sixty an hour in all, whatever the addresses
    for i in 0..55 {
        let a = register(
            &b,
            &format!("198.51.100.{i}"),
            "yy",
            "short",
            "y@example.org",
        )
        .await;
        assert_eq!(a.code(), "password_short", "{i}");
    }
    let a = register(&b, "192.0.2.77", "zz", "short", "z@example.org").await;
    assert_eq!((a.status, a.code().as_str()), (429, "too_many"));
}

#[tokio::test]
async fn a_household_keeps_no_more_than_its_quota() {
    let outbox = Arc::new(Outbox::default());
    let b = open_doors(outbox, Some(4096)).await;
    let code = b.app.setup_code.clone().unwrap();
    let a = send(
        b.addr,
        "POST",
        "/api/setup",
        &[
            ("x-forwarded-for", "198.51.100.1".into()),
            ("content-type", "application/json".into()),
        ],
        json!({ "login": "Admin", "password": "carotte des bois", "code": code })
            .to_string()
            .as_bytes(),
    )
    .await;
    let cookie = a
        .head
        .lines()
        .find_map(|l| l.strip_prefix("set-cookie: __Host-clapier="))
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let admin = Person {
        csrf: Some(csrf(&b, &cookie).await),
        cookie: Some(cookie.clone()),
    };
    let household = send(
        b.addr,
        "GET",
        "/api/session",
        &[("cookie", format!("__Host-clapier={cookie}"))],
        b"",
    )
    .await
    .json()["households"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let mut sound = b"ID3".to_vec();
    sound.resize(3000, 0);
    let a = put(
        &b,
        &admin,
        "198.51.100.1",
        &format!("/api/sound/a.mp3?household={household}"),
        &sound,
    )
    .await;
    assert_eq!(a.status, 200, "{}", a.text());
    let a = put(
        &b,
        &admin,
        "198.51.100.1",
        &format!("/api/sound/b.mp3?household={household}"),
        &sound,
    )
    .await;
    assert_eq!((a.status, a.code().as_str()), (507, "quota"));
    // the same name again replaces, and fits
    let a = put(
        &b,
        &admin,
        "198.51.100.1",
        &format!("/api/sound/a.mp3?household={household}"),
        &sound,
    )
    .await;
    assert_eq!(a.status, 200, "{}", a.text());
}

#[tokio::test]
async fn an_address_never_proven_is_forgotten_after_two_days() {
    let outbox = Arc::new(Outbox::default());
    let b = open_doors(outbox, None).await;
    let code = b.app.setup_code.clone().unwrap();
    send(
        b.addr,
        "POST",
        "/api/setup",
        &[
            ("x-forwarded-for", "198.51.100.1".into()),
            ("content-type", "application/json".into()),
        ],
        json!({ "login": "Admin", "password": "carotte des bois", "code": code })
            .to_string()
            .as_bytes(),
    )
    .await;
    let a = register(
        &b,
        "203.0.113.9",
        "Late",
        "carotte des bois",
        "late@example.org",
    )
    .await;
    assert_eq!(a.status, 200, "{}", a.text());
    let late = common::account(&b, "Late").await.unwrap();
    // a folder of its household, as a file would leave
    let household = {
        let mut d = b.app.store.read().await.unwrap();
        d.households_of(&late.id).await.unwrap()[0].0.id.clone()
    };
    let dir = b.overlay().join("households").join(household.as_str());
    std::fs::create_dir_all(&dir).unwrap();
    // two days later and a bit
    {
        let mut d = b.app.store.write().await.unwrap();
        d.backdate(late.id.as_str(), clapier_accounts::now() as i64 - 49 * 3600)
            .await;
        d.commit().await.unwrap();
    }
    b.app.keep_house().await;
    assert!(common::account(&b, "Late").await.is_none(), "forgotten");
    assert!(!dir.exists(), "with its household's files");
    assert!(common::account(&b, "Admin").await.is_some());
}

/// An invitation-only clapier: strangers knocking from many addresses
/// spend their own budgets, never the whole clapier's, so the person who
/// was invited still gets in.
#[tokio::test]
async fn strangers_cannot_lock_out_the_invited() {
    let b = burrow(|c| {
        c.hosted = true;
        c.public_origin = Some("https://clapier.example".into());
        c.passwords = true;
        c.registration = clapier::Registration::Invite;
    })
    .await;
    for i in 0..80 {
        let a = register(
            &b,
            &format!("198.51.100.{i}"),
            "intrus",
            "carotte des bois",
            "",
        )
        .await;
        assert_eq!(a.code(), "invitation_needed", "{i}");
    }
    // the operator, with the code printed at start, from another address
    let code = b.app.setup_code.clone().unwrap();
    let a = send(
        b.addr,
        "POST",
        "/api/setup",
        &[
            ("x-forwarded-for", "192.0.2.10".into()),
            ("content-type", "application/json".into()),
        ],
        json!({ "login": "Admin", "password": "carotte des bois", "code": code })
            .to_string()
            .as_bytes(),
    )
    .await;
    assert_eq!(a.status, 200, "{}", a.text());
    let cookie = a
        .head
        .lines()
        .find_map(|l| l.strip_prefix("set-cookie: __Host-clapier="))
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let admin = Person {
        csrf: Some(csrf(&b, &cookie).await),
        cookie: Some(cookie),
    };
    let inv = call(
        &b,
        &admin,
        "192.0.2.10",
        "POST",
        "/api/clapier/invitations",
        json!({}),
    )
    .await;
    assert_eq!(inv.status, 200, "{}", inv.text());
    let token = inv.json()["token"].as_str().unwrap().to_string();
    // the invited person, from yet another address, gets in
    let a = send(
        b.addr,
        "POST",
        "/api/register",
        &[
            ("x-forwarded-for", "203.0.113.50".into()),
            ("content-type", "application/json".into()),
        ],
        json!({ "login": "Léa", "password": "carotte des champs", "invitation": token })
            .to_string()
            .as_bytes(),
    )
    .await;
    assert_eq!(a.status, 200, "the invited person got in: {}", a.text());
}

/// The operator's account, made with the code printed at start, and its
/// household.
async fn operator(b: &Burrow, ip: &str) -> (Person, String) {
    let code = b.app.setup_code.clone().unwrap();
    let a = send(
        b.addr,
        "POST",
        "/api/setup",
        &[
            ("x-forwarded-for", ip.into()),
            ("content-type", "application/json".into()),
        ],
        json!({ "login": "Admin", "password": "carotte des bois", "code": code })
            .to_string()
            .as_bytes(),
    )
    .await;
    assert_eq!(a.status, 200, "{}", a.text());
    let cookie = a
        .head
        .lines()
        .find_map(|l| l.strip_prefix("set-cookie: __Host-clapier="))
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let admin = Person {
        csrf: Some(csrf(b, &cookie).await),
        cookie: Some(cookie),
    };
    let household = call(b, &admin, ip, "GET", "/api/session", json!({}))
        .await
        .json()["households"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    (admin, household)
}

/// Uploads sent together are counted one after the other: room for three
/// sounds exactly, twelve sent at once, three kept and the household
/// exactly full.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn uploads_sent_together_stay_within_the_quota() {
    const SOUND: usize = 3000;
    let b = open_doors(Arc::new(Outbox::default()), Some(3 * SOUND as u64)).await;
    let (admin, household) = operator(&b, "198.51.100.1").await;
    let mut sound = b"ID3".to_vec();
    sound.resize(SOUND, 0);
    let b = Arc::new(b);
    let tries: Vec<_> = (0..12)
        .map(|i| {
            let (b, admin, sound) = (b.clone(), admin.clone(), sound.clone());
            let path = format!("/api/sound/s{i}.mp3?household={household}");
            tokio::spawn(async move { put(&b, &admin, "198.51.100.1", &path, &sound).await })
        })
        .collect();
    let mut kept = 0;
    for t in tries {
        let a = t.await.unwrap();
        match a.status {
            200 => kept += 1,
            507 => assert_eq!(a.code(), "quota"),
            other => panic!("{other} {}", a.text()),
        }
    }
    assert_eq!(kept, 3);
    let dir = b
        .overlay()
        .join("households")
        .join(&household)
        .join("vl/sound");
    let bytes: u64 = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().metadata().unwrap().len())
        .sum();
    assert_eq!(bytes, 3 * SOUND as u64);
}

/// One IPv6 host may take any address of its /64: the limits per address
/// count the /64, or a single host would bring billions of fresh budgets.
#[tokio::test]
async fn an_ipv6_network_has_one_budget() {
    let b = open_doors(Arc::new(Outbox::default()), None).await;
    for i in 1..=5 {
        let a = register(
            &b,
            &format!("2001:db8:1:2:{i:x}::{i:x}"),
            &format!("x{i}"),
            "short",
            "x@example.org",
        )
        .await;
        assert_eq!(a.code(), "password_short", "{i}");
    }
    let a = register(&b, "2001:db8:1:2:ffff::1", "x6", "short", "x@example.org").await;
    assert_eq!((a.status, a.code().as_str()), (429, "too_many"));
    // the next /64 is someone else's
    let a = register(&b, "2001:db8:1:3::1", "x7", "short", "x@example.org").await;
    assert_eq!(a.code(), "password_short");
}

/// A request at a door: method, path, headers, body, the status it gets.
type Knock = (
    &'static str,
    &'static str,
    Vec<(&'static str, String)>,
    Vec<u8>,
    u16,
);

/// The doors that need no session take no write lock to refuse: a
/// recovery code for a login nobody has, a link nobody was sent, a
/// session nobody holds, a recovery asked for an address nobody gave.
/// While a writer holds the database, each is answered at once, where it
/// used to queue for the lock (five seconds, then `state_failed`).
#[tokio::test]
async fn refusals_at_the_doors_take_no_write_lock() {
    let state = tempfile::tempdir().unwrap();
    let outbox = Arc::new(Outbox::default());
    let b = burrow(|c| {
        c.state = Some(state.path().to_path_buf());
        c.hosted = true;
        c.public_origin = Some("https://clapier.example".into());
        c.passwords = true;
        c.mailer = Some(outbox.clone());
    })
    .await;
    let json = |v: serde_json::Value| v.to_string().into_bytes();
    let link = "ab".repeat(32);
    let tries: [Knock; 5] = [
        (
            "POST",
            "/api/signin/code",
            vec![],
            json(json!({ "login": "personne", "code": "abcd-efgh-ijkl" })),
            401,
        ),
        (
            "POST",
            "/api/email/verify",
            vec![],
            json(json!({ "token": link })),
            422,
        ),
        (
            "POST",
            "/api/recover/open",
            vec![],
            json(json!({ "token": link })),
            422,
        ),
        (
            "DELETE",
            "/api/session",
            vec![("cookie", format!("__Host-clapier={link}"))],
            vec![],
            204,
        ),
        // last: its work goes on after its answer
        (
            "POST",
            "/api/recover",
            vec![],
            json(json!({ "address": "personne@example.org" })),
            202,
        ),
    ];
    // the pool's four connections open, as on a server that has run a
    // while (one opened now would wait for the writer to set itself up)
    let mut warm = Vec::new();
    for _ in 0..4 {
        warm.push(b.app.store.read().await.unwrap());
    }
    drop(warm);
    let writer = b.app.store.write().await.unwrap();
    for (method, path, mut headers, body, status) in tries {
        headers.push(("x-forwarded-for", "203.0.113.9".into()));
        headers.push(("content-type", "application/json".into()));
        let a = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            send(b.addr, method, path, &headers, &body),
        )
        .await
        .unwrap_or_else(|_| panic!("{path} waited for the write lock"));
        assert_eq!(a.status, status, "{path}: {}", a.text());
    }
    drop(writer);
    assert!(outbox.0.lock().unwrap().is_empty());
}
