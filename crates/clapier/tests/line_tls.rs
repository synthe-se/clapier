//! The line's TLS port against a client set up as lapin 0.2's
//! (nabgcc's docs/lapin-natives.md, "The protocol the server must
//! speak"): TLS 1.3 only, `TLS_AES_128_GCM_SHA256`, secp256r1,
//! `ecdsa_secp256r1_sha256` alone, the server's raw public key (RFC 7250)
//! checked against a pin. Then what the port must not give: the web
//! app, time to a caller that stalls, room to one that floods.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clapier::AppState;
use clapier::conns::Limits;
use clapier_line::frame::{self, Frame, Header, Kind};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;

const MAC: &str = "0019db9c2815";

/// lapin's check: the first certificate entry is the server key's
/// SubjectPublicKeyInfo, and its SHA-256 is the pin. Nothing else is read.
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

    /// lapin offers this one alone.
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        vec![rustls::SignatureScheme::ECDSA_NISTP256_SHA256]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

fn lapin_config(pin: String) -> Arc<rustls::ClientConfig> {
    use rustls::crypto::ring as p;
    let mut provider = p::default_provider();
    provider.cipher_suites = vec![p::cipher_suite::TLS13_AES_128_GCM_SHA256];
    provider.kx_groups = vec![p::kx_group::SECP256R1];
    let provider = Arc::new(provider);
    let mut config = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pin(pin, provider)))
        .with_no_client_auth();
    // no tickets asked for (lapin sends no psk_key_exchange_modes)
    config.resumption = rustls::client::Resumption::disabled();
    Arc::new(config)
}

async fn tls_connect(addr: SocketAddr, pin: String) -> Result<TlsStream<TcpStream>, String> {
    let tcp = TcpStream::connect(addr).await.unwrap();
    tokio_rustls::TlsConnector::from(lapin_config(pin))
        .connect(
            rustls::pki_types::ServerName::try_from("clapier.example.org").unwrap(),
            tcp,
        )
        .await
        .map_err(|e| e.to_string())
}

/// clapier with its TLS port under `limits`, serving rabbits only.
async fn tls_port(limits: Limits) -> (Arc<AppState>, SocketAddr, tempfile::TempDir) {
    let overlay = tempfile::tempdir().unwrap();
    let app = AppState::new(None, Some(overlay.path().to_path_buf()), None, None).await;
    tokio::spawn(clapier::line::follow(app.clone()));
    let config = clapier::line_tls::server_config(&app.line.keys.line).unwrap();
    let listener = clapier::line_tls::TlsListener::bind("127.0.0.1:0".parse().unwrap(), config)
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(clapier::line_tls::serve_with(
        listener,
        clapier::rabbit_router(app.clone()),
        limits,
    ));
    (app, addr, overlay)
}

fn call_request() -> String {
    call_by("/vl/line")
}

fn call_by(path: &str) -> String {
    format!(
        "GET {path}?m={MAC}&v=0.19.0&n=1111111111111111&k=0 HTTP/1.1\r\nHost: clapier.example.org\r\n\
         User-Agent: garenne/0.19.0\r\nConnection: Upgrade\r\nUpgrade: clapier/1\r\n\r\n"
    )
}

/// The head of an answer, and what came after it.
async fn read_head<S: AsyncRead + Unpin>(s: &mut S) -> Result<(String, Vec<u8>), String> {
    let mut buf = Vec::new();
    loop {
        let mut chunk = [0u8; 1024];
        let n = s.read(&mut chunk).await.map_err(|e| e.to_string())?;
        if n == 0 {
            return Err(format!("closed: {}", String::from_utf8_lossy(&buf)));
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..i + 4]).into_owned();
            return Ok((head, buf[i + 4..].to_vec()));
        }
    }
}

async fn read_frame<S: AsyncRead + Unpin>(s: &mut S, buf: &mut Vec<u8>) -> Frame {
    loop {
        if let Some((f, n)) = frame::split(buf).unwrap() {
            buf.drain(..n);
            return f;
        }
        let mut chunk = [0u8; 1024];
        let n = tokio::time::timeout(Duration::from_secs(5), s.read(&mut chunk))
            .await
            .expect("a frame in time")
            .unwrap();
        assert!(n > 0, "closed before a frame");
        buf.extend_from_slice(&chunk[..n]);
    }
}

