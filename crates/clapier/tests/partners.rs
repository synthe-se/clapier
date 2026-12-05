//! Rabbits paired, against the real server on real sockets: fake rabbits
//! hold their lines as garenne does (or live on the home network: their
//! log channel heard, their control port answering), a hand moves one's
//! ears, the other is ordered there within a second, each rabbit's "ears
//! up" applied. No echo; a partner away is passed over, not queued; the
//! wall (nobody pairs, nor drives through a pair, a rabbit not theirs);
//! households related by a code, then blocked.

mod common;

use std::time::{Duration, Instant};

use clapier_line::auth::{Dir, Key, Session};
use clapier_line::frame::{self, FLAG_TAGGED, Frame, Header, Kind};
use common::{
    Burrow, Person, burrow, control_port, give, household, invited, rabbit_calls, set_up,
};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const GAREN: &str = "0019db000001";
const NOISETTE: &str = "0019db000003";
const POMPON: &str = "0019db000002";

fn mac_bytes(mac: &str) -> [u8; 6] {
    std::array::from_fn(|i| u8::from_str_radix(&mac[i * 2..i * 2 + 2], 16).unwrap())
}

/// A rabbit holding its line, keyed, as garenne/line.mtl does.
struct Rabbit {
    mac: &'static str,
    sock: TcpStream,
    buf: Vec<u8>,
    tx_seq: u16,
    session: Session,
}

impl Rabbit {
    async fn call(b: &Burrow, mac: &'static str) -> Rabbit {
        Rabbit::call_as(b, mac, "0.17.0").await
    }

