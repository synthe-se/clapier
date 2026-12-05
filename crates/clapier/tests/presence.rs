//! Proof of presence, attacked: what a stranger who knows a rabbit's MAC
//! (it is printed under every rabbit) tried before, and must not get.
//! A rabbit nobody owns has no key: nothing on its line tells it from
//! someone calling in its name, and on the internet an address proves
//! nothing (docs/accounts.md, "Proof of presence").
//!
//! Hosted, the attacker and the household are at different public
//! addresses, as the proxy says them. At home, everything comes from
//! this machine: only what the line itself proves can be tested there.

mod common;

use std::time::Duration;

use clapier_line::frame::Kind;
use common::rabbit::{Rabbit, hosted, invite, until};
use common::{burrow, send, set_up};
use serde_json::json;

const VICTIM: &str = "0019db9c2815";
const ATTACKER_IP: &str = "203.0.113.9";
const HOME_IP: &str = "198.51.100.4";
const LINE: &str = "/vl/line";

fn fleet_ip(b: &common::Burrow, mac: &str) -> Option<String> {
    b.app
        .fleet
        .snapshot()
        .into_iter()
        .find(|r| r.mac.as_deref() == Some(mac))
        .map(|r| r.ip.to_string())
}

/// Nothing but pings and pongs comes down `line` for `within`: no order,
/// no key.
async fn nothing_comes(line: &mut Rabbit, within: Duration) {
    if let Some(f) = line.recv_within(within).await {
        assert!(
            f.header.kind != Kind::Order as u8 && f.header.kind != Kind::Key as u8,
            "a stranger's line was sent {} {:?}",
            f.header.kind,
            String::from_utf8_lossy(&f.body)
        );
    }
}

/// B1: someone invited, who knows the MAC, holds an open line in its
/// name from her own address and starts a claim by the button: before,
/// her line was "near" her, was sent `claim`, said `claim pressed` and
/// was handed the new key.
#[tokio::test]
async fn a_stranger_cannot_claim_a_rabbit_by_its_mac() {
    let (b, admin) = hosted(|_| {}).await;
    let mallory = invite(&b, &admin, "mallory", ATTACKER_IP).await;
    let _real = Rabbit::call(b.addr, LINE, VICTIM, Some(HOME_IP), None)
        .await
        .unwrap();
    let mut fake = Rabbit::call(b.addr, LINE, VICTIM, Some(ATTACKER_IP), None)
        .await
        .unwrap();
    until("her line up", || {
        b.app
            .line
            .hub
            .line(VICTIM)
            .is_some_and(|l| l.peer.ip().to_string() == ATTACKER_IP)
    })
    .await;
    // and a fetch in its name from her address, for good measure
    send(
        b.addr,
        "GET",
        &format!("/vl/bc.jsp?m={VICTIM}"),
        &[("x-forwarded-for", ATTACKER_IP.into())],
        b"",
    )
    .await;
    let s = mallory.get(&b, "/api/status").await.json();
    assert_eq!(s["nearby"], json!([]), "nothing is near anyone hosted: {s}");
    let a = mallory
        .call(
            &b,
            "POST",
            "/api/claim",
            json!({"mac": VICTIM, "proof": "button"}),
        )
        .await;
    assert_eq!(
        (a.status, a.code().as_str()),
        (403, "claim_by_token"),
        "{}",
        a.text()
    );
    // what she would say on her line is said to nobody
    fake.send(Kind::Answer, 1, b"claim pressed", false).await;
    fake.send(Kind::Event, 0, b"button click", false).await;
    nothing_comes(&mut fake, Duration::from_millis(800)).await;
    assert!(!common::owned(&b, VICTIM).await);
    assert!(b.app.store.rabbit_key(VICTIM).is_none());
}

/// B1: the colours went out as `led` orders over whatever line held the
/// MAC: the stranger's, who read them.
#[tokio::test]
async fn a_stranger_cannot_read_a_claims_colours() {
    let (b, admin) = hosted(|_| {}).await;
    let mallory = invite(&b, &admin, "mallory", ATTACKER_IP).await;
    let mut fake = Rabbit::call(b.addr, LINE, VICTIM, Some(ATTACKER_IP), None)
        .await
        .unwrap();
    until("her line up", || b.app.line.hub.is_up(VICTIM)).await;
    let a = mallory
        .call(
            &b,
            "POST",
            "/api/claim",
            json!({"mac": VICTIM, "proof": "colours"}),
        )
        .await;
    assert_eq!(a.code(), "claim_by_token", "{}", a.text());
    nothing_comes(&mut fake, Duration::from_millis(800)).await;
    assert!(!common::owned(&b, VICTIM).await);
}

