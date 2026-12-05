//! Stand-in rabbits for a running clapier, to see ear pairing end to end
//! without the real ones (docs/partners.md):
//!
//! ```console
//! $ cargo run -p clapier --example two_rabbits -- 127.0.0.1:8080 0019db000001 0019db000003
//! ```
//!
//! Each calls home as garenne does (at home, first contact hands an owned
//! rabbit its key; it calls again keyed), pulses every two seconds, says
//! its status when asked, answers every order `ok` and prints it. Then,
//! one line on standard input per gesture:
//!
//! - `1 5 3`: a hand left rabbit 1's ears at 5 and 3 (it says `ears 5 3`);
//! - `2 echo`: rabbit 2 says back the pose it was last ordered to (what a
//!   garenne without the echo guard would do: the burrow must ignore it).
//!
//! The rabbits must be owned already (claimed, or a folder under
//! `overlay/rabbits/` before the first account is made).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use clapier_line::auth::{Dir, Key, Session};
use clapier_line::frame::{self, FLAG_TAGGED, Frame, Header, Kind};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::mpsc;

fn mac_bytes(mac: &str) -> [u8; 6] {
    std::array::from_fn(|i| u8::from_str_radix(&mac[i * 2..i * 2 + 2], 16).expect("a MAC"))
}

struct Line {
    rx: OwnedReadHalf,
    tx: Arc<tokio::sync::Mutex<(OwnedWriteHalf, u16)>>,
    buf: Vec<u8>,
    session: Option<Session>,
}

async fn send(
    tx: &tokio::sync::Mutex<(OwnedWriteHalf, u16)>,
    session: Option<&Session>,
    kind: Kind,
    refn: u16,
    body: &[u8],
) -> std::io::Result<()> {
    let mut w = tx.lock().await;
    w.1 += 1;
    let h = Header {
        kind: kind as u8,
        flags: if session.is_some() { FLAG_TAGGED } else { 0 },
        len: body.len() as u16,
        seq: w.1,
        refn,
    };
    let tag = session.map(|s| s.tag(Dir::FromRabbit, &h.to_bytes(), body));
    w.0.write_all(&frame::encode(&h, body, tag.as_ref())).await
}

impl Line {
    async fn call(addr: &str, mac: &str, key: Option<&Key>) -> std::io::Result<Line> {
        let mut nr = [0u8; 8];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut nr).expect("random");
        let mut sock = TcpStream::connect(addr).await?;
        let request = format!(
            "GET /vl/line?m={mac}&v=0.17.0&n={}&k={} HTTP/1.1\r\nHost: {addr}\r\n\
             User-Agent: garenne/0.17.0\r\nConnection: Upgrade\r\nUpgrade: clapier/1\r\n\r\n",
            clapier_line::auth::hex(&nr),
            key.map(Key::id).unwrap_or_else(|| "0".into())
        );
        sock.write_all(request.as_bytes()).await?;
        let mut buf = Vec::new();
        let head_end = loop {
            let mut chunk = [0u8; 512];
            let n = sock.read(&mut chunk).await?;
            if n == 0 {
                return Err(std::io::Error::other(
                    String::from_utf8_lossy(&buf).into_owned(),
                ));
            }
            buf.extend_from_slice(&chunk[..n]);
            if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break i + 4;
            }
        };
        if !buf.starts_with(b"HTTP/1.1 101") {
            return Err(std::io::Error::other(
                String::from_utf8_lossy(&buf[..head_end]).into_owned(),
            ));
        }
        buf.drain(..head_end);
        let (rx, tx) = sock.into_split();
        let mut line = Line {
            rx,
            tx: Arc::new(tokio::sync::Mutex::new((tx, 0))),
            buf,
            session: None,
        };
        let welcome = line
            .recv()
            .await
            .ok_or_else(|| std::io::Error::other("no welcome"))?;
        if welcome.body.get(1) == Some(&1) {
            let ns: [u8; 8] = welcome.body[4..12].try_into().expect("a nonce");
            line.session = key.map(|k| k.session(&mac_bytes(mac), &nr, &ns));
        }
        send(
            &line.tx,
            line.session.as_ref(),
            Kind::Hello,
            1,
            b"garenne 0.17.0",
        )
        .await?;
        Ok(line)
    }

    async fn recv(&mut self) -> Option<Frame> {
        loop {
            if let Ok(Some((f, n))) = frame::split(&self.buf) {
                self.buf.drain(..n);
                return Some(f);
            }
            let mut chunk = [0u8; 2048];
            let n = self.rx.read(&mut chunk).await.ok()?;
            if n == 0 {
                return None;
            }
            self.buf.extend_from_slice(&chunk[..n]);
        }
    }
}