async fn send_frame<S: AsyncWrite + Unpin>(
    s: &mut S,
    kind: Kind,
    seq: u16,
    refn: u16,
    body: &[u8],
) {
    let h = Header {
        kind: kind as u8,
        flags: 0,
        len: body.len() as u16,
        seq,
        refn,
    };
    s.write_all(&frame::encode(&h, body, None)).await.unwrap();
}

/// Waits for the other side to close; how long it took.
async fn closed_within<S: AsyncRead + Unpin>(s: &mut S, limit: Duration) -> Option<Duration> {
    let t = Instant::now();
    let mut chunk = [0u8; 4096];
    loop {
        match tokio::time::timeout(limit.saturating_sub(t.elapsed()), s.read(&mut chunk)).await {
            Err(_) => return None,
            Ok(Ok(0)) | Ok(Err(_)) => return Some(t.elapsed()),
            Ok(Ok(_)) => continue,
        }
    }
}

/// The whole call as a rabbit makes it, over TLS with lapin's
/// parameters: the upgrade, the server's WELCOME, our HELLO, a PING
/// answered. What was negotiated is exactly what lapin speaks.
#[tokio::test]
async fn a_client_set_up_as_lapin_opens_the_line_inside_tls() {
    let (app, addr, _overlay) = tls_port(Limits::TLS).await;
    let pin = app.line.keys.line.pin();
    let mut tls = tls_connect(addr, pin.clone()).await.unwrap();
    {
        let (_, conn) = tls.get_ref();
        assert_eq!(
            conn.protocol_version(),
            Some(rustls::ProtocolVersion::TLSv1_3)
        );
        assert_eq!(
            conn.negotiated_cipher_suite().map(|s| s.suite()),
            Some(rustls::CipherSuite::TLS13_AES_128_GCM_SHA256)
        );
        assert_eq!(
            conn.negotiated_key_exchange_group().map(|g| g.name()),
            Some(rustls::NamedGroup::secp256r1)
        );
        // the raw public key: a P-256 SubjectPublicKeyInfo, 91 bytes, far
        // under lapin's 12 KB for the whole Certificate message
        let certs = conn.peer_certificates().unwrap();
        assert_eq!(certs.len(), 1);
        assert_eq!(certs[0].len(), 91);
    }
    tls.write_all(call_request().as_bytes()).await.unwrap();
    let (head, mut rest) = read_head(&mut tls).await.unwrap();
    assert!(head.starts_with("HTTP/1.1 101"), "{head}");
    assert!(
        head.to_ascii_lowercase().contains("upgrade: clapier/1"),
        "{head}"
    );
    let welcome = read_frame(&mut tls, &mut rest).await;
    assert_eq!(welcome.header.kind, Kind::Welcome as u8);
    assert_eq!(welcome.body[1], 0, "an open line: nobody owns this rabbit");
    send_frame(&mut tls, Kind::Hello, 1, 1, b"garenne 0.19.0").await;
    send_frame(&mut tls, Kind::Ping, 2, 0, b"").await;
    let pong = read_frame(&mut tls, &mut rest).await;
    assert_eq!(pong.header.kind, Kind::Pong as u8);
    assert_eq!(pong.header.refn, 2);
    // the hub holds it as any line
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(app.line.hub.is_up(MAC), "the line is up");
    // and knows it came inside TLS: what the web app tells its people
    assert!(app.line.hub.line(MAC).unwrap().tls);
}

/// A rabbit whose setup page was given a claim token calls by
/// `/vl/c/<token>/line`, on this port as on the plain one: the same
/// line, the token carried to it.
#[tokio::test]
async fn the_line_opens_by_the_token_path_inside_tls() {
    let (app, addr, _overlay) = tls_port(Limits::TLS).await;
    let mut tls = tls_connect(addr, app.line.keys.line.pin()).await.unwrap();
    tls.write_all(call_by("/vl/c/abcdefghijklmn/line").as_bytes())
        .await
        .unwrap();
    let (head, mut rest) = read_head(&mut tls).await.unwrap();
    assert!(head.starts_with("HTTP/1.1 101"), "{head}");
    let welcome = read_frame(&mut tls, &mut rest).await;
    assert_eq!(welcome.header.kind, Kind::Welcome as u8);
    send_frame(&mut tls, Kind::Hello, 1, 1, b"garenne 0.19.0").await;
    send_frame(&mut tls, Kind::Ping, 2, 0, b"").await;
    let pong = read_frame(&mut tls, &mut rest).await;
    assert_eq!(pong.header.kind, Kind::Pong as u8);
    let line = app.line.hub.line(MAC).expect("the line is up");
    assert_eq!(line.via.as_deref(), Some("abcdefghijklmn"));
}

