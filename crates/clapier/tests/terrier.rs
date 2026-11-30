//! A rabbit calls home, against the real server on a real socket: the
//! upgrade as garenne writes it, its key given and kept, the next call
//! keyed, and the web app's API reaching the rabbit over its line with
//! no address to aim at. Then callers that are not rabbits.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use clapier::AppState;
use clapier_terrier::auth::{Dir, Key, Session};
use clapier_terrier::frame::{self, FLAG_TAGGED, Frame, Header, Kind};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const MAC: &str = "0019db9c2815";
const MAC_BYTES: [u8; 6] = [0x00, 0x19, 0xdb, 0x9c, 0x28, 0x15];

async fn serve(overlay: std::path::PathBuf) -> (Arc<AppState>, SocketAddr) {
    let app = AppState::new(None, Some(overlay), None, None);
    tokio::spawn(clapier::terrier::follow(app.clone()));
    let router = clapier::router(app.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    (app, addr)
}

struct Rabbit {
    sock: TcpStream,
    buf: Vec<u8>,
    tx_seq: u16,
    session: Option<Session>,
}

impl Rabbit {
    /// The call, byte for byte as garenne/terrier.mtl writes it; the
    /// HTTP answer's head; the rabbit then holds the line.
    async fn call(addr: SocketAddr, key: Option<&Key>, nr: [u8; 8]) -> Result<Rabbit, String> {
        let mut sock = TcpStream::connect(addr).await.unwrap();
        let request = format!(
            "GET /vl/terrier?m={MAC}&v=0.16.0&n={}&k={} HTTP/1.1\r\nHost: clapier.example.org\r\n\
             User-Agent: garenne/0.16.0\r\nConnection: Upgrade\r\nUpgrade: terrier/1\r\n\r\n",
            clapier_terrier::auth::hex(&nr),
            key.map(Key::id).unwrap_or_else(|| "0".into())
        );
        sock.write_all(request.as_bytes()).await.unwrap();
        let mut buf = Vec::new();
        let head_end = loop {
            let mut chunk = [0u8; 512];
            let n = sock.read(&mut chunk).await.unwrap();
            if n == 0 {
                return Err(String::from_utf8_lossy(&buf).into_owned());
            }
            buf.extend_from_slice(&chunk[..n]);
            if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break i + 4;
            }
        };
        let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
        if !head.starts_with("HTTP/1.1 101") {
            return Err(head);
        }
        buf.drain(..head_end);
        let mut r = Rabbit {
            sock,
            buf,
            tx_seq: 0,
            session: None,
        };
        let welcome = r.recv().await.expect("a welcome");
        assert_eq!(welcome.header.kind, Kind::Welcome as u8);
        if welcome.body[1] == 1 {
            let ns: [u8; 8] = welcome.body[4..12].try_into().unwrap();
            let s = key.unwrap().session(&MAC_BYTES, &nr, &ns);
            assert!(s.verify(
                Dir::FromServer,
                &welcome.header.to_bytes(),
                &welcome.body,
                &welcome.tag.unwrap()
            ));
            r.session = Some(s);
        }
        let keyed = r.session.is_some();
        r.send(Kind::Hello, 1, b"garenne 0.16.0", keyed).await;
        Ok(r)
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
        let tag = tagged.then(|| {
            self.session
                .as_ref()
                .unwrap()
                .tag(Dir::FromRabbit, &h.to_bytes(), body)
        });
        self.sock
            .write_all(&frame::encode(&h, body, tag.as_ref()))
            .await
            .unwrap();
    }

    async fn recv(&mut self) -> Option<Frame> {
        loop {
            if let Some((f, n)) = frame::split(&self.buf).unwrap() {
                self.buf.drain(..n);
                if let (Some(s), Some(tag)) = (&self.session, &f.tag) {
                    assert!(s.verify(Dir::FromServer, &f.header.to_bytes(), &f.body, tag));
                }
                return Some(f);
            }
            let mut chunk = [0u8; 512];
            let n = self.sock.read(&mut chunk).await.ok()?;
            if n == 0 {
                return None;
            }
            self.buf.extend_from_slice(&chunk[..n]);
        }
    }
}

/// A JSON POST to the API, its body back.
async fn post(addr: SocketAddr, path: &str, json: &str) -> (u16, String) {
    let mut sock = TcpStream::connect(addr).await.unwrap();
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{json}",
        json.len()
    );
    sock.write_all(req.as_bytes()).await.unwrap();
    let mut out = Vec::new();
    sock.read_to_end(&mut out).await.unwrap();
    let text = String::from_utf8_lossy(&out).into_owned();
    let status = text[9..12].parse().unwrap();
    let body = text
        .split_once("\r\n\r\n")
        .map(|(_, b)| b.to_string())
        .unwrap_or_default();
    (status, body)
}