    /// The same, as a garenne of `version` (from 0.20.0, its head held
    /// records a voice: `talk.mtl`).
    async fn call_as(b: &Burrow, mac: &'static str, version: &str) -> Rabbit {
        let key = b
            .app
            .store
            .rabbit_key(mac)
            .and_then(|k| Key::from_hex(&k.secret))
            .expect("an owned rabbit has its key");
        let nr = [0x42; 8];
        let mut sock = TcpStream::connect(b.addr).await.unwrap();
        let request = format!(
            "GET /vl/line?m={mac}&v={version}&n={}&k={} HTTP/1.1\r\nHost: clapier.local\r\n\
             User-Agent: garenne/{version}\r\nConnection: Upgrade\r\nUpgrade: clapier/1\r\n\r\n",
            clapier_line::auth::hex(&nr),
            key.id()
        );
        sock.write_all(request.as_bytes()).await.unwrap();
        let mut buf = Vec::new();
        let head_end = loop {
            let mut chunk = [0u8; 512];
            let n = sock.read(&mut chunk).await.unwrap();
            assert!(n > 0, "{}", String::from_utf8_lossy(&buf));
            buf.extend_from_slice(&chunk[..n]);
            if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break i + 4;
            }
        };
        assert!(buf.starts_with(b"HTTP/1.1 101"));
        buf.drain(..head_end);
        let mut r = Rabbit {
            mac,
            sock,
            buf,
            tx_seq: 0,
            session: key.session(&mac_bytes(mac), &nr, &[0; 8]),
        };
        let welcome = r.recv().await.expect("a welcome");
        assert_eq!(welcome.body[1], 1, "a keyed line");
        let ns: [u8; 8] = welcome.body[4..12].try_into().unwrap();
        r.session = key.session(&mac_bytes(mac), &nr, &ns);
        r.send(
            Kind::Hello,
            1,
            format!("garenne {version}").as_bytes(),
            true,
        )
        .await;
        for _ in 0..100 {
            if b.app.line.hub.line(mac).is_some_and(|l| l.keyed) {
                return r;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("{mac}: no keyed line");
    }

    async fn send(&mut self, kind: Kind, refn: u16, body: &[u8], tagged: bool) {
        self.tx_seq += 1;
        let h = Header {
            kind: kind as u8,
            flags: if tagged { FLAG_TAGGED } else { 0 },
            len: body.len() as u16,
            seq: self.tx_seq,
            refn,
        };
        let tag = tagged.then(|| self.session.tag(Dir::FromRabbit, &h.to_bytes(), body));
        self.sock
            .write_all(&frame::encode(&h, body, tag.as_ref()))
            .await
            .unwrap();
    }

    async fn recv(&mut self) -> Option<Frame> {
        loop {
            if let Some((f, n)) = frame::split(&self.buf).unwrap() {
                self.buf.drain(..n);
                return Some(f);
            }
            let mut chunk = [0u8; 1024];
            let n = self.sock.read(&mut chunk).await.ok()?;
            if n == 0 {
                return None;
            }
            self.buf.extend_from_slice(&chunk[..n]);
        }
    }

    /// Its head held, a voice recorded and let go, as talk.mtl sends it:
    /// the codec's blocks in VOICE frames, then how many bytes went
    /// (`said`, to tell a voice that did not come whole).
    async fn speaks(&mut self, adpcm: &[u8], said: usize) {
        use clapier_line::session::voice;
        self.send(
            Kind::Voice,
            0,
            &[voice::BEGIN, voice::IMA_ADPCM, 0x1f, 0x40],
            false,
        )
        .await;
        for part in adpcm.chunks(1023) {
            self.send(Kind::Voice, 0, &[&[voice::DATA], part].concat(), false)
                .await;
        }
        let end = [&[voice::END][..], &(said as u32).to_be_bytes()].concat();
        self.send(Kind::Voice, 0, &end, false).await;
    }

    /// garenne found its ears again where a hand left them.
    async fn hand_moved(&mut self, pose: &str) {
        self.send(Kind::Event, 0, format!("ears {pose}").as_bytes(), false)
            .await;
    }

    /// The next order within `within`, answered as garenne answers it;
    /// `None` when none came.
    async fn order(&mut self, within: Duration) -> Option<String> {
        let until = Instant::now() + within;
        loop {
            let left = until.checked_duration_since(Instant::now())?;
            let f = tokio::time::timeout(left, self.recv()).await.ok()??;
            if f.header.kind != Kind::Order as u8 {
                continue;
            }
            let tag = f.tag.expect("an order is tagged on a keyed line");
            assert!(
                self.session
                    .verify(Dir::FromServer, &f.header.to_bytes(), &f.body, &tag),
                "{}: an order its key did not tag",
                self.mac
            );
            let verb = String::from_utf8(f.body).unwrap();
            self.send(Kind::Answer, f.header.seq, b"ok ears moving", false)
                .await;
            return Some(verb);
        }
    }
}

struct Home {
    b: Burrow,
    lea: Person,
    tom: Person,
    chez_lea: String,
    chez_tom: String,
    heard: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

/// Léa owns Garen and Noisette ("Chez Léa"), Tom owns Pompon ("Chez
/// Tom"); every rabbit has called once (the fleet knows them).
async fn home() -> Home {
    home_with(None).await
}

/// The same, with a LAME (`None`: none at all).
async fn home_with(lame: Option<std::path::PathBuf>) -> Home {
    let port = control_port();
    let b = burrow(|c| {
        c.ctl_port = port.port;
        c.lame = lame;
    })
    .await;
    tokio::spawn(clapier::line::follow(b.app.clone()));
    let lea = set_up(&b, "Léa").await;
    let tom = invited(&b, &lea, "Tom").await;
    let (chez_lea, chez_tom) = (household(&b, &lea).await, household(&b, &tom).await);
    for (mac, h) in [
        (GAREN, &chez_lea),
        (NOISETTE, &chez_lea),
        (POMPON, &chez_tom),
    ] {
        rabbit_calls(&b, mac).await;
        give(&b, mac, h).await;
    }
    Home {
        b,
        lea,
        tom,
        chez_lea,
        chez_tom,
        heard: port.heard,
    }
}

fn ears_up(b: &Burrow, mac: &str, up: &str) {
    let dir = b.overlay().join("rabbits").join(mac);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("ears-up"), format!("{up}\n")).unwrap();
}

const SOON: Duration = Duration::from_secs(1);

#[tokio::test]
async fn ears_moved_on_one_rabbit_move_its_partners_over_their_lines() {
    let h = home().await;
    let (b, lea) = (&h.b, &h.lea);
    // Garen's ears stand up at 2,15; Noisette's at 0,1
    ears_up(b, GAREN, "2,15");
    ears_up(b, NOISETTE, "0,1");
    let mut garen = Rabbit::call(b, GAREN).await;
    let mut noisette = Rabbit::call(b, NOISETTE).await;

    // not paired yet: a move goes nowhere
    garen.hand_moved("6 2").await;
    assert_eq!(noisette.order(Duration::from_millis(300)).await, None);

    let a = lea
        .call(
            b,
            "POST",
            &format!("/api/rabbits/{GAREN}/partner"),
            json!({ "partner": NOISETTE }),
        )
        .await;
    assert_eq!(a.status, 204, "{}", a.text());

    // four holes down from up on each ear: Noisette's own up, plus four
    let t = Instant::now();
    garen.hand_moved("6 2").await;
    assert_eq!(noisette.order(SOON).await.as_deref(), Some("ears 4 5"));
    assert!(t.elapsed() < SOON, "within a second: {:?}", t.elapsed());

    // Noisette's motors moved her ears: were she to say so, it is no hand
    noisette.hand_moved("4 5").await;
    assert_eq!(
        garen.order(Duration::from_millis(500)).await,
        None,
        "no echo"
    );
    let view = lea.get(b, "/api/partners").await.json();
    let noisette_view = view["rabbits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["mac"] == NOISETTE)
        .unwrap()
        .clone();
    assert_eq!(noisette_view["carried"], "echo");
    let garen_view = view["rabbits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["mac"] == GAREN)
        .unwrap()
        .clone();
    assert_eq!(garen_view["partner"]["mac"], NOISETTE);
    assert_eq!(garen_view["partner"]["awake"], true);
    assert_eq!(garen_view["carried"], "followed");
    assert!(garen_view["moved_s"].as_u64().unwrap() < 5);

    // an ear Garen does not know stays where it is on Noisette
    garen.hand_moved("2 -").await;
    assert_eq!(noisette.order(SOON).await.as_deref(), Some("ears 0 -"));

    // either side unpairs: a move goes nowhere again
    let a = lea
        .call(
            b,
            "DELETE",
            &format!("/api/rabbits/{NOISETTE}/partner"),
            json!({}),
        )
        .await;
    assert_eq!(a.status, 204);
    garen.hand_moved("9 9").await;
    assert_eq!(noisette.order(Duration::from_millis(300)).await, None);
}

/// Léa's Garen and Noisette, paired; nobody else's rabbit around.
async fn paired_at_home() -> (Burrow, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    let port = control_port();
    let b = burrow(|c| c.ctl_port = port.port).await;
    tokio::spawn(clapier::line::follow(b.app.clone()));
    let lea = set_up(&b, "Léa").await;
    let chez_lea = household(&b, &lea).await;
    for mac in [GAREN, NOISETTE] {
        rabbit_calls(&b, mac).await;
        give(&b, mac, &chez_lea).await;
    }
    let a = lea
        .call(
            &b,
            "POST",
            &format!("/api/rabbits/{GAREN}/partner"),
            json!({ "partner": NOISETTE }),
        )
        .await;
    assert_eq!(a.status, 204, "{}", a.text());
    (b, port.heard)
}

#[tokio::test]
async fn at_home_a_rabbit_without_its_line_is_heard_on_the_log_channel() {
    let (b, heard) = paired_at_home().await;
    // Garen has no line, only the home network: its log channel says it;
    // Noisette, on her line, follows
    let mut noisette = Rabbit::call(&b, NOISETTE).await;
    let t = Instant::now();
    clapier::partners::heard_on_lan(&b.app, "127.0.0.1".parse().unwrap(), "3 3").await;
    assert_eq!(noisette.order(SOON).await.as_deref(), Some("ears 3 3"));
    assert!(t.elapsed() < SOON);
    // a log line from an address the burrow does not know drives nothing,
    // nor one from a public address (never taken for a home rabbit)
    clapier::partners::heard_on_lan(&b.app, "192.168.1.250".parse().unwrap(), "1 1").await;
    clapier::partners::heard_on_lan(&b.app, "203.0.113.9".parse().unwrap(), "1 1").await;
    assert_eq!(noisette.order(Duration::from_millis(300)).await, None);
    assert!(heard.lock().unwrap().is_empty());
}

#[tokio::test]
async fn at_home_a_rabbit_without_its_line_is_ordered_through_its_control_port() {
    let (b, heard) = paired_at_home().await;
    // Noisette on her line; Garen on the home network only (a stand-in
    // answers its control port)
    let mut noisette = Rabbit::call(&b, NOISETTE).await;
    let t = Instant::now();
    noisette.hand_moved("7 8").await;
    loop {
        if heard.lock().unwrap().iter().any(|l| l == "ears 7 8") {
            break;
        }
        assert!(t.elapsed() < SOON, "Garen's control port heard {heard:?}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Garen is away. Someone calls in its name, without its key, and says
/// its ears were moved: an open line is anyone's, and moves no partner.
#[tokio::test]
async fn ears_said_on_an_open_line_move_no_partner() {
    let h = home().await;
    let (b, lea) = (&h.b, &h.lea);
    let a = lea
        .call(
            b,
            "POST",
            &format!("/api/rabbits/{GAREN}/partner"),
            json!({ "partner": NOISETTE }),
        )
        .await;
    assert_eq!(a.status, 204, "{}", a.text());
    let mut noisette = Rabbit::call(b, NOISETTE).await;
    let mut stranger = common::rabbit::Rabbit::call(b.addr, "/vl/line", GAREN, None, None)
        .await
        .unwrap();
    common::rabbit::until("the stranger's open line", || {
        b.app.line.hub.line(GAREN).is_some_and(|l| !l.keyed)
    })
    .await;
    stranger.send(Kind::Event, 0, b"ears 6 2", false).await;
    assert_eq!(noisette.order(Duration::from_millis(400)).await, None);
    // the rabbit itself, with its key, is followed
    drop(stranger);
    let mut garen = Rabbit::call(b, GAREN).await;
    garen.hand_moved("6 2").await;
    assert_eq!(noisette.order(SOON).await.as_deref(), Some("ears 6 2"));
}

#[tokio::test]
async fn a_partner_away_is_passed_over_not_queued() {
    let port = control_port();
    let b = burrow(|c| c.ctl_port = port.port).await;
    tokio::spawn(clapier::line::follow(b.app.clone()));
    let lea = set_up(&b, "Léa").await;
    let chez_lea = household(&b, &lea).await;
    // Noisette was never heard: owned, but away
    rabbit_calls(&b, GAREN).await;
    give(&b, GAREN, &chez_lea).await;
    give(&b, NOISETTE, &chez_lea).await;
    let a = lea
        .call(
            &b,
            "POST",
            &format!("/api/rabbits/{GAREN}/partner"),
            json!({ "partner": NOISETTE }),
        )
        .await;
    assert_eq!(a.status, 204, "{}", a.text());
    let mut garen = Rabbit::call(&b, GAREN).await;
    garen.hand_moved("5 5").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let view = lea.get(&b, "/api/partners").await.json();
    let g = view["rabbits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["mac"] == GAREN)
        .unwrap()
        .clone();
    assert_eq!(g["carried"], "away");
    assert_eq!(g["partner"]["awake"], false);
    // she comes back: nothing was kept for her
    let mut noisette = Rabbit::call(&b, NOISETTE).await;
    assert_eq!(noisette.order(Duration::from_millis(500)).await, None);
    assert!(port.heard.lock().unwrap().is_empty());
}

#[tokio::test]
async fn nobody_pairs_nor_drives_a_rabbit_not_theirs() {
    let h = home().await;
    let (b, lea, tom) = (&h.b, &h.lea, &h.tom);
    // Tom, with Léa's Garen: the wall's answer, whichever side he names
    for (mac, partner) in [(POMPON, GAREN), (GAREN, POMPON), (GAREN, NOISETTE)] {
        let a = tom
            .call(
                b,
                "POST",
                &format!("/api/rabbits/{mac}/partner"),
                json!({ "partner": partner }),
            )
            .await;
        assert_eq!(
            (a.status, a.code().as_str()),
            (404, "unknown_rabbit"),
            "Tom pairs {mac} with {partner}"
        );
    }
    // nor Léa, with Tom's Pompon
    let a = lea
        .call(
            b,
            "POST",
            &format!("/api/rabbits/{GAREN}/partner"),
            json!({ "partner": POMPON }),
        )
        .await;
    assert_eq!((a.status, a.code().as_str()), (404, "unknown_rabbit"));
    // Léa pairs her two; Tom cannot unpair them, nor see them
    let a = lea
        .call(
            b,
            "POST",
            &format!("/api/rabbits/{GAREN}/partner"),
            json!({ "partner": NOISETTE }),
        )
        .await;
    assert_eq!(a.status, 204);
    let a = tom
        .call(
            b,
            "DELETE",
            &format!("/api/rabbits/{GAREN}/partner"),
            json!({}),
        )
        .await;
    assert_eq!((a.status, a.code().as_str()), (404, "unknown_rabbit"));
    let view = tom.get(b, "/api/partners").await.text();
    assert!(!view.contains(GAREN) && !view.contains(NOISETTE), "{view}");
    // a member of Léa's household drives, but pairs nothing
    let zoe = invited(b, lea, "Zoé").await;
    let inv = lea
        .call(
            b,
            "POST",
            &format!("/api/households/{}/invitations", h.chez_lea),
            json!({}),
        )
        .await;
    let token = inv.json()["token"].as_str().unwrap().to_string();
    let a = zoe
        .call(b, "POST", "/api/join", json!({ "token": token }))
        .await;
    assert_eq!(a.status, 200, "{}", a.text());
    let a = zoe
        .call(
            b,
            "DELETE",
            &format!("/api/rabbits/{GAREN}/partner"),
            json!({}),
        )
        .await;
    assert_eq!((a.status, a.code().as_str()), (403, "owners_only"));
    // Pompon's ears, however moved, never reach Léa's rabbits
    let mut pompon = Rabbit::call(b, POMPON).await;
    let mut garen = Rabbit::call(b, GAREN).await;
    pompon.hand_moved("3 3").await;
    assert_eq!(garen.order(Duration::from_millis(400)).await, None);
    assert!(h.heard.lock().unwrap().is_empty());
    let _ = &h.chez_tom;
}

#[tokio::test]
async fn households_related_by_a_code_pair_a_rabbit_each_and_a_block_ends_it() {
    let h = home().await;
    let (b, lea, tom) = (&h.b, &h.lea, &h.tom);
    let mut garen = Rabbit::call(b, GAREN).await;
    let mut pompon = Rabbit::call(b, POMPON).await;

    // Léa makes a code; Tom cannot make one for Léa's household
    let a = tom
        .call(
            b,
            "POST",
            &format!("/api/households/{}/relations", h.chez_lea),
            json!({}),
        )
        .await;
    assert_eq!((a.status, a.code().as_str()), (404, "unknown_household"));
    let a = lea
        .call(
            b,
            "POST",
            &format!("/api/households/{}/relations", h.chez_lea),
            json!({}),
        )
        .await;
    assert_eq!(a.status, 200, "{}", a.text());
    let code = a.json()["code"].as_str().unwrap().to_string();
    let rel = a.json()["id"].as_str().unwrap().to_string();

    // before Tom says yes, nothing is shared: Léa sees an open invitation
    let view = lea.get(b, "/api/partners").await.json();
    assert_eq!(view["relations"][0]["open"], true);
    assert!(view["relations"][0]["other"].is_null());
    // and nothing can be offered on it
    let a = lea
        .call(
            b,
            "POST",
            &format!("/api/households/{}/relations/{rel}/offer", h.chez_lea),
            json!({ "mac": GAREN }),
        )
        .await;
    assert_eq!((a.status, a.code().as_str()), (404, "unknown_relation"));

    // Tom reads who invites him, then accepts for his household
    let a = tom
        .call(b, "POST", "/api/relations/peek", json!({ "code": code }))
        .await;
    assert_eq!(a.json()["household"], "La maisonnée de Léa", "{}", a.text());
    let a = tom
        .call(
            b,
            "POST",
            "/api/relations/accept",
            json!({ "code": code.to_lowercase(), "household": h.chez_tom }),
        )
        .await;
    assert_eq!(a.status, 200, "{}", a.text());
    // he cannot offer Léa's rabbit, nor offer from Léa's household
    let a = tom
        .call(
            b,
            "POST",
            &format!("/api/households/{}/relations/{rel}/offer", h.chez_tom),
            json!({ "mac": GAREN }),
        )
        .await;
    assert_eq!((a.status, a.code().as_str()), (404, "unknown_rabbit"));
    let a = tom
        .call(
            b,
            "POST",
            &format!("/api/households/{}/relations/{rel}/offer", h.chez_lea),
            json!({ "mac": POMPON }),
        )
        .await;
    assert_eq!((a.status, a.code().as_str()), (404, "unknown_household"));

    // each offers one: paired
    for (who, hh, mac, paired) in [
        (lea, &h.chez_lea, GAREN, false),
        (tom, &h.chez_tom, POMPON, true),
    ] {
        let a = who
            .call(
                b,
                "POST",
                &format!("/api/households/{hh}/relations/{rel}/offer"),
                json!({ "mac": mac }),
            )
            .await;
        assert_eq!(a.status, 200, "{}", a.text());
        assert_eq!(a.json()["paired"], paired);
    }
    // Tom sees Léa's household and her rabbit's name, never its MAC
    std::fs::create_dir_all(b.overlay().join("rabbits").join(GAREN)).unwrap();
    std::fs::write(
        b.overlay().join("rabbits").join(GAREN).join("name"),
        "Garen\n",
    )
    .unwrap();
    let view = tom.get(b, "/api/partners").await;
    assert!(!view.text().contains(GAREN), "{}", view.text());
    let p = view.json()["rabbits"][0]["partner"].clone();
    assert_eq!(
        (p["name"].as_str(), p["household"].as_str()),
        (Some("Garen"), Some("La maisonnée de Léa"))
    );

    // a hand on Garen: Pompon follows, across the households
    garen.hand_moved("4 12").await;
    assert_eq!(pompon.order(SOON).await.as_deref(), Some("ears 4 12"));

    // Tom ends it and blocks Léa's household: the pair is gone
    let a = tom
        .call(
            b,
            "POST",
            &format!("/api/households/{}/relations/{rel}/end", h.chez_tom),
            json!({ "block": true }),
        )
        .await;
    assert_eq!(a.status, 204, "{}", a.text());
    tokio::time::sleep(clapier::partners::GUARD.min(Duration::from_millis(10))).await;
    garen.hand_moved("8 8").await;
    assert_eq!(pompon.order(Duration::from_millis(400)).await, None);
    // Léa's next code: Tom is told he blocked her; his, taken by Léa: unknown
    let code = lea
        .call(
            b,
            "POST",
            &format!("/api/households/{}/relations", h.chez_lea),
            json!({}),
        )
        .await
        .json()["code"]
        .as_str()
        .unwrap()
        .to_string();
    let a = tom
        .call(
            b,
            "POST",
            "/api/relations/accept",
            json!({ "code": code, "household": h.chez_tom }),
        )
        .await;
    assert_eq!((a.status, a.code().as_str()), (409, "relation_blocked"));
    let code = tom
        .call(
            b,
            "POST",
            &format!("/api/households/{}/relations", h.chez_tom),
            json!({}),
        )
        .await
        .json()["code"]
        .as_str()
        .unwrap()
        .to_string();
    let a = lea
        .call(
            b,
            "POST",
            "/api/relations/accept",
            json!({ "code": code, "household": h.chez_lea }),
        )
        .await;
    assert_eq!(
        (a.status, a.code().as_str()),
        (404, "relation_invitation_unknown")
    );
    // Tom lifts the block
    let a = tom
        .call(
            b,
            "DELETE",
            &format!("/api/households/{}/blocks/{}", h.chez_tom, h.chez_lea),
            json!({}),
        )
        .await;
    assert_eq!(a.status, 204, "{}", a.text());
}

/// A WAV as the web app sends a voice: 16-bit PCM, mono, 32 kHz.
fn voice_wav(seconds: f32) -> Vec<u8> {
    let pcm: Vec<i16> = (0..(seconds * 32_000.0) as usize)
        .map(|i| ((i as f32 * 0.086).sin() * 6000.0) as i16)
        .collect();
    let data: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    let mut w = Vec::new();
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    for half in [1u16, 1] {
        w.extend_from_slice(&half.to_le_bytes());
    }
    w.extend_from_slice(&32_000u32.to_le_bytes());
    w.extend_from_slice(&64_000u32.to_le_bytes());
    for half in [2u16, 16] {
        w.extend_from_slice(&half.to_le_bytes());
    }
    w.extend_from_slice(b"data");
    w.extend_from_slice(&(data.len() as u32).to_le_bytes());
    w.extend_from_slice(&data);
    w
}

/// A stand-in LAME: answers `--version`, keeps the arguments it was
/// given, writes a few bytes that look like an MP3 frame. What is proven
/// here is the burrow's side; `messages::tests` checks a real LAME's
/// output where one is installed.
fn stand_in_lame(dir: &std::path::Path) -> std::path::PathBuf {
    let lame = dir.join("lame");
    let script = format!(
        "#!/bin/sh\n[ \"$1\" = --version ] && exit 0\necho \"$@\" > '{}'\n\
         for out; do :; done\nprintf '\\377\\373\\060\\304 a frame' > \"$out\"\n",
        dir.join("args").display()
    );
    std::fs::write(&lame, script).unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&lame, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    lame
}

#[tokio::test]
async fn without_lame_a_partner_gets_library_sounds_only() {
    let h = home().await;
    let (b, lea) = (&h.b, &h.lea);
    let a = lea
        .call(
            b,
            "POST",
            &format!("/api/rabbits/{GAREN}/partner"),
            json!({ "partner": NOISETTE }),
        )
        .await;
    assert_eq!(a.status, 204);
    assert_eq!(lea.get(b, "/api/partners").await.json()["voice"], false);
    let a = lea
        .put(b, &format!("/api/rabbits/{GAREN}/message"), &voice_wav(1.0))
        .await;
    assert_eq!((a.status, a.code().as_str()), (409, "no_encoder"));
}

#[tokio::test]
async fn a_voice_or_a_sound_reaches_the_partner_and_no_one_else() {
    let tools = tempfile::tempdir().unwrap();
    let h = home_with(Some(stand_in_lame(tools.path()))).await;
    let (b, lea, tom) = (&h.b, &h.lea, &h.tom);
    assert_eq!(lea.get(b, "/api/partners").await.json()["voice"], true);
    // not paired: nobody to send to
    let a = lea
        .put(b, &format!("/api/rabbits/{GAREN}/message"), &voice_wav(1.0))
        .await;
    assert_eq!((a.status, a.code().as_str()), (409, "no_partner"));
    let a = lea
        .call(
            b,
            "POST",
            &format!("/api/rabbits/{GAREN}/partner"),
            json!({ "partner": NOISETTE }),
        )
        .await;
    assert_eq!(a.status, 204);
    let mut noisette = Rabbit::call(b, NOISETTE).await;

    // Léa records a voice for Noisette, through Garen
    let (voice, to) = (voice_wav(1.5), format!("/api/rabbits/{GAREN}/message"));
    let (a, play) = tokio::join!(
        lea.put(b, &to, &voice),
        noisette.order(Duration::from_secs(5))
    );
    assert_eq!(a.status, 204, "{}", a.text());
    let play = play.expect("an order");
    // LAME was asked for the rabbit's MP3: mono, 32 kHz, CBR 48, no tag
    let args = std::fs::read_to_string(tools.path().join("args")).unwrap();
    assert!(
        args.starts_with("--quiet -t -m m --resample 32 --cbr -b 48 "),
        "{args}"
    );
    let path = play
        .strip_prefix("play ")
        .expect("a play order")
        .to_string();
    assert!(
        path.starts_with("/vl/msg/") && path.ends_with(".mp3"),
        "{path}"
    );
    // Noisette fetches it (at home, her MAC suffices): what LAME made
    let got = common::send(b.addr, "GET", &format!("{path}?m={NOISETTE}"), &[], b"").await;
    assert_eq!(got.status, 200);
    assert_eq!(got.body, b"\xff\xfb\x30\xc4 a frame");
    // LAME's files are gone, only the message stays
    let inbox = b.overlay().join("rabbits").join(NOISETTE).join("vl/msg");
    let names: Vec<String> = std::fs::read_dir(&inbox)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names.len(), 1, "{names:?}");
    // Garen, and anyone else, do not find it
    let other = common::send(b.addr, "GET", &format!("{path}?m={GAREN}"), &[], b"").await;
    assert_eq!(other.status, 404);

    // a sound of Léa's library
    let dir = b
        .overlay()
        .join("households")
        .join(&h.chez_lea)
        .join("vl/sound");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("coucou.mp3"), b"ID3 a sound").unwrap();
    let (a, play) = tokio::join!(
        lea.call(
            b,
            "POST",
            &to,
            json!({ "path": "/vl/sound/coucou.mp3", "household": h.chez_lea }),
        ),
        noisette.order(Duration::from_secs(5))
    );
    assert_eq!(a.status, 204, "{}", a.text());
    let play = play.expect("an order");
    assert!(play.starts_with("play /vl/msg/"));

    // the wall: Tom through Garen, Tom with Léa's sound through his Pompon
    let a = tom
        .put(b, &format!("/api/rabbits/{GAREN}/message"), &voice_wav(1.0))
        .await;
    assert_eq!((a.status, a.code().as_str()), (404, "unknown_rabbit"));
    let a = tom
        .call(
            b,
            "POST",
            &format!("/api/rabbits/{POMPON}/message"),
            json!({ "path": "/vl/sound/coucou.mp3", "household": h.chez_lea }),
        )
        .await;
    assert_eq!((a.status, a.code().as_str()), (404, "unknown_sound"));
    // a voice that is not what the web app sends: refused
    let a = lea
        .put(
            b,
            &format!("/api/rabbits/{GAREN}/message"),
            b"ID3 not a wav",
        )
        .await;
    assert_eq!((a.status, a.code().as_str()), (422, "message_shape"));
    assert!(noisette.order(Duration::from_millis(100)).await.is_none());
}

/// A second of a voice as the rabbit's codec records it: 16 blocks of
/// IMA ADPCM at 8 kHz.
fn head_voice() -> Vec<u8> {
    let tone: Vec<i16> = (0..16 * clapier::adpcm::SAMPLES)
        .map(|i| ((i as f64 * 440.0 * std::f64::consts::TAU / 8000.0).sin() * 9000.0) as i16)
        .collect();
    clapier::adpcm::encode(&tone)
}

/// Violet's gesture: the head held, a voice, let go. It goes up the
/// rabbit's keyed line and its partner plays it; the rabbit is told what
/// became of it, each time.
#[tokio::test]
async fn a_voice_from_the_rabbits_head_reaches_its_partner() {
    let tools = tempfile::tempdir().unwrap();
    let h = home_with(Some(stand_in_lame(tools.path()))).await;
    let (b, lea) = (&h.b, &h.lea);
    let voice = head_voice();
    assert_eq!(voice.len(), 4096);
    // not paired: its line comes up and a hold stays its reboot (nothing
    // said); a voice sent anyway has nobody to go to
    let mut garen = Rabbit::call_as(b, GAREN, "0.20.0").await;
    assert_eq!(garen.order(Duration::from_millis(300)).await, None);
    garen.speaks(&voice, voice.len()).await;
    assert_eq!(garen.order(SOON).await.as_deref(), Some("talk alone"));

    // paired: both are told a hold talks, Noisette at once, an older
    // garenne never
    let mut noisette = Rabbit::call_as(b, NOISETTE, "0.20.0").await;
    let a = lea
        .call(
            b,
            "POST",
            &format!("/api/rabbits/{GAREN}/partner"),
            json!({ "partner": NOISETTE }),
        )
        .await;
    assert_eq!(a.status, 204, "{}", a.text());
    assert_eq!(garen.order(SOON).await.as_deref(), Some("talk on"));
    assert_eq!(noisette.order(SOON).await.as_deref(), Some("talk on"));

    // the voice: Noisette is told to play it, then Garen that it went
    garen.speaks(&voice, voice.len()).await;
    let play = noisette
        .order(Duration::from_secs(5))
        .await
        .expect("an order");
    let path = play.strip_prefix("play ").expect("a play order");
    assert!(
        path.starts_with("/vl/msg/") && path.ends_with(".mp3"),
        "{path}"
    );
    assert_eq!(
        garen.order(Duration::from_secs(5)).await.as_deref(),
        Some("talk sent")
    );
    // LAME was given a WAV and asked for the rabbit's MP3
    let args = std::fs::read_to_string(tools.path().join("args")).unwrap();
    assert!(
        args.starts_with("--quiet -t -m m --resample 32 --cbr -b 48 "),
        "{args}"
    );
    let got = common::send(b.addr, "GET", &format!("{path}?m={NOISETTE}"), &[], b"").await;
    assert_eq!(
        (got.status, got.body.as_slice()),
        (200, &b"\xff\xfb\x30\xc4 a frame"[..])
    );
    assert!(
        common::audit(b)
            .await
            .iter()
            .any(|e| e.action == "message.sent" && e.rabbit.as_deref() == Some(GAREN))
    );

    // a voice that did not come whole is not played
    garen.speaks(&voice[..2048], voice.len()).await;
    assert_eq!(garen.order(SOON).await.as_deref(), Some("talk failed"));
    // nor one that is not the codec's blocks
    garen.speaks(&voice[..2047], 2047).await;
    assert_eq!(garen.order(SOON).await.as_deref(), Some("talk failed"));
    assert_eq!(noisette.order(Duration::from_millis(300)).await, None);

    // a line that comes up paired is told at once
    drop(noisette);
    common::rabbit::until("Noisette's line down", || !b.app.line.hub.is_up(NOISETTE)).await;
    let mut noisette = Rabbit::call_as(b, NOISETTE, "0.20.0").await;
    assert_eq!(noisette.order(SOON).await.as_deref(), Some("talk on"));

    // unpaired: a hold is their reboot again
    let a = lea
        .call(
            b,
            "DELETE",
            &format!("/api/rabbits/{GAREN}/partner"),
            json!({}),
        )
        .await;
    assert_eq!(a.status, 204, "{}", a.text());
    assert_eq!(garen.order(SOON).await.as_deref(), Some("talk off"));
    assert_eq!(noisette.order(SOON).await.as_deref(), Some("talk off"));
}

/// On an open line anyone speaks in a rabbit's name: a voice sent there
/// is nobody's, and goes nowhere.
#[tokio::test]
async fn a_voice_on_an_open_line_goes_nowhere() {
    use clapier_line::session::voice;
    let tools = tempfile::tempdir().unwrap();
    let h = home_with(Some(stand_in_lame(tools.path()))).await;
    let (b, lea) = (&h.b, &h.lea);
    let a = lea
        .call(
            b,
            "POST",
            &format!("/api/rabbits/{GAREN}/partner"),
            json!({ "partner": NOISETTE }),
        )
        .await;
    assert_eq!(a.status, 204);
    let mut noisette = Rabbit::call(b, NOISETTE).await;
    let mut stranger = common::rabbit::Rabbit::call(b.addr, "/vl/line", GAREN, None, None)
        .await
        .unwrap();
    let clip = head_voice();
    stranger
        .send(
            Kind::Voice,
            0,
            &[voice::BEGIN, voice::IMA_ADPCM, 0x1f, 0x40],
            false,
        )
        .await;
    for part in clip.chunks(1023) {
        stranger
            .send(Kind::Voice, 0, &[&[voice::DATA], part].concat(), false)
            .await;
    }
    let end = [&[voice::END][..], &(clip.len() as u32).to_be_bytes()].concat();
    stranger.send(Kind::Voice, 0, &end, false).await;
    assert_eq!(noisette.order(Duration::from_millis(500)).await, None);
    assert!(!tools.path().join("args").exists(), "LAME was never run");
}

/// Its partner away: the rabbit is told, and nothing is kept for later.
#[tokio::test]
async fn a_voice_for_a_partner_away_is_not_kept() {
    let tools = tempfile::tempdir().unwrap();
    let port = control_port();
    let lame = stand_in_lame(tools.path());
    let b = burrow(|c| {
        c.ctl_port = port.port;
        c.lame = Some(lame);
    })
    .await;
    tokio::spawn(clapier::line::follow(b.app.clone()));
    let lea = set_up(&b, "Léa").await;
    let chez_lea = household(&b, &lea).await;
    // Noisette was never heard: owned, but away
    rabbit_calls(&b, GAREN).await;
    give(&b, GAREN, &chez_lea).await;
    give(&b, NOISETTE, &chez_lea).await;
    let a = lea
        .call(
            &b,
            "POST",
            &format!("/api/rabbits/{GAREN}/partner"),
            json!({ "partner": NOISETTE }),
        )
        .await;
    assert_eq!(a.status, 204, "{}", a.text());
    let mut garen = Rabbit::call_as(&b, GAREN, "0.20.0").await;
    assert_eq!(garen.order(SOON).await.as_deref(), Some("talk on"));
    let voice = head_voice();
    garen.speaks(&voice, voice.len()).await;
    assert_eq!(garen.order(SOON).await.as_deref(), Some("talk away"));
    assert!(!tools.path().join("args").exists(), "LAME was never run");
    assert!(
        !b.overlay()
            .join("rabbits")
            .join(NOISETTE)
            .join("vl/msg")
            .exists()
    );
}