#[tokio::test]
async fn a_client_pinning_another_key_never_reaches_http() {
    let (_app, addr, _overlay) = tls_port(Limits::TLS).await;
    let refused = tls_connect(addr, "00".repeat(32)).await;
    assert!(
        refused.is_err(),
        "a rabbit pinning another key talks to nobody"
    );
}

/// The port answers a rabbit's call and its files, and nothing of the
/// web app: no page, no API, whatever the path.
#[tokio::test]
async fn the_tls_port_serves_rabbits_only() {
    let (app, addr, _overlay) = tls_port(Limits::TLS).await;
    let pin = app.line.keys.line.pin();
    for (path, want) in [
        ("/", "404"),
        ("/wake", "404"),
        ("/api/status", "404"),
        ("/api/wake", "404"),
        ("/assets/index.js", "404"),
        ("/health", "404"),
        // the call, malformed: it reaches the line's own route
        ("/vl/line?m=zz", "400"),
        ("/vl/c/abcdefghijklmn/line?m=zz", "400"),
        // a token's path leads under /vl and nowhere else
        ("/vl/c/abcdefghijklmn/../../api/status", "404"),
    ] {
        let mut tls = tls_connect(addr, pin.clone()).await.unwrap();
        tls.write_all(
            format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").as_bytes(),
        )
        .await
        .unwrap();
        let (head, _) = read_head(&mut tls).await.unwrap();
        assert!(
            head.starts_with(&format!("HTTP/1.1 {want}")),
            "{path}: {head}"
        );
    }
}

/// A request head that never ends is cut at the head's time, and an
/// idle kept connection too.
#[tokio::test]
async fn a_slow_head_is_cut() {
    let limits = Limits {
        head: Duration::from_millis(300),
        ..Limits::TLS
    };
    let (app, addr, _overlay) = tls_port(limits).await;
    let pin = app.line.keys.line.pin();
    let mut tls = tls_connect(addr, pin.clone()).await.unwrap();
    tls.write_all(b"GET /vl/line?m=0019db").await.unwrap();
    let took = closed_within(&mut tls, Duration::from_secs(3))
        .await
        .expect("cut");
    assert!(took >= Duration::from_millis(250), "{took:?}");
    // nothing sent at all after the handshake
    let mut idle = tls_connect(addr, pin).await.unwrap();
    assert!(
        closed_within(&mut idle, Duration::from_secs(3))
            .await
            .is_some()
    );
}

/// A TCP connection that never begins its handshake is dropped.
#[tokio::test]
async fn a_silent_handshake_is_cut() {
    let limits = Limits {
        handshake: Duration::from_millis(300),
        ..Limits::TLS
    };
    let (_app, addr, _overlay) = tls_port(limits).await;
    let mut tcp = TcpStream::connect(addr).await.unwrap();
    let took = closed_within(&mut tcp, Duration::from_secs(3))
        .await
        .expect("cut");
    assert!(took >= Duration::from_millis(250), "{took:?}");
}

/// A head past its size is refused (431) and the connection closed,
/// without the server keeping what it was sent.
#[tokio::test]
async fn a_head_too_big_is_refused() {
    let (app, addr, _overlay) = tls_port(Limits::TLS).await;
    let mut tls = tls_connect(addr, app.line.keys.line.pin()).await.unwrap();
    let mut head = b"GET /vl/line HTTP/1.1\r\nHost: x\r\n".to_vec();
    for i in 0..400 {
        head.extend_from_slice(format!("X-Filler-{i}: {}\r\n", "a".repeat(80)).as_bytes());
    }
    // the server may close before taking it all
    let _ = tls.write_all(&head).await;
    let mut answer = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(3), tls.read_to_end(&mut answer)).await;
    let answer = String::from_utf8_lossy(&answer);
    assert!(
        answer.is_empty() || answer.starts_with("HTTP/1.1 431"),
        "{answer}"
    );
    assert!(
        closed_within(&mut tls, Duration::from_secs(1))
            .await
            .is_some()
    );
}

