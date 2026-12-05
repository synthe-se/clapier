//! The line's TLS listener as lapin 0.2's client sees it (nabgcc's
//! docs/lapin-natives.md, "The protocol the server must speak", and "The
//! pin"): a rustls client configured as lapin is, as far as rustls goes
//! (it has no CCM suites, and offers the raw public key alone where lapin
//! offers it first, then X.509).

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use clapier::AppState;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms};
use rustls::pki_types::{CertificateDer, ServerName, SubjectPublicKeyInfoDer, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// What lapin offers: TLS_AES_128_GCM_SHA256 (its CCM suites rustls does
/// not have), secp256r1 alone, and ecdsa_secp256r1_sha256 alone.
fn lapin_provider() -> CryptoProvider {
    let mut p = rustls::crypto::ring::default_provider();
    p.cipher_suites = vec![rustls::crypto::ring::cipher_suite::TLS13_AES_128_GCM_SHA256];
    p.kx_groups = vec![rustls::crypto::ring::kx_group::SECP256R1];
    let algs = p.signature_verification_algorithms;
    let (_, ecdsa) = algs
        .mapping
        .iter()
        .find(|(s, _)| *s == SignatureScheme::ECDSA_NISTP256_SHA256)
        .copied()
        .expect("ECDSA P-256");
    let mapping: &'static [(SignatureScheme, &'static [_])] =
        Box::leak(vec![(SignatureScheme::ECDSA_NISTP256_SHA256, ecdsa)].into_boxed_slice());
    p.signature_verification_algorithms = WebPkiSupportedAlgorithms {
        all: ecdsa,
        mapping,
    };
    p
}

/// What lapin checks of the server: the first entry of its Certificate
/// is a DER SubjectPublicKeyInfo whose SHA-256 is the pin, and nothing
/// else of it; the signature, ECDSA P-256 with SHA-256.
#[derive(Debug)]
struct Lapin {
    pin: String,
    provider: Arc<CryptoProvider>,
    seen: Mutex<Vec<String>>,
}