async fn get(addr: SocketAddr, path: &str) -> String {
    let mut sock = TcpStream::connect(addr).await.unwrap();
    sock.write_all(format!("GET {path} HTTP/1.0\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut out = Vec::new();
    sock.read_to_end(&mut out).await.unwrap();
    String::from_utf8_lossy(&out).into_owned()
}

#[tokio::test]
async fn a_rabbit_calls_home_and_the_web_app_reaches_it() {
    let overlay = tempfile::tempdir().unwrap();
    let (app, addr) = serve(overlay.path().to_path_buf()).await;

    // First contact: an open line, a key handed over, kept on both sides.
    let mut r = Rabbit::call(addr, None, [0x11; 8]).await.unwrap();
    let key = r.recv().await.unwrap();
    assert_eq!(key.header.kind, Kind::Key as u8);
    let k = Key(key.body.clone().try_into().unwrap());
    r.send(
        Kind::Answer,
        key.header.seq,
        format!("ok key {}", k.id()).as_bytes(),
        false,
    )
    .await;
    let bye = r.recv().await.unwrap();
    assert_eq!(bye.header.kind, Kind::Bye as u8);
    let kept =
        std::fs::read_to_string(overlay.path().join(format!("rabbits/{MAC}/terrier.key"))).unwrap();
    assert_eq!(kept.trim(), k.to_hex());

    // The next call is keyed; its pulse names it in the fleet.
    let mut r = Rabbit::call(addr, Some(&k), [0x22; 8]).await.unwrap();
    r.send(
        Kind::Ping,
        0,
        format!("garenne 0.16.0 up=4s link=4 mac={MAC}").as_bytes(),
        false,
    )
    .await;
    assert_eq!(r.recv().await.unwrap().header.kind, Kind::Pong as u8);
    for _ in 0..50 {
        if app.terrier.hub.is_up(MAC) && app.fleet.snapshot().iter().any(|f| f.pulse.is_some()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // The web app asks; the order goes down the line, tagged; the answer comes back.
    let rabbit = tokio::spawn(async move {
        let order = r.recv().await.unwrap();
        assert_eq!(order.header.kind, Kind::Order as u8);
        assert!(order.tag.is_some(), "an order is tagged on a keyed line");
        assert_eq!(order.body, b"color 7c5cff");
        r.send(Kind::Answer, order.header.seq, b"ok", false).await;
        r
    });
    let (status, body) = post(
        addr,
        "/api/ctl",
        &format!(r#"{{"ip":"203.0.113.50","mac":"{MAC}","cmd":"color 7c5cff"}}"#),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert!(body.contains(r#""reply":"ok""#), "{body}");
    let mut r = rabbit.await.unwrap();

    // The status the web app reads says the line is up, and keyed.
    let status = get(addr, "/api/status").await;
    assert!(status.contains(r#""keyed":true"#), "{status}");

    // A verb the gate refuses never reaches the line.
    let (status, _) = post(
        addr,
        "/api/ctl",
        &format!(r#"{{"ip":"x","mac":"{MAC}","cmd":"log 0"}}"#),
    )
    .await;
    assert_eq!(status, 400);
    r.send(Kind::Ping, 0, b"", false).await;
    assert_eq!(r.recv().await.unwrap().header.kind, Kind::Pong as u8);
}

#[tokio::test]
async fn callers_that_are_not_rabbits_get_a_status_and_nothing_else() {
    let overlay = tempfile::tempdir().unwrap();
    let (app, addr) = serve(overlay.path().to_path_buf()).await;
    let raw = |req: &'static str| async move {
        let mut sock = TcpStream::connect(addr).await.unwrap();
        sock.write_all(req.as_bytes()).await.unwrap();
        let mut out = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(5), sock.read_to_end(&mut out)).await;
        String::from_utf8_lossy(&out).into_owned()
    };
    // Not an upgrade, a stranger's protocol, a MAC aimed at the filesystem.
    let plain =
        raw("GET /vl/terrier?m=0019db9c2815&v=1&n=1111111111111111&k=0 HTTP/1.0\r\n\r\n").await;
    assert!(
        plain.starts_with("HTTP/1.0 400") || plain.starts_with("HTTP/1.1 400"),
        "{plain}"
    );
    let ws = raw("GET /vl/terrier?m=0019db9c2815&v=1&n=1111111111111111&k=0 HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n").await;
    assert!(ws.contains(" 400 "), "{ws}");
    let path = raw("GET /vl/terrier?m=..%2f..%2fetc&v=1&n=1111111111111111&k=0 HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: terrier/1\r\n\r\n").await;
    assert!(path.contains(" 400 "), "{path}");
    assert!(
        !overlay.path().join("rabbits").exists(),
        "nothing written for a refused call"
    );

    // A rabbit holding a key this clapier does not know: 403.
    let foreign = Key::generate();
    let err = Rabbit::call(addr, Some(&foreign), [1; 8])
        .await
        .err()
        .unwrap();
    assert!(err.starts_with("HTTP/1.1 403"), "{err}");

    // A flood from one address: refused with a pause, and nothing held.
    let mut refused = 0;
    for _ in 0..40 {
        if let Err(head) = Rabbit::call(addr, Some(&foreign), [1; 8]).await
            && head.starts_with("HTTP/1.1 429")
        {
            assert!(head.to_ascii_lowercase().contains("retry-after:"), "{head}");
            refused += 1;
        }
    }
    assert!(refused > 0, "the flood was let in");
    assert!(app.terrier.hub.lines().is_empty());
}