/// Beyond the connections allowed at once, a new one is closed at once;
/// one that ends makes room. (The callers here are all on loopback,
/// which only the total counts; the count by address is tested in
/// `conns`.)
#[tokio::test]
async fn connections_beyond_the_cap_are_closed_at_once() {
    let limits = Limits {
        total: 3,
        ..Limits::TLS
    };
    let (_app, addr, _overlay) = tls_port(limits).await;
    let mut held = Vec::new();
    for _ in 0..3 {
        held.push(TcpStream::connect(addr).await.unwrap());
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut over = TcpStream::connect(addr).await.unwrap();
    let took = closed_within(&mut over, Duration::from_secs(2))
        .await
        .expect("closed");
    assert!(took < Duration::from_millis(500), "{took:?}");
    drop(held.pop());
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut again = TcpStream::connect(addr).await.unwrap();
    assert!(
        closed_within(&mut again, Duration::from_millis(500))
            .await
            .is_none(),
        "room again once one ended"
    );
}

/// The limit on HTTP does not reach a line: once upgraded it lives
/// under the line's own rules.
#[tokio::test]
async fn a_line_outlives_the_http_limit() {
    let limits = Limits {
        http: Duration::from_millis(400),
        head: Duration::from_millis(400),
        ..Limits::TLS
    };
    let (app, addr, _overlay) = tls_port(limits).await;
    let mut tls = tls_connect(addr, app.line.keys.line.pin()).await.unwrap();
    tls.write_all(call_request().as_bytes()).await.unwrap();
    let (head, mut rest) = read_head(&mut tls).await.unwrap();
    assert!(head.starts_with("HTTP/1.1 101"), "{head}");
    read_frame(&mut tls, &mut rest).await;
    send_frame(&mut tls, Kind::Hello, 1, 1, b"garenne 0.19.0").await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    send_frame(&mut tls, Kind::Ping, 2, 0, b"").await;
    let pong = read_frame(&mut tls, &mut rest).await;
    assert_eq!(pong.header.kind, Kind::Pong as u8);
}

/// The plain port goes through the same gate: a slow head is cut there
/// too, a whole request served.
#[tokio::test]
async fn the_plain_port_cuts_a_slow_head_too() {
    let overlay = tempfile::tempdir().unwrap();
    let app = AppState::new(None, Some(overlay.path().to_path_buf()), None, None).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let limits = Limits {
        head: Duration::from_millis(300),
        ..Limits::PLAIN
    };
    tokio::spawn(clapier::conns::serve(
        listener,
        clapier::router(app.clone()),
        clapier::conns::Gate::new(limits),
        None,
    ));
    let mut slow = TcpStream::connect(addr).await.unwrap();
    slow.write_all(b"GET /health HTTP/1.1\r\nHost: x\r\n")
        .await
        .unwrap();
    assert!(
        closed_within(&mut slow, Duration::from_secs(3))
            .await
            .is_some()
    );
    let mut whole = TcpStream::connect(addr).await.unwrap();
    whole
        .write_all(b"GET /health HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let (head, _) = read_head(&mut whole).await.unwrap();
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
}

/// A body trickled is cut in seconds: what a slow upload costs a
/// connection of the plain port. A body that comes is taken.
#[tokio::test]
async fn a_slow_body_is_cut_and_a_whole_one_taken() {
    let overlay = tempfile::tempdir().unwrap();
    let app = AppState::new(None, Some(overlay.path().to_path_buf()), None, None).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let limits = Limits {
        body_grace: Duration::from_millis(300),
        body_gap: Duration::from_millis(300),
        ..Limits::PLAIN
    };
    tokio::spawn(clapier::conns::serve(
        listener,
        clapier::router(app.clone()),
        clapier::conns::Gate::new(limits),
        None,
    ));
    let body = r#"{"login":"Léa","password":"carotte des bois"}"#;
    let head = format!(
        "POST /api/setup HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\n\r\n",
        body.len()
    );
    let mut slow = TcpStream::connect(addr).await.unwrap();
    slow.write_all(head.as_bytes()).await.unwrap();
    slow.write_all(&body.as_bytes()[..10]).await.unwrap();
    let took = closed_within(&mut slow, Duration::from_secs(3))
        .await
        .expect("cut");
    assert!(took < Duration::from_secs(2), "{took:?}");
    let mut whole = TcpStream::connect(addr).await.unwrap();
    whole
        .write_all(
            format!("{head}{body}")
                .replace("HTTP/1.1\r\n", "HTTP/1.1\r\nConnection: close\r\n")
                .as_bytes(),
        )
        .await
        .unwrap();
    let (head, _) = read_head(&mut whole).await.unwrap();
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
}
