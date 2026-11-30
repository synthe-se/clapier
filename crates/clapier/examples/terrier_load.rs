//! What a thousand lines cost the server: this clapier, in process,
//! and N rabbits written from the protocol's reference, each calling
//! with its own key, pinging, and answering orders. Prints the
//! resident memory before and after, and how long orders take to come
//! back through all the lines at once.
//!
//!     ulimit -n 8192; cargo run --release -p clapier --example terrier_load -- 1000

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use clapier::AppState;
use clapier_terrier::auth::{Dir, Key, Session, hex};
use clapier_terrier::frame::{self, FLAG_TAGGED, Header, Kind};
use clapier_terrier::{Config, Pairing};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

fn rss_kb() -> u64 {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .expect("ps");
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .unwrap_or(0)
}

fn mac_of(i: u32) -> (String, [u8; 6]) {
    let b = [0x00, 0x19, 0xdb, (i >> 16) as u8, (i >> 8) as u8, i as u8];
    (hex(&b), b)
}

/// One rabbit: calls keyed, says HELLO, then answers every order and
/// pings every `ping` until the end.
async fn rabbit(addr: SocketAddr, i: u32, key: Key, ping: Duration) {
    let (mac, mac_b) = mac_of(i);
    let nr = [i as u8; 8];
    let mut s = TcpStream::connect(addr).await.expect("connect");
    let req = format!(
        "GET /vl/terrier?m={mac}&v=0.16.0&n={}&k={} HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: terrier/1\r\n\r\n",
        hex(&nr),
        key.id()
    );
    s.write_all(req.as_bytes()).await.unwrap();
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    let head = loop {
        let n = s.read(&mut chunk).await.unwrap();
        assert!(n > 0, "refused: {}", String::from_utf8_lossy(&buf));
        buf.extend_from_slice(&chunk[..n]);
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p + 4;
        }
    };
    buf.drain(..head);
    let mut session: Option<Session> = None;
    let mut seq = 0u16;
    let mut next_ping = tokio::time::Instant::now() + ping;
    loop {
        while let Some((f, n)) = frame::split(&buf).unwrap() {
            buf.drain(..n);
            let reply: Option<(Kind, u16, Vec<u8>, bool)> = match Kind::from_u8(f.header.kind) {
                Some(Kind::Welcome) => {
                    let ns: [u8; 8] = f.body[4..12].try_into().unwrap();
                    session = Some(key.session(&mac_b, &nr, &ns));
                    Some((Kind::Hello, 1, b"garenne 0.16.0".to_vec(), true))
                }
                Some(Kind::Order) => Some((Kind::Answer, f.header.seq, b"ok".to_vec(), false)),
                _ => None,
            };
            if let Some((kind, refn, body, tagged)) = reply {
                seq += 1;
                let h = Header {
                    kind: kind as u8,
                    flags: if tagged { FLAG_TAGGED } else { 0 },
                    len: body.len() as u16,
                    seq,
                    refn,
                };
                let tag = tagged.then(|| {
                    session
                        .as_ref()
                        .unwrap()
                        .tag(Dir::FromRabbit, &h.to_bytes(), &body)
                });
                s.write_all(&frame::encode(&h, &body, tag.as_ref()))
                    .await
                    .unwrap();
            }
        }
        tokio::select! {
            n = s.read(&mut chunk) => {
                let n = n.unwrap_or(0);
                if n == 0 { return; }
                buf.extend_from_slice(&chunk[..n]);
            }
            _ = tokio::time::sleep_until(next_ping) => {
                next_ping += ping;
                seq += 1;
                let body = format!("garenne 0.16.0 up=1s link=4 mac={mac}");
                let h = Header { kind: Kind::Ping as u8, flags: 0, len: body.len() as u16, seq, refn: 0 };
                s.write_all(&frame::encode(&h, body.as_bytes(), None)).await.unwrap();
            }
        }
    }
}

#[tokio::main]
async fn main() {
    let n: u32 = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(1000);
    let app = AppState::start(clapier::Config {
        lines: Config {
            pairing: Pairing::Claim,
            // one address calls for all of them here
            max_per_address: n as usize + 10,
            calls_burst: n + 10,
            ..Config::default()
        },
        ..clapier::Config::default()
    })
    .await
    .unwrap();
    // every rabbit claimed: each has its key, as a hosted burrow's do
    let keys: Vec<Key> = {
        let mut d = app.store.write().await.unwrap();
        let owner = d.create_account("load").await.unwrap();
        let home = d.create_household("load", &owner).await.unwrap();
        let mut keys = Vec::new();
        for i in 0..n {
            let o = d.claim(&mac_of(i).0, &home, Some(&owner)).await.unwrap();
            keys.push(Key::from_hex(&o.key.secret).expect("a key"));
        }
        d.commit().await.unwrap();
        keys
    };
    tokio::spawn(clapier::terrier::follow(app.clone()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = clapier::router(app.clone());
    tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    let before = rss_kb();
    let t = Instant::now();
    for (i, k) in keys.into_iter().enumerate() {
        tokio::spawn(rabbit(addr, i as u32, k, Duration::from_secs(5)));
    }
    while app.terrier.hub.lines().len() < n as usize {
        assert!(
            t.elapsed() < Duration::from_secs(60),
            "{} lines up",
            app.terrier.hub.lines().len()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let up = t.elapsed();
    tokio::time::sleep(Duration::from_secs(6)).await; // a round of pings
    let after = rss_kb();
    // An order to every rabbit at once, through the one door.
    let t = Instant::now();
    let mut answers = tokio::task::JoinSet::new();
    for i in 0..n {
        let app = app.clone();
        answers.spawn(async move {
            let started = Instant::now();
            let r = app
                .terrier
                .hub
                .order(&mac_of(i).0, "ping", Duration::from_secs(8))
                .await;
            (r.is_ok(), started.elapsed())
        });
    }
    let mut lat: Vec<Duration> = Vec::new();
    let mut ok = 0;
    while let Some(Ok((good, d))) = answers.join_next().await {
        ok += good as u32;
        lat.push(d);
    }
    lat.sort();
    let all = t.elapsed();
    println!(
        "{n} keyed lines up in {:.2} s; resident memory {} KB before, {} KB with them: {:.1} KB a line (client half included)",
        up.as_secs_f64(),
        before,
        after,
        (after.saturating_sub(before)) as f64 / n as f64
    );
    println!(
        "{ok}/{n} orders answered at once in {:.0} ms; latency p50 {:?} p99 {:?} max {:?}",
        all.as_secs_f64() * 1000.0,
        lat[lat.len() / 2],
        lat[lat.len() * 99 / 100],
        lat[lat.len() - 1]
    );
}
