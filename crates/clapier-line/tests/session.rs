//! The server's half of a line against a rabbit written here from the
//! protocol's reference, then against peers that are not rabbits at
//! all: wrong keys, forged and replayed frames, frames too long, noise,
//! silence, a flood of calls.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use clapier_line::auth::{Dir, Key, Session};
use clapier_line::frame::{self, FLAG_TAGGED, Frame, Header, Kind};
use clapier_line::{
    Admission, Call, Config, Event, Hub, Keyring, MemKeyring, OrderError, Pairing, session,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::sync::mpsc;

const MAC: &str = "0019db9c2815";
const MAC_BYTES: [u8; 6] = [0x00, 0x19, 0xdb, 0x9c, 0x28, 0x15];

fn peer(last: u8) -> SocketAddr {
    SocketAddr::from(([203, 0, 113, last], 40000))
}

fn call(key: Option<&Key>, nonce: [u8; 8]) -> Call {
    Call {
        mac: MAC.into(),
        mac_bytes: MAC_BYTES,
        version: "0.16.0".into(),
        nonce,
        key_id: key.map(Key::id),
    }
}

fn hub_with(config: Config) -> (Arc<Hub>, mpsc::Receiver<Event>, Arc<MemKeyring>) {
    let ring = Arc::new(MemKeyring::default());
    let (hub, events) = Hub::new(config, ring.clone());
    (hub, events, ring)
}

/// A rabbit, as garenne behaves, minus the hardware.
struct Rabbit {
    io: DuplexStream,
    buf: Vec<u8>,
    tx_seq: u16,
    rx_seq: u16,
    session: Option<Session>,
}

impl Rabbit {
    async fn send(&mut self, kind: Kind, refn: u16, body: &[u8], tagged: bool) {
        self.tx_seq += 1;
        self.send_raw(kind as u8, self.tx_seq, refn, body, tagged)
            .await;
    }

    async fn send_raw(&mut self, kind: u8, seq: u16, refn: u16, body: &[u8], tagged: bool) {
        let h = Header {
            kind,
            flags: if tagged { FLAG_TAGGED } else { 0 },
            len: body.len() as u16,
            seq,
            refn,
        };
        let tag = tagged.then(|| {
            self.session.as_ref().expect("a tag needs a key").tag(
                Dir::FromRabbit,
                &h.to_bytes(),
                body,
            )
        });
        let _ = self
            .io
            .write_all(&frame::encode(&h, body, tag.as_ref()))
            .await;
    }

    /// The next frame, None once the server hung up.
    async fn recv(&mut self) -> Option<Frame> {
        loop {
            if let Some((f, n)) = frame::split(&self.buf).expect("the server speaks well") {
                self.buf.drain(..n);
                assert_eq!(
                    f.header.seq,
                    self.rx_seq + 1,
                    "the server numbers its frames"
                );
                self.rx_seq = f.header.seq;
                if let Some(s) = &self.session {
                    let tag = f
                        .tag
                        .expect("everything from the server is tagged on a keyed line");
                    assert!(s.verify(Dir::FromServer, &f.header.to_bytes(), &f.body, &tag));
                }
                return Some(f);
            }
            let mut chunk = [0u8; 512];
            let n = self.io.read(&mut chunk).await.ok()?;
            if n == 0 {
                return None;
            }
            self.buf.extend_from_slice(&chunk[..n]);
        }
    }

    /// Reads the WELCOME, derives the session key when keyed.
    async fn welcome(&mut self, key: Option<&Key>, nr: [u8; 8]) -> u8 {
        let f = self.recv_untrusted().await.expect("a welcome");
        assert_eq!(f.header.kind, Kind::Welcome as u8);
        assert_eq!(f.body[0], 1, "version 1");
        let auth = f.body[1];
        let ns: [u8; 8] = f.body[4..12].try_into().unwrap();
        if auth == 1 {
            let s = key.expect("keyed").session(&MAC_BYTES, &nr, &ns);
            assert!(s.verify(
                Dir::FromServer,
                &f.header.to_bytes(),
                &f.body,
                &f.tag.unwrap()
            ));
            self.session = Some(s);
        }
        auth
    }

    /// The WELCOME is read before the rabbit holds the session key.
    async fn recv_untrusted(&mut self) -> Option<Frame> {
        let s = self.session.take();
        let f = self.recv().await;
        self.session = s;
        f
    }
}

fn open(hub: &Arc<Hub>, c: Call, from: SocketAddr) -> (Rabbit, tokio::task::JoinHandle<()>) {
    let adm: Admission = hub.admit(c, from).expect("admitted");
    let (ours, theirs) = tokio::io::duplex(4096);
    let task = tokio::spawn(session::serve(theirs, adm));
    let rabbit = Rabbit {
        io: ours,
        buf: Vec::new(),
        tx_seq: 0,
        rx_seq: 0,
        session: None,
    };
    (rabbit, task)
}

async fn next_event(events: &mut mpsc::Receiver<Event>) -> Event {
    tokio::time::timeout(Duration::from_secs(5), events.recv())
        .await
        .expect("an event in time")
        .expect("the hub lives")
}

#[tokio::test]
async fn first_contact_gives_a_key_and_the_next_call_proves_it() {
    let (hub, mut events, ring) = hub_with(Config::default());
    let (mut r, task) = open(&hub, call(None, [0x11; 8]), peer(1));
    assert_eq!(r.welcome(None, [0x11; 8]).await, 0, "an open line");
    r.send(Kind::Hello, 1, b"garenne 0.16.0", false).await;
    assert!(matches!(
        next_event(&mut events).await,
        Event::Up { keyed: false, .. }
    ));
    let key = r.recv().await.unwrap();
    assert_eq!(key.header.kind, Kind::Key as u8);
    let k = Key(key.body.clone().try_into().unwrap());
    assert!(
        ring.key(MAC).is_none(),
        "not kept before the rabbit keeps it"
    );
    r.send(
        Kind::Answer,
        key.header.seq,
        format!("ok key {}", k.id()).as_bytes(),
        false,
    )
    .await;
    assert_eq!(
        next_event(&mut events).await,
        Event::Keyed {
            mac: MAC.into(),
            key_id: k.id()
        }
    );
    let bye = r.recv().await.unwrap();
    assert_eq!(bye.header.kind, Kind::Bye as u8);
    assert_eq!(&bye.body[..2], &[0, 1], "call again in a second");
    task.await.unwrap();
    assert_eq!(ring.key(MAC), Some(k.clone()));

    // The next call is keyed, both ways.
    let (mut r, _task) = open(&hub, call(Some(&k), [0x33; 8]), peer(1));
    assert_eq!(r.welcome(Some(&k), [0x33; 8]).await, 1);
    r.send(Kind::Hello, 1, b"garenne 0.16.0", true).await;
    let order = {
        let hub = hub.clone();
        tokio::spawn(async move { hub.order(MAC, "ping", Duration::from_secs(5)).await })
    };
    let f = r.recv().await.unwrap();
    assert_eq!(f.header.kind, Kind::Order as u8);
    assert_eq!(f.body, b"ping");
    r.send(Kind::Answer, f.header.seq, b"ok garenne 0.16.0", false)
        .await;
    assert_eq!(order.await.unwrap(), Ok("ok garenne 0.16.0".into()));
}

#[tokio::test]
async fn pulses_and_events_come_up_pings_are_answered() {
    let (hub, mut events, _) = hub_with(Config {
        pairing: Pairing::Off,
        ..Config::default()
    });
    let (mut r, _task) = open(&hub, call(None, [1; 8]), peer(2));
    r.welcome(None, [1; 8]).await;
    r.send(Kind::Hello, 1, b"garenne 0.16.0", false).await;
    next_event(&mut events).await;
    r.send(
        Kind::Ping,
        0,
        b"garenne 0.16.0 up=3s link=4 mac=0019db9c2815",
        false,
    )
    .await;
    let pong = r.recv().await.unwrap();
    assert_eq!(pong.header.kind, Kind::Pong as u8);
    assert_eq!(pong.header.refn, 2);
    assert!(
        matches!(next_event(&mut events).await, Event::Pulse { line, .. } if line.starts_with("garenne 0.16.0 up=3s"))
    );
    r.send(Kind::Event, 0, b"button \x1b[2Jclick\r\n", false)
        .await;
    assert_eq!(
        next_event(&mut events).await,
        Event::Said {
            mac: MAC.into(),
            text: "button  [2Jclick".into()
        }
    );
}

/// A keyed rabbit's line, up, and its session; for the hostile tests.
async fn keyed_line(
    hub: &Arc<Hub>,
    ring: &MemKeyring,
    events: &mut mpsc::Receiver<Event>,
) -> (Rabbit, tokio::task::JoinHandle<()>, Key) {
    let k = ring.key(MAC).unwrap_or_else(|| {
        let k = Key::generate();
        ring.store(MAC, &k).unwrap();
        k
    });
    let (mut r, task) = open(hub, call(Some(&k), [7; 8]), peer(3));
    assert_eq!(r.welcome(Some(&k), [7; 8]).await, 1);
    r.send(Kind::Hello, 1, b"garenne 0.16.0", true).await;
    assert!(matches!(
        next_event(events).await,
        Event::Up { keyed: true, .. }
    ));
    (r, task, k)
}

async fn hung_up(r: &mut Rabbit, task: tokio::task::JoinHandle<()>) {
    // the session is dropped: what follows the fault is not ours to check
    r.session = None;
    while r.recv().await.is_some() {}
    tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .expect("the line ends")
        .unwrap();
}

#[tokio::test]
async fn a_keyed_line_refuses_what_it_cannot_verify() {
    let (hub, mut events, ring) = hub_with(Config::default());

    // An untagged HELLO on a keyed line: never up.
    let k = Key::generate();
    ring.store(MAC, &k).unwrap();
    let (mut r, task) = open(&hub, call(Some(&k), [9; 8]), peer(4));
    r.welcome(Some(&k), [9; 8]).await;
    r.send(Kind::Hello, 1, b"garenne 0.16.0", false).await;
    hung_up(&mut r, task).await;
    assert!(!hub.is_up(MAC));

    // A HELLO tagged under another key (a caller that knows the MAC,
    // not the key).
    let (mut r, task) = open(&hub, call(Some(&k), [9; 8]), peer(4));
    r.welcome(Some(&k), [9; 8]).await;
    r.session = Some(Key::generate().session(&MAC_BYTES, &[9; 8], &[0; 8]));
    r.send(Kind::Hello, 1, b"garenne 0.16.0", true).await;
    hung_up(&mut r, task).await;
    assert!(!hub.is_up(MAC));

    // Up, then a forged tag on an answer.
    let (mut r, task, _) = keyed_line(&hub, &ring, &mut events).await;
    let h = Header {
        kind: Kind::Event as u8,
        flags: FLAG_TAGGED,
        len: 3,
        seq: 2,
        refn: 0,
    };
    let mut bytes = frame::encode(&h, b"hi!", Some(&[0u8; 16]));
    bytes[0] = Kind::Event as u8;
    r.io.write_all(&bytes).await.unwrap();
    hung_up(&mut r, task).await;
    assert!(
        matches!(next_event(&mut events).await, Event::Down { why, .. } if why.contains("verify"))
    );

    // Up, then a frame replayed (its number again).
    let (mut r, task, _) = keyed_line(&hub, &ring, &mut events).await;
    r.send_raw(Kind::Event as u8, 2, 0, b"one", true).await;
    r.send_raw(Kind::Event as u8, 2, 0, b"one", true).await;
    assert!(matches!(next_event(&mut events).await, Event::Said { .. }));
    hung_up(&mut r, task).await;
    assert!(
        matches!(next_event(&mut events).await, Event::Down { why, .. } if why.contains("sequence"))
    );

    // Up, then a frame only the server sends.
    let (mut r, task, _) = keyed_line(&hub, &ring, &mut events).await;
    r.send(Kind::Order, 0, b"reboot", true).await;
    hung_up(&mut r, task).await;
    assert!(
        hub.counters
            .bad_frames
            .load(std::sync::atomic::Ordering::Relaxed)
            >= 3
    );
}

#[tokio::test]
async fn noise_and_giants_are_cut_short() {
    let (hub, _events, _) = hub_with(Config {
        pairing: Pairing::Off,
        ..Config::default()
    });
    // A header announcing 60 KB: refused on the header, nothing held.
    let (mut r, task) = open(&hub, call(None, [1; 8]), peer(5));
    r.welcome(None, [1; 8]).await;
    r.io.write_all(&[2, 0, 0xEA, 0x60, 0, 1, 0, 0])
        .await
        .unwrap();
    hung_up(&mut r, task).await;

    // A megabyte of noise in place of a HELLO.
    let (mut r, task) = open(&hub, call(None, [1; 8]), peer(5));
    r.welcome(None, [1; 8]).await;
    let noise = vec![0x41u8; 1 << 20];
    let _ = tokio::time::timeout(Duration::from_secs(5), r.io.write_all(&noise)).await;
    hung_up(&mut r, task).await;
    assert!(!hub.is_up(MAC));
}

#[tokio::test(start_paused = true)]
async fn silence_ends_a_line() {
    let (hub, mut events, _) = hub_with(Config {
        pairing: Pairing::Off,
        hello_timeout: Duration::from_secs(15),
        ..Config::default()
    });
    // No HELLO: gone after the hello timeout, never up.
    let (mut r, task) = open(&hub, call(None, [1; 8]), peer(6));
    r.welcome(None, [1; 8]).await;
    hung_up(&mut r, task).await;
    assert!(!hub.is_up(MAC));

    // Up, then silent: gone after two keepalives and the slack.
    let (mut r, task) = open(&hub, call(None, [1; 8]), peer(6));
    r.welcome(None, [1; 8]).await;
    r.send(Kind::Hello, 1, b"garenne 0.16.0", false).await;
    next_event(&mut events).await;
    let t0 = tokio::time::Instant::now();
    hung_up(&mut r, task).await;
    assert!(t0.elapsed() >= hub.config.silence());
    assert!(matches!(next_event(&mut events).await, Event::Down { why, .. } if why == "silent"));
}

#[tokio::test]
async fn orders_say_why_they_got_no_answer() {
    let (hub, mut events, _) = hub_with(Config {
        pairing: Pairing::Off,
        max_pending: 2,
        ..Config::default()
    });
    assert_eq!(
        hub.order(MAC, "ping", Duration::from_secs(1)).await,
        Err(OrderError::NoLine)
    );
    let (mut r, task) = open(&hub, call(None, [1; 8]), peer(7));
    r.welcome(None, [1; 8]).await;
    r.send(Kind::Hello, 1, b"garenne 0.16.0", false).await;
    next_event(&mut events).await;

    // Unanswered: a timeout, and the line goes on.
    assert_eq!(
        hub.order(MAC, "ping", Duration::from_millis(200)).await,
        Err(OrderError::Timeout)
    );
    let first = r.recv().await.unwrap();
    assert_eq!(first.body, b"ping");
    // Two in flight fill the line; a third is refused at once.
    let a = {
        let h = hub.clone();
        tokio::spawn(async move { h.order(MAC, "heap", Duration::from_secs(5)).await })
    };
    let b = {
        let h = hub.clone();
        tokio::spawn(async move { h.order(MAC, "conf", Duration::from_secs(5)).await })
    };
    let fa = r.recv().await.unwrap();
    let fb = r.recv().await.unwrap();
    // the timed-out first order's place is freed as the next ones come
    let c = hub.order(MAC, "lapin", Duration::from_secs(1)).await;
    assert_eq!(c, Err(OrderError::Busy));
    // answered out of order, each reaches its asker
    r.send(Kind::Answer, fb.header.seq, b"conf ssid=x", false)
        .await;
    r.send(Kind::Answer, fa.header.seq, b"ok heap 5% live", false)
        .await;
    assert_eq!(a.await.unwrap(), Ok("ok heap 5% live".into()));
    assert_eq!(b.await.unwrap(), Ok("conf ssid=x".into()));
    // the line closes with an order in flight: Gone
    let d = {
        let h = hub.clone();
        tokio::spawn(async move { h.order(MAC, "dance", Duration::from_secs(5)).await })
    };
    let _ = r.recv().await.unwrap();
    drop(r);
    assert_eq!(d.await.unwrap(), Err(OrderError::Gone));
    task.await.unwrap();
}

#[tokio::test]
async fn a_newer_line_takes_over_and_the_old_one_ends() {
    let (hub, mut events, ring) = hub_with(Config::default());
    let (mut old, old_task, _) = keyed_line(&hub, &ring, &mut events).await;
    let (mut new, _new_task, _) = keyed_line(&hub, &ring, &mut events).await;
    hung_up(&mut old, old_task).await;
    assert!(
        hub.is_up(MAC),
        "the old line's end does not take the new one down"
    );
    let order = {
        let h = hub.clone();
        tokio::spawn(async move { h.order(MAC, "ping", Duration::from_secs(5)).await })
    };
    let f = new.recv().await.unwrap();
    new.send(Kind::Answer, f.header.seq, b"ok", false).await;
    assert_eq!(order.await.unwrap(), Ok("ok".into()));
}

#[tokio::test]
async fn admission_keeps_strangers_and_floods_out() {
    let (hub, _events, ring) = hub_with(Config {
        calls_burst: 8,
        calls_every: Duration::from_secs(60),
        max_per_address: 3,
        max_lines: 4,
        max_open_lines: Some(4),
        ..Config::default()
    });
    // The server holds a key. A call without it: an open line, the key
    // offered (first contact, at home). With another key, or one the
    // server lost: an open line where the rabbit takes only a claim.
    let k = Key::generate();
    ring.store(MAC, &k).unwrap();
    let a = hub.admit(call(None, [0; 8]), peer(10)).unwrap();
    assert!(
        matches!(&a.mode, clapier_line::hub::Mode::Open { offer: Some(o), stale: false } if *o == k)
    );
    drop(a);
    let a = hub
        .admit(call(Some(&Key::generate()), [0; 8]), peer(11))
        .unwrap();
    assert!(matches!(
        a.mode,
        clapier_line::hub::Mode::Open {
            offer: None,
            stale: true
        }
    ));
    drop(a);
    ring.forget(MAC).unwrap();
    let a = hub.admit(call(Some(&k), [0; 8]), peer(12)).unwrap();
    assert!(matches!(
        a.mode,
        clapier_line::hub::Mode::Open {
            offer: None,
            stale: true
        }
    ));
    drop(a);

    // Three lines from one address, the fourth refused with a pause.
    let held: Vec<Admission> = (0..3)
        .map(|_| hub.admit(call(None, [0; 8]), peer(20)).unwrap())
        .collect();
    let r = hub.admit(call(None, [0; 8]), peer(20)).err().unwrap();
    assert_eq!(r.status(), 429);
    assert!(r.retry_after().is_some_and(|s| s >= 60));
    // The burst spent (5 calls), the address waits.
    let r = hub.admit(call(None, [0; 8]), peer(20)).err().unwrap();
    assert_eq!(r.status(), 429);
    // The server full (4 lines in all): 503, whoever calls.
    let fourth = hub.admit(call(None, [0; 8]), peer(21)).unwrap();
    let r = hub.admit(call(None, [0; 8]), peer(22)).err().unwrap();
    assert_eq!(r.status(), 503);
    // Places come back as admissions end.
    drop(fourth);
    drop(held);
    assert!(hub.admit(call(None, [0; 8]), peer(22)).is_ok());
}

/// The caps by trust: open lines (anyone's, in anyone's name) a small
/// share from one address and in all; keyed lines as many from one
/// address as the server holds; and a keyed line, its key proved, takes
/// the place of an open one when the server is full.
#[tokio::test]
async fn open_lines_get_a_share_keyed_lines_the_rest_and_make_room() {
    let (hub, mut events, ring) = hub_with(Config {
        pairing: Pairing::Claim,
        calls_burst: 1000,
        max_per_address: 2,
        max_lines: 6,
        max_open_lines: Some(3),
        ..Config::default()
    });
    let mac = |i: u8| format!("0019db0000{i:02x}");
    let call_as = |i: u8, key: Option<&Key>| Call {
        mac: mac(i),
        mac_bytes: [0, 0x19, 0xdb, 0, 0, i],
        version: "0.18.0".into(),
        nonce: [i; 8],
        key_id: key.map(Key::id),
    };
    // Open: two from one address, then 429; three in all, then 503.
    let o1 = hub.admit(call_as(1, None), peer(40)).unwrap();
    let o2 = hub.admit(call_as(2, None), peer(40)).unwrap();
    assert_eq!(
        hub.admit(call_as(3, None), peer(40))
            .err()
            .unwrap()
            .status(),
        429
    );
    let o3 = hub.admit(call_as(3, None), peer(41)).unwrap();
    assert_eq!(
        hub.admit(call_as(4, None), peer(42))
            .err()
            .unwrap()
            .status(),
        503
    );
    // Keyed: from one address past the open cap, up to the ceiling.
    let keys: Vec<Key> = (10..16).map(|_| Key::generate()).collect();
    for (i, k) in keys.iter().enumerate() {
        ring.store(&mac(10 + i as u8), k).unwrap();
    }
    let k1 = hub.admit(call_as(10, Some(&keys[0])), peer(50)).unwrap();
    let k2 = hub.admit(call_as(11, Some(&keys[1])), peer(50)).unwrap();
    let k3 = hub.admit(call_as(12, Some(&keys[2])), peer(50)).unwrap();
    assert!(matches!(k3.mode, clapier_line::hub::Mode::Keyed(_)));
    // Six admitted: full. Open calls wait; a keyed one is still let in
    // while open lines are held, to take one's place once proved.
    assert_eq!(
        hub.admit(call_as(5, None), peer(43))
            .err()
            .unwrap()
            .status(),
        503
    );
    drop((o1, o2));
    let (mut opened, _task) = open(&hub, call_as(1, None), peer(40));
    opened.welcome(None, [1; 8]).await;
    opened.send(Kind::Hello, 1, b"garenne 0.18.0", false).await;
    loop {
        if let Event::Up { mac: m, .. } = next_event(&mut events).await {
            assert_eq!(m, mac(1));
            break;
        }
    }
    let o2 = hub.admit(call_as(2, None), peer(40)).unwrap();
    // full again (k1 k2 k3, o3, the open line of 1, o2): a keyed call
    let call = call_as(13, Some(&keys[3]));
    let (mut keyed, _task) = open(&hub, call, peer(50));
    let w = keyed.recv_untrusted().await.expect("a welcome");
    assert_eq!(w.body[1], 1, "keyed");
    let ns: [u8; 8] = w.body[4..12].try_into().unwrap();
    keyed.session = Some(keys[3].session(&[0, 0x19, 0xdb, 0, 0, 13], &[13; 8], &ns));
    keyed.send(Kind::Hello, 1, b"garenne 0.18.0", true).await;
    // the open line of 1 is asked to make room, and does
    let bye = opened.recv().await.expect("a bye");
    assert_eq!(bye.header.kind, Kind::Bye as u8);
    assert!(String::from_utf8_lossy(&bye.body).contains("room for a keyed line"));
    let mut down = false;
    let mut up = false;
    while !(down && up) {
        match next_event(&mut events).await {
            Event::Down { mac: m, why } if m == mac(1) => {
                assert!(why.contains("keyed"), "{why}");
                down = true;
            }
            Event::Up {
                mac: m,
                keyed: true,
                ..
            } if m == mac(13) => up = true,
            _ => {}
        }
    }
    assert!(hub.line(&mac(13)).is_some_and(|l| l.keyed));
    assert!(hub.line(&mac(1)).is_none());
    drop((k1, k2, k3, o2, o3));
}

#[tokio::test]
async fn a_full_event_queue_drops_and_never_blocks_a_line() {
    let (hub, mut events, _) = hub_with(Config {
        pairing: Pairing::Off,
        // what one line may say is bounded too (below): not here
        open_burst: 10_000,
        open_per_s: 10_000,
        ..Config::default()
    });
    let (mut r, _task) = open(&hub, call(None, [1; 8]), peer(30));
    r.welcome(None, [1; 8]).await;
    r.send(Kind::Hello, 1, b"garenne 0.16.0", false).await;
    // nobody reads the events: 5000 of them, then the line still answers
    for _ in 0..5000 {
        r.send(Kind::Event, 0, b"ear 0", false).await;
    }
    r.send(Kind::Ping, 0, b"", false).await;
    let pong = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let f = r.recv().await.unwrap();
            if f.header.kind == Kind::Pong as u8 {
                return f;
            }
        }
    })
    .await
    .expect("a pong");
    assert_eq!(pong.header.kind, Kind::Pong as u8);
    assert!(
        hub.counters
            .events_dropped
            .load(std::sync::atomic::Ordering::Relaxed)
            > 0
    );
    drop(events.try_recv());
}