/// One rabbit, its line held for ever; `said` carries what it is to say.
async fn rabbit(n: usize, addr: String, mac: String, mut said: mpsc::Receiver<String>) {
    let ears = Arc::new(Mutex::new((0u8, 0u8)));
    let started = Instant::now();
    let mut key: Option<Key> = None;
    loop {
        let mut line = match Line::call(&addr, &mac, key.as_ref()).await {
            Ok(l) => l,
            Err(e) => {
                eprintln!("rabbit {n} ({mac}): call refused: {e}; again in 3 s");
                tokio::time::sleep(Duration::from_secs(3)).await;
                continue;
            }
        };
        println!(
            "rabbit {n} ({mac}): line up, {}",
            if line.session.is_some() {
                "keyed"
            } else {
                "open"
            }
        );
        let tx = line.tx.clone();
        let pulse = {
            let (tx, mac) = (tx.clone(), mac.clone());
            tokio::spawn(async move {
                loop {
                    let body = format!(
                        "garenne 0.17.0 up={}s link=4 mac={mac}",
                        started.elapsed().as_secs()
                    );
                    if send(&tx, None, Kind::Ping, 0, body.as_bytes())
                        .await
                        .is_err()
                    {
                        break;
                    }
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
            })
        };
        loop {
            tokio::select! {
                f = line.recv() => {
                    let Some(f) = f else { break };
                    match Kind::from_u8(f.header.kind) {
                        Some(Kind::Key) => {
                            let k = Key(f.body.as_slice().try_into().expect("32 bytes"));
                            println!("rabbit {n}: handed its key {}", k.id());
                            let _ = send(&tx, None, Kind::Answer, f.header.seq, format!("ok key {}", k.id()).as_bytes()).await;
                            key = Some(k);
                        }
                        Some(Kind::Order) => {
                            let verb = String::from_utf8_lossy(&f.body).into_owned();
                            let reply = if verb == "status" {
                                let (a, b) = *ears.lock().expect("ears");
                                format!("garenne=0.17.0\r\nrssi=-50\r\nears={a},{b}\r\naudio=idle\r\n")
                            } else {
                                if let Some(pose) = verb.strip_prefix("ears ") {
                                    let mut it = pose.split(' ');
                                    let mut e = ears.lock().expect("ears");
                                    if let Some(a) = it.next().and_then(|a| a.parse().ok()) { e.0 = a; }
                                    if let Some(b) = it.next().and_then(|b| b.parse().ok()) { e.1 = b; }
                                }
                                println!("rabbit {n}: ordered `{verb}`");
                                "ok".to_string()
                            };
                            let _ = send(&tx, None, Kind::Answer, f.header.seq, reply.as_bytes()).await;
                        }
                        Some(Kind::Ping) => {
                            let _ = send(&tx, None, Kind::Pong, f.header.seq, b"").await;
                        }
                        Some(Kind::Bye) => {
                            println!("rabbit {n}: bye ({})", String::from_utf8_lossy(f.body.get(2..).unwrap_or_default()));
                            break;
                        }
                        _ => {}
                    }
                }
                what = said.recv() => {
                    let Some(what) = what else { return };
                    let text = if what == "echo" {
                        let (a, b) = *ears.lock().expect("ears");
                        format!("ears {a} {b}")
                    } else {
                        let mut it = what.split(' ');
                        let (a, b) = (it.next().unwrap_or("0"), it.next().unwrap_or("0"));
                        if let (Ok(a), Ok(b)) = (a.parse(), b.parse()) {
                            *ears.lock().expect("ears") = (a, b);
                        }
                        format!("ears {a} {b}")
                    };
                    println!("rabbit {n}: says `{text}`");
                    let _ = send(&tx, None, Kind::Event, 0, text.as_bytes()).await;
                }
            }
        }
        pulse.abort();
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [addr, macs @ ..] = args.as_slice() else {
        eprintln!("two_rabbits ADDR MAC [MAC...]");
        std::process::exit(2);
    };
    let mut tells = Vec::new();
    for (i, mac) in macs.iter().enumerate() {
        let (tx, rx) = mpsc::channel(8);
        tells.push(tx);
        tokio::spawn(rabbit(
            i + 1,
            addr.clone(),
            mac.to_lowercase().replace(':', ""),
            rx,
        ));
    }
    // standard input, read on a thread of its own
    let (typed, mut lines) = mpsc::channel::<String>(8);
    std::thread::spawn(move || {
        for l in std::io::stdin().lines().map_while(Result::ok) {
            if typed.blocking_send(l).is_err() {
                break;
            }
        }
    });
    while let Some(l) = lines.recv().await {
        let mut it = l.splitn(2, ' ');
        let (Some(n), Some(rest)) = (it.next().and_then(|n| n.parse::<usize>().ok()), it.next())
        else {
            eprintln!("`N A B` (a hand moves rabbit N's ears) or `N echo`");
            continue;
        };
        match tells.get(n.wrapping_sub(1)) {
            Some(t) => {
                let _ = t.send(rest.trim().to_string()).await;
            }
            None => eprintln!("no rabbit {n}"),
        }
    }
    // stdin closed: keep the lines up until interrupted
    std::future::pending::<()>().await;
}