impl ServerCertVerifier for Lapin {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let seen = clapier_line::auth::hex(
            ring::digest::digest(&ring::digest::SHA256, end_entity.as_ref()).as_ref(),
        );
        self.seen
            .lock()
            .unwrap()
            .push(format!("spki {}", end_entity.as_ref().len()));
        if seen == self.pin {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General(
                "bad_certificate: not the pin".into(),
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General(
            "protocol_version: TLS 1.3 only".into(),
        ))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.seen.lock().unwrap().push(format!("{:?}", dss.scheme));
        rustls::crypto::verify_tls13_signature_with_raw_key(
            message,
            &SubjectPublicKeyInfoDer::from(cert.as_ref()),
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ECDSA_NISTP256_SHA256]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

/// Counts the session tickets a server sends: lapin offers no PSK mode
/// and skips them, each one a record it deciphers for nothing.
#[derive(Debug, Default)]
struct Tickets(Mutex<usize>);

impl rustls::client::ClientSessionStore for Tickets {
    fn set_kx_hint(&self, _: ServerName<'static>, _: rustls::NamedGroup) {}
    fn kx_hint(&self, _: &ServerName<'_>) -> Option<rustls::NamedGroup> {
        None
    }
    fn set_tls12_session(
        &self,
        _: ServerName<'static>,
        _: rustls::client::Tls12ClientSessionValue,
    ) {
    }
    fn tls12_session(&self, _: &ServerName<'_>) -> Option<rustls::client::Tls12ClientSessionValue> {
        None
    }
    fn remove_tls12_session(&self, _: &ServerName<'static>) {}
    fn insert_tls13_ticket(
        &self,
        _: ServerName<'static>,
        _: rustls::client::Tls13ClientSessionValue,
    ) {
        *self.0.lock().unwrap() += 1;
    }
    fn take_tls13_ticket(
        &self,
        _: &ServerName<'static>,
    ) -> Option<rustls::client::Tls13ClientSessionValue> {
        None
    }
}

async fn listener(app: &Arc<AppState>) -> SocketAddr {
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
    addr
}

struct Call {
    head: String,
    suite: Option<rustls::SupportedCipherSuite>,
    group: Option<rustls::NamedGroup>,
    version: Option<rustls::ProtocolVersion>,
    seen: Vec<String>,
    tickets: usize,
}

async fn lapin_call(addr: SocketAddr, pin: &str) -> Result<Call, String> {
    let provider = Arc::new(lapin_provider());
    let verifier = Arc::new(Lapin {
        pin: pin.to_string(),
        provider: provider.clone(),
        seen: Mutex::new(Vec::new()),
    });
    let tickets = Arc::new(Tickets::default());
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(verifier.clone())
        .with_no_client_auth();
    config.resumption = rustls::client::Resumption::store(tickets.clone());
    let tcp = TcpStream::connect(addr).await.unwrap();
    let mut tls = tokio_rustls::TlsConnector::from(Arc::new(config))
        .connect(ServerName::try_from("clapier.example.org").unwrap(), tcp)
        .await
        .map_err(|e| e.to_string())?;
    tls.write_all(
        b"GET /vl/line?m=0019db9c2815&v=0.18.0&n=1111111111111111&k=0 HTTP/1.1\r\nHost: x\r\n\
          Connection: Upgrade\r\nUpgrade: clapier/1\r\n\r\n",
    )
    .await
    .unwrap();
    let mut buf = vec![0u8; 512];
    let n = tls.read(&mut buf).await.map_err(|e| e.to_string())?;
    let (_, conn) = tls.get_ref();
    Ok(Call {
        head: String::from_utf8_lossy(&buf[..n]).into_owned(),
        suite: conn.negotiated_cipher_suite(),
        group: conn.negotiated_key_exchange_group().map(|g| g.name()),
        version: conn.protocol_version(),
        seen: verifier.seen.lock().unwrap().clone(),
        tickets: *tickets.0.lock().unwrap(),
    })
}

#[tokio::test]
async fn the_pin_is_the_sha256_of_the_line_keys_spki() {
    let app = AppState::new(None, None, None, None).await;
    // the public key as rustls itself derives it from the private key:
    // the DER SubjectPublicKeyInfo, 91 bytes for P-256
    let signing = rustls::crypto::ring::default_provider()
        .key_provider
        .load_private_key(rustls::pki_types::PrivateKeyDer::Pkcs8(
            app.line.keys.line.pkcs8.clone().into(),
        ))
        .unwrap();
    let spki = signing.public_key().expect("a public key");
    assert_eq!(spki.as_ref().len(), 91);
    assert_eq!(spki.as_ref(), app.line.keys.line.spki().as_slice());
    let pin = clapier_line::auth::hex(
        ring::digest::digest(&ring::digest::SHA256, spki.as_ref()).as_ref(),
    );
    assert_eq!(app.line.keys.line.pin(), pin);
    // and it is the one the wake page hands the rabbit
    assert_eq!(clapier::line::trust(&app).line_pin, pin);
}

#[tokio::test]
async fn the_listener_speaks_what_lapin_accepts() {
    let overlay = tempfile::tempdir().unwrap();
    let app = AppState::new(None, Some(overlay.path().to_path_buf()), None, None).await;
    let addr = listener(&app).await;
    let call = lapin_call(addr, &clapier::line::trust(&app).line_pin)
        .await
        .unwrap();
    assert!(call.head.starts_with("HTTP/1.1 101"), "{}", call.head);
    assert_eq!(call.version, Some(rustls::ProtocolVersion::TLSv1_3));
    assert_eq!(
        call.suite.map(|s| s.suite()),
        Some(rustls::CipherSuite::TLS13_AES_128_GCM_SHA256)
    );
    assert_eq!(call.group, Some(rustls::NamedGroup::secp256r1));
    // the raw public key, its SPKI (91 bytes), signed ECDSA P-256 SHA-256
    assert_eq!(call.seen, ["spki 91", "ECDSA_NISTP256_SHA256"]);
    assert_eq!(call.tickets, 0, "no session tickets: lapin would skip them");

    // a rabbit pinning another key: bad_certificate, and nothing said
    let wrong = lapin_call(addr, &"00".repeat(32)).await;
    assert!(wrong.is_err());
}