#[tokio::test]
async fn an_open_call_cannot_push_a_keyed_line_aside() {
    let (hub, mut events, ring) = hub_with(Config {
        pairing: Pairing::Claim,
        ..Config::default()
    });
    let (mut keyed, _task, _) = keyed_line(&hub, &ring, &mut events).await;
    // someone calls in its name, without its key
    let (mut stranger, task) = open(&hub, call(None, [5; 8]), peer(40));
    stranger.welcome(None, [5; 8]).await;
    stranger
        .send(Kind::Hello, 1, b"garenne 0.16.0", false)
        .await;
    let bye = stranger.recv().await.unwrap();
    assert_eq!(bye.header.kind, Kind::Bye as u8);
    hung_up(&mut stranger, task).await;
    assert!(hub.line(MAC).unwrap().keyed, "the keyed line still holds");
    keyed.send(Kind::Ping, 0, b"", false).await;
    assert_eq!(keyed.recv().await.unwrap().header.kind, Kind::Pong as u8);
}

#[tokio::test]
async fn a_claim_hands_its_key_over_the_line_that_proved_it() {
    let (hub, mut events, ring) = hub_with(Config {
        pairing: Pairing::Claim,
        ..Config::default()
    });
    let (mut r, _task) = open(&hub, call(None, [1; 8]), peer(41));
    assert_eq!(r.welcome(None, [1; 8]).await, 0);
    r.send(Kind::Hello, 1, b"garenne 0.16.0", false).await;
    next_event(&mut events).await;
    let k = Key::generate();
    ring.store(MAC, &k).unwrap();
    hub.give_key(MAC, k.clone()).unwrap();
    let f = r.recv().await.unwrap();
    assert_eq!(f.header.kind, Kind::Key as u8);
    assert_eq!(f.body, k.0);
    r.send(
        Kind::Answer,
        f.header.seq,
        format!("ok key {}", k.id()).as_bytes(),
        false,
    )
    .await;
    assert!(matches!(next_event(&mut events).await, Event::Keyed { .. }));
    assert_eq!(r.recv().await.unwrap().header.kind, Kind::Bye as u8);
}

