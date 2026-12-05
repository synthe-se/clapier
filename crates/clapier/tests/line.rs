//! A rabbit calls home, against the real server on a real socket: the
//! upgrade as garenne writes it, its key given and kept, the next call
//! keyed, and the web app's API reaching the rabbit over its line with
//! no address to aim at. Then callers that are not rabbits.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use clapier::AppState;
use clapier_line::auth::{Dir, Key, Session};
use clapier_line::frame::{self, FLAG_TAGGED, Frame, Header, Kind};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const MAC: &str = "0019db9c2815";
const MAC_BYTES: [u8; 6] = [0x00, 0x19, 0xdb, 0x9c, 0x28, 0x15];

async fn serve(overlay: std::path::PathBuf) -> (Arc<AppState>, SocketAddr) {
    let app = AppState::new(None, Some(overlay), None, None).await;
    tokio::spawn(clapier::line::follow(app.clone()));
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
    /// The call, byte for byte as garenne/line.mtl writes it; the
    /// HTTP answer's head; the rabbit then holds the line.
    async fn call(addr: SocketAddr, key: Option<&Key>, nr: [u8; 8]) -> Result<Rabbit, String> {
        Rabbit::call_saying(addr, key, nr, b"garenne 0.16.0").await
    }

    /// The same, its HELLO saying `hello`.
    async fn call_saying(
        addr: SocketAddr,
        key: Option<&Key>,
        nr: [u8; 8],
        hello: &[u8],
    ) -> Result<Rabbit, String> {
        let mut sock = TcpStream::connect(addr).await.unwrap();
        let request = format!(
            "GET /vl/line?m={MAC}&v=0.16.0&n={}&k={} HTTP/1.1\r\nHost: clapier.example.org\r\n\
             User-Agent: garenne/0.16.0\r\nConnection: Upgrade\r\nUpgrade: clapier/1\r\n\r\n",
            clapier_line::auth::hex(&nr),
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
        r.send(Kind::Hello, 1, hello, keyed).await;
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

async fn claim(app: &AppState) {
    let mut d = app.store.write().await.unwrap();
    let lea = d.create_account("lea").await.unwrap();
    let home = d.create_household("lea", &lea).await.unwrap();
    d.claim(MAC, &home, Some(&lea)).await.unwrap();
    d.commit().await.unwrap();
}

fn stored_key(app: &AppState) -> Key {
    app.store
        .rabbit_key(MAC)
        .and_then(|k| Key::from_hex(&k.secret))
        .unwrap()
}

async fn until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..100 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("{what}");
}

#[tokio::test]
async fn a_rabbit_claimed_gets_its_key_over_its_line_and_proves_it() {
    let overlay = tempfile::tempdir().unwrap();
    let (app, addr) = serve(overlay.path().to_path_buf()).await;

    // Nobody's: an open line, and no key (keys are the claims').
    let mut r = Rabbit::call(addr, None, [0x11; 8]).await.unwrap();
    r.send(Kind::Ping, 0, b"", false).await;
    assert_eq!(r.recv().await.unwrap().header.kind, Kind::Pong as u8);
    until("the line up", || app.line.hub.is_up(MAC)).await;

    // Claimed: its key, over the line that is up.
    claim(&app).await;
    let k = stored_key(&app);
    let id = app.line.hub.line(MAC).unwrap().id;
    assert!(clapier::line::hand_key_on(&app, MAC, id));
    let key = r.recv().await.unwrap();
    assert_eq!(key.header.kind, Kind::Key as u8);
    assert_eq!(key.body, k.0);
    r.send(
        Kind::Answer,
        key.header.seq,
        format!("ok key {}", k.id()).as_bytes(),
        false,
    )
    .await;
    assert_eq!(r.recv().await.unwrap().header.kind, Kind::Bye as u8);

    // The next call is keyed; orders go down it tagged.
    let mut r = Rabbit::call(addr, Some(&k), [0x22; 8]).await.unwrap();
    until("the keyed line", || {
        app.line.hub.line(MAC).is_some_and(|l| l.keyed)
    })
    .await;
    let rabbit = tokio::spawn(async move {
        let order = r.recv().await.unwrap();
        assert_eq!(order.header.kind, Kind::Order as u8);
        assert!(order.tag.is_some(), "an order is tagged on a keyed line");
        assert_eq!(order.body, b"color 7c5cff");
        r.send(Kind::Answer, order.header.seq, b"ok", false).await;
        r
    });
    assert_eq!(
        clapier::order(&app, MAC, "color 7c5cff")
            .await
            .ok()
            .as_deref(),
        Some("ok")
    );
    let mut r = rabbit.await.unwrap();

    // Someone calls in its name without the key: refused the line.
    let mut stranger = Rabbit::call(addr, None, [0x33; 8]).await.unwrap();
    assert_eq!(stranger.recv().await.unwrap().header.kind, Kind::Bye as u8);
    assert!(app.line.hub.line(MAC).unwrap().keyed);

    // Its fetches carry the ticket its key gives it; nothing else passes.
    let uri = |t: &str| format!("/vl/sound/x.mp3?m={MAC}&t={t}").parse().unwrap();
    assert!(clapier::line::ticket_ok(&app, MAC, &uri(&k.ticket())));
    assert!(!clapier::line::ticket_ok(
        &app,
        MAC,
        &uri(&Key::generate().ticket())
    ));
    assert!(!clapier::line::ticket_ok(
        &app,
        MAC,
        &"/vl/x?m=0019db9c2815".parse().unwrap()
    ));

    // Let go: told over its keyed line to forget the key first.
    let rabbit = tokio::spawn(async move {
        let order = r.recv().await.unwrap();
        assert_eq!(order.body, b"unpair");
        r.send(Kind::Answer, order.header.seq, b"ok unpaired", false)
            .await;
    });
    clapier::line::before_release(&app, MAC).await;
    rabbit.await.unwrap();
}

#[tokio::test]
async fn a_rabbit_with_a_key_this_clapier_lost_takes_only_a_claim() {
    let overlay = tempfile::tempdir().unwrap();
    let (app, addr) = serve(overlay.path().to_path_buf()).await;
    claim(&app).await;
    // It holds another key (claimed elsewhere, or before a release).
    let mut r = Rabbit::call(addr, Some(&Key::generate()), [1; 8])
        .await
        .unwrap();
    until("the open line", || app.line.hub.is_up(MAC)).await;
    let line = app.line.hub.line(MAC).unwrap();
    assert!(!line.keyed);
    // anything but a claim's lights is refused before the line
    assert!(clapier::order(&app, MAC, "color 7c5cff").await.is_err());
    let rabbit = tokio::spawn(async move {
        let order = r.recv().await.unwrap();
        assert_eq!(order.body, b"led 1 ff0000");
        r.send(Kind::Answer, order.header.seq, b"ok led", false)
            .await;
    });
    assert_eq!(
        clapier::order(&app, MAC, "led 1 ff0000")
            .await
            .ok()
            .as_deref(),
        Some("ok led")
    );
    rabbit.await.unwrap();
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
        raw("GET /vl/line?m=0019db9c2815&v=1&n=1111111111111111&k=0 HTTP/1.0\r\n\r\n").await;
    assert!(
        plain.starts_with("HTTP/1.0 400") || plain.starts_with("HTTP/1.1 400"),
        "{plain}"
    );
    let ws = raw("GET /vl/line?m=0019db9c2815&v=1&n=1111111111111111&k=0 HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\r\n").await;
    assert!(ws.contains(" 400 "), "{ws}");
    let path = raw("GET /vl/line?m=..%2f..%2fetc&v=1&n=1111111111111111&k=0 HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: clapier/1\r\n\r\n").await;
    assert!(path.contains(" 400 "), "{path}");
    assert!(
        !overlay.path().join("rabbits").exists(),
        "nothing written for a refused call"
    );

    // A caller with a key this clapier does not know: an open line,
    // never a keyed one, and nothing held in its name.
    let foreign = Key::generate();
    let stranger = Rabbit::call(addr, Some(&foreign), [1; 8]).await.unwrap();
    assert!(app.line.hub.line(MAC).is_none_or(|l| !l.keyed));
    drop(stranger);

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
    let _ = app;
}

#[tokio::test]
async fn a_rabbit_let_go_while_away_forgets_its_key_at_its_next_call() {
    let overlay = tempfile::tempdir().unwrap();
    let (app, addr) = serve(overlay.path().to_path_buf()).await;
    claim(&app).await;
    let k = stored_key(&app);
    // let go with no line up: its key is kept aside, the rabbit is
    // nobody's at once
    clapier::line::before_release(&app, MAC).await;
    let mut d = app.store.write().await.unwrap();
    assert!(d.release(MAC).await.unwrap().is_some());
    d.commit().await.unwrap();
    assert!(app.store.rabbit_key(MAC).is_none());
    // it calls with the old key: a keyed line, and at once `unpair`
    let mut r = Rabbit::call(addr, Some(&k), [9; 8]).await.unwrap();
    let order = r.recv().await.unwrap();
    assert_eq!(order.header.kind, Kind::Order as u8);
    assert!(order.tag.is_some());
    assert_eq!(order.body, b"unpair");
    r.send(Kind::Answer, order.header.seq, b"ok unpaired", false)
        .await;
    until("forgotten", || app.line.forgetting.get(MAC).is_none()).await;
    // and its next call is an open one: nobody's
    drop(r);
    let r = Rabbit::call(addr, None, [10; 8]).await.unwrap();
    until("open", || app.line.hub.line(MAC).is_some_and(|l| !l.keyed)).await;
    drop(r);
}

/// A garenne on lapin 0.2 tags every frame and says so in its HELLO:
/// an untagged frame then ends its line. An older one is held to its HELLO.
#[tokio::test]
async fn a_rabbit_that_tags_every_frame_is_held_to_it() {
    let overlay = tempfile::tempdir().unwrap();
    let (app, addr) = serve(overlay.path().to_path_buf()).await;
    claim(&app).await;
    let k = stored_key(&app);

    let mut r = Rabbit::call_saying(addr, Some(&k), [0x44; 8], b"garenne 0.18.0 tag=all")
        .await
        .unwrap();
    until("the keyed line", || {
        app.line.hub.line(MAC).is_some_and(|l| l.keyed)
    })
    .await;
    r.send(Kind::Event, 0, b"button click", true).await;
    r.send(Kind::Ping, 0, b"", true).await;
    assert_eq!(r.recv().await.unwrap().header.kind, Kind::Pong as u8);
    assert!(app.line.hub.line(MAC).is_some(), "tagged frames keep it");
    r.send(Kind::Event, 0, b"button click", false).await;
    until("the line ended", || app.line.hub.line(MAC).is_none()).await;

    // a garenne of before: its HELLO tagged, the rest may ride untagged
    let mut r = Rabbit::call(addr, Some(&k), [0x55; 8]).await.unwrap();
    until("the keyed line again", || {
        app.line.hub.line(MAC).is_some_and(|l| l.keyed)
    })
    .await;
    r.send(Kind::Ping, 0, b"", false).await;
    assert_eq!(r.recv().await.unwrap().header.kind, Kind::Pong as u8);
    assert!(app.line.hub.line(MAC).is_some());
}

#[tokio::test]
async fn trust_carries_the_pin_and_the_program_key() {
    let app = AppState::new(None, None, None, None).await;
    let trust = clapier::line::trust(&app);
    assert_eq!(trust.line_pin.len(), 64);
    assert_eq!(trust.bytecode_key.len(), 130);
}

/// A client that pins the server's raw public key, as a rabbit will.
#[derive(Debug)]
struct Pin(String, Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for Pin {
    fn verify_server_cert(
        &self,
        end_entity: &rustls::pki_types::CertificateDer<'_>,
        _: &[rustls::pki_types::CertificateDer<'_>],
        _: &rustls::pki_types::ServerName<'_>,
        _: &[u8],
        _: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        let seen = clapier_line::auth::hex(
            ring::digest::digest(&ring::digest::SHA256, end_entity.as_ref()).as_ref(),
        );
        if seen == self.0 {
            Ok(rustls::client::danger::ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General("not the pinned key".into()))
        }
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &rustls::pki_types::CertificateDer<'_>,
        _: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("TLS 1.3 only".into()))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature_with_raw_key(
            message,
            &rustls::pki_types::SubjectPublicKeyInfoDer::from(cert.as_ref()),
            dss,
            &self.1.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.1.signature_verification_algorithms.supported_schemes()
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

async fn tls_call(addr: SocketAddr, pin: String) -> Result<String, String> {
    let provider = Arc::new(clapier::line_tls::crypto());
    let config = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pin(pin, provider)))
        .with_no_client_auth();
    let tcp = TcpStream::connect(addr).await.unwrap();
    let mut tls = tokio_rustls::TlsConnector::from(Arc::new(config))
        .connect(
            rustls::pki_types::ServerName::try_from("clapier").unwrap(),
            tcp,
        )
        .await
        .map_err(|e| e.to_string())?;
    tls.write_all(
        format!(
            "GET /vl/line?m={MAC}&v=0.17.0&n=1111111111111111&k=0 HTTP/1.1\r\nHost: x\r\n\
             Connection: Upgrade\r\nUpgrade: clapier/1\r\n\r\n"
        )
        .as_bytes(),
    )
    .await
    .unwrap();
    let mut buf = vec![0u8; 512];
    let n = tls.read(&mut buf).await.map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&buf[..n]).into_owned())
}

#[tokio::test]
async fn the_line_over_tls_is_reached_by_its_pin_and_by_nothing_else() {
    let overlay = tempfile::tempdir().unwrap();
    let app = AppState::new(None, Some(overlay.path().to_path_buf()), None, None).await;
    tokio::spawn(clapier::line::follow(app.clone()));
    let config = clapier::line_tls::server_config(&app.line.keys.line).unwrap();
    let listener = clapier::line_tls::TlsListener::bind("127.0.0.1:0".parse().unwrap(), config)
        .await
        .unwrap();
    let addr = axum::serve::Listener::local_addr(&listener).unwrap();
    tokio::spawn(clapier::line_tls::serve(
        listener,
        clapier::router(app.clone()),
    ));

    let head = tls_call(addr, app.line.keys.line.pin()).await.unwrap();
    assert!(head.starts_with("HTTP/1.1 101"), "{head}");
    let wrong = tls_call(addr, "00".repeat(32)).await;
    assert!(
        wrong.is_err(),
        "a rabbit pinning another key does not talk to this one"
    );
}