/// B1: a household re-pairs its rabbit (it lost its key); a stranger
/// with no account swaps an open line in and says `button click`:
/// before, the household's existing key went to the stranger.
#[tokio::test]
async fn a_stranger_cannot_take_the_key_of_a_repair() {
    let (b, admin) = hosted(|_| {}).await;
    let alice = invite(&b, &admin, "alice", HOME_IP).await;
    let home = alice.household(&b).await;
    common::give(&b, VICTIM, &home).await;
    let mut real = Rabbit::call(b.addr, LINE, VICTIM, Some(HOME_IP), None)
        .await
        .unwrap();
    until("its line up", || b.app.line.hub.is_up(VICTIM)).await;
    let a = alice
        .call(
            &b,
            "POST",
            "/api/claim",
            json!({"mac": VICTIM, "proof": "button"}),
        )
        .await;
    // hosted, its household pairs it again by a token, not its button
    assert_eq!(a.code(), "claim_by_token", "{}", a.text());
    nothing_comes(&mut real, Duration::from_millis(300)).await;
    let mut fake = Rabbit::call(b.addr, LINE, VICTIM, Some(ATTACKER_IP), None)
        .await
        .unwrap();
    fake.send(Kind::Event, 0, b"button click", false).await;
    fake.send(Kind::Answer, 1, b"claim pressed", false).await;
    nothing_comes(&mut fake, Duration::from_millis(1200)).await;
}

/// An owned rabbit called in its name without its key, from the
/// internet: hosted, no key is handed on first contact.
#[tokio::test]
async fn a_key_is_never_handed_back_to_a_caller_by_its_mac() {
    let (b, admin) = hosted(|_| {}).await;
    let alice = invite(&b, &admin, "alice", HOME_IP).await;
    common::give(&b, VICTIM, &alice.household(&b).await).await;
    let mut fake = Rabbit::call(b.addr, LINE, VICTIM, Some(ATTACKER_IP), None)
        .await
        .unwrap();
    nothing_comes(&mut fake, Duration::from_millis(800)).await;
}