/// One IPv6 host picks any address of its /64: the admission counts the
/// /64, so the per-address cap and the call rate hold for it as for one
/// IPv4 address.
#[tokio::test]
async fn one_ipv6_network_counts_as_one_address() {
    let (hub, _events, _) = hub_with(Config {
        calls_burst: 8,
        calls_every: Duration::from_secs(60),
        max_per_address: 3,
        ..Config::default()
    });
    let v6 = |s: &str| SocketAddr::new(s.parse().unwrap(), 40000);
    let held: Vec<Admission> = ["2001:db8:1:2::1", "2001:db8:1:2::2", "2001:db8:1:2:a::3"]
        .iter()
        .map(|ip| hub.admit(call(None, [0; 8]), v6(ip)).unwrap())
        .collect();
    let r = hub
        .admit(call(None, [0; 8]), v6("2001:db8:1:2:ffff::9"))
        .err()
        .unwrap();
    assert_eq!(r.status(), 429);
    // the next /64 is someone else
    assert!(hub.admit(call(None, [0; 8]), v6("2001:db8:1:3::1")).is_ok());
    // its places come back as its lines end
    drop(held);
    assert!(hub.admit(call(None, [0; 8]), v6("2001:db8:1:2::7")).is_ok());
}

#[tokio::test]
async fn an_open_line_that_says_too_much_is_closed() {
    let (hub, _events, _) = hub_with(Config {
        pairing: Pairing::Off,
        ..Config::default()
    });
    let (mut r, task) = open(&hub, call(None, [1; 8]), peer(40));
    r.welcome(None, [1; 8]).await;
    r.send(Kind::Hello, 1, b"garenne 0.16.0", false).await;
    for _ in 0..200 {
        r.send(Kind::Event, 0, b"log x", false).await;
    }
    let bye = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match r.recv().await {
                Some(f) if f.header.kind == Kind::Bye as u8 => return Some(f),
                Some(_) => {}
                None => return None,
            }
        }
    })
    .await
    .expect("closed in time")
    .expect("a BYE");
    assert_eq!(u16::from_be_bytes([bye.body[0], bye.body[1]]), 600);
    task.await.unwrap();
    assert!(!hub.is_up(MAC));
}

#[tokio::test]
async fn orders_and_keys_bound_to_a_line_never_reach_the_next() {
    let (hub, mut events, _) = hub_with(Config {
        pairing: Pairing::Claim,
        ..Config::default()
    });
    let (mut first, _t1) = open(&hub, call(None, [1; 8]), peer(50));
    first.welcome(None, [1; 8]).await;
    first.send(Kind::Hello, 1, b"garenne 0.16.0", false).await;
    let Event::Up {
        id: first_id,
        replaced,
        ..
    } = next_event(&mut events).await
    else {
        panic!("up")
    };
    assert!(replaced.is_none());
    assert_eq!(hub.line(MAC).unwrap().id, first_id);
    // another caller in the same name takes the line over
    let (mut second, _t2) = open(&hub, call(None, [2; 8]), peer(51));
    second.welcome(None, [2; 8]).await;
    second.send(Kind::Hello, 1, b"garenne 0.16.0", false).await;
    let Event::Up { id, replaced, .. } = next_event(&mut events).await else {
        panic!("up")
    };
    assert_ne!(id, first_id, "a new line, a new id");
    assert_eq!(
        replaced.map(|l| l.id),
        Some(first_id),
        "it says whom it replaced"
    );
    // what was meant for the first line goes nowhere
    assert_eq!(
        hub.give_key_on(MAC, first_id, Key::generate()),
        Err(OrderError::NoLine)
    );
    assert_eq!(
        hub.order_on(MAC, first_id, "claim 00", Duration::from_secs(1))
            .await,
        Err(OrderError::NoLine)
    );
    let nothing = tokio::time::timeout(Duration::from_millis(300), second.recv()).await;
    assert!(nothing.is_err(), "the second line got nothing");
    // and the order bound to the second goes there
    let order = tokio::spawn({
        let hub = hub.clone();
        async move { hub.order_on(MAC, id, "ping", Duration::from_secs(3)).await }
    });
    let f = second.recv().await.unwrap();
    assert_eq!(f.body, b"ping");
    second
        .send(Kind::Answer, f.header.seq, b"pong", false)
        .await;
    assert_eq!(order.await.unwrap().as_deref(), Ok("pong"));
}