/// B1: a pulse over any line named any MAC, and the fleet moved that
/// MAC to the caller's address.
#[tokio::test]
async fn a_pulse_speaks_only_for_its_own_line() {
    let (b, _admin) = hosted(|_| {}).await;
    let _other = Rabbit::call(b.addr, LINE, "0019db000001", Some(HOME_IP), None)
        .await
        .unwrap();
    until("its address", || {
        fleet_ip(&b, "0019db000001").as_deref() == Some(HOME_IP)
    })
    .await;
    let mut fake = Rabbit::call(b.addr, LINE, VICTIM, Some(ATTACKER_IP), None)
        .await
        .unwrap();
    fake.send(
        Kind::Ping,
        0,
        b"garenne 0.16.0 up=1s link=4 mac=0019db000001",
        false,
    )
    .await;
    assert_eq!(
        fake.until(Kind::Pong, Duration::from_secs(2))
            .await
            .map(|f| f.header.kind),
        Some(Kind::Pong as u8)
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(fleet_ip(&b, "0019db000001").as_deref(), Some(HOME_IP));
}

/// B1: any fetch in a MAC's name moved its address, which "near" was
/// judged against.
#[tokio::test]
async fn a_fetch_does_not_move_a_rabbit_that_holds_a_line() {
    let (b, _admin) = hosted(|_| {}).await;
    let _real = Rabbit::call(b.addr, LINE, VICTIM, Some(HOME_IP), None)
        .await
        .unwrap();
    until("its line up", || b.app.line.hub.is_up(VICTIM)).await;
    until("its address", || {
        fleet_ip(&b, VICTIM).as_deref() == Some(HOME_IP)
    })
    .await;
    for path in [
        format!("/vl/bc.jsp?m={VICTIM}"),
        format!("/vl/motd.txt?m={VICTIM}"),
    ] {
        send(
            b.addr,
            "GET",
            &path,
            &[("x-forwarded-for", ATTACKER_IP.into())],
            b"",
        )
        .await;
    }
    assert_eq!(fleet_ip(&b, VICTIM).as_deref(), Some(HOME_IP));
}

/// Two open lines in one name, from two addresses: one is not the
/// rabbit, and nothing says which. Said in the log and the audit trail;
/// the MAC is unclaimable meanwhile (at home, where claims by the
/// button and the colours exist).
#[tokio::test]
async fn two_open_lines_in_one_name_are_said() {
    let (b, _admin) = hosted(|_| {}).await;
    let _real = Rabbit::call(b.addr, LINE, VICTIM, Some(HOME_IP), None)
        .await
        .unwrap();
    until("its line up", || b.app.line.hub.is_up(VICTIM)).await;
    let _fake = Rabbit::call(b.addr, LINE, VICTIM, Some(ATTACKER_IP), None)
        .await
        .unwrap();
    for _ in 0..100 {
        if common::audit(&b)
            .await
            .iter()
            .any(|e| e.action == "rabbit.line_contested")
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("two lines in one name, and nothing said");
}

/// A hosted clapier does not hear the LAN's log channel: a datagram from
/// anywhere could name any MAC, or say a press.
#[tokio::test]
async fn the_log_channel_is_not_heard_when_hosted() {
    let (b, _admin) = hosted(|_| {}).await;
    let port = std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let heard = tokio::time::timeout(
        Duration::from_secs(1),
        clapier::listen_pulses(b.app.clone(), port),
    )
    .await;
    assert!(heard.is_ok(), "the listener returns at once when hosted");
}

/// F4: one open line, in any MAC's name, sent 20 000 events of 1 KB a
/// second into the events every line shares, and the log.
#[tokio::test]
async fn one_open_line_cannot_flood_the_events() {
    let (b, _admin) = hosted(|_| {}).await;
    let mut fake = Rabbit::call(b.addr, LINE, VICTIM, Some(ATTACKER_IP), None)
        .await
        .unwrap();
    until("its line up", || b.app.line.hub.is_up(VICTIM)).await;
    let body = vec![b'x'; 1000];
    for _ in 0..2_000 {
        fake.send(Kind::Event, 0, &body, false).await;
    }
    let bye = fake.until(Kind::Bye, Duration::from_secs(3)).await;
    assert!(bye.is_some(), "the line is closed with a BYE");
    until("the line down", || !b.app.line.hub.is_up(VICTIM)).await;
}

// ---- at home: what the line itself proves ----

/// A claim by the button over a line: the press is the answer to the
/// `claim` order, on the line it went to. A `button click` said as an
/// event proves nothing (anyone may say it on an open line).
#[tokio::test]
async fn at_home_a_press_said_as_an_event_proves_nothing() {
    let b = burrow(|_| {}).await;
    tokio::spawn(clapier::line::follow(b.app.clone()));
    let lea = set_up(&b, "Léa").await;
    let mut real = Rabbit::call(b.addr, LINE, VICTIM, None, None)
        .await
        .unwrap();
    until("its line up", || b.app.line.hub.is_up(VICTIM)).await;
    let a = lea
        .call(
            &b,
            "POST",
            "/api/claim",
            json!({"mac": VICTIM, "proof": "button"}),
        )
        .await;
    assert_eq!(a.status, 200, "{}", a.text());
    let order = real
        .until(Kind::Order, Duration::from_secs(3))
        .await
        .unwrap();
    assert!(order.body.starts_with(b"claim "));
    real.send(Kind::Event, 0, b"button click", false).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!common::owned(&b, VICTIM).await, "an event is no press");
    // its answer to the order is
    real.send(Kind::Answer, order.header.seq, b"claim pressed", false)
        .await;
    let key = real.until(Kind::Key, Duration::from_secs(3)).await;
    assert!(key.is_some(), "its key, over its line");
    assert!(common::owned(&b, VICTIM).await);
}

/// A line that takes over during a claim by the button gets neither the
/// press nor the key: the claim keeps to the line its order went to.
#[tokio::test]
async fn at_home_a_line_that_takes_over_gets_nothing() {
    let b = burrow(|_| {}).await;
    tokio::spawn(clapier::line::follow(b.app.clone()));
    let lea = set_up(&b, "Léa").await;
    let mut real = Rabbit::call(b.addr, LINE, VICTIM, None, None)
        .await
        .unwrap();
    until("its line up", || b.app.line.hub.is_up(VICTIM)).await;
    let a = lea
        .call(
            &b,
            "POST",
            "/api/claim",
            json!({"mac": VICTIM, "proof": "button"}),
        )
        .await;
    assert_eq!(a.status, 200, "{}", a.text());
    assert!(
        real.until(Kind::Order, Duration::from_secs(3))
            .await
            .is_some()
    );
    let mut fake = Rabbit::call(b.addr, LINE, VICTIM, None, None)
        .await
        .unwrap();
    fake.send(Kind::Event, 0, b"button click", false).await;
    fake.send(Kind::Answer, 1, b"claim pressed", false).await;
    nothing_comes(&mut fake, Duration::from_millis(1200)).await;
    assert!(!common::owned(&b, VICTIM).await);
}
