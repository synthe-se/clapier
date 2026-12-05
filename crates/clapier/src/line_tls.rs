//! The line over TLS (docs/line.md, "TLS for the line"): a listener of
//! its own, TLS 1.3 only, one suite (AES-128-GCM with SHA-256), one key
//! exchange (P-256), the server presenting its line key as a raw public
//! key (RFC 7250) that a rabbit pins. No certificate, nothing to renew:
//! a hosted clapier behind Caddy keeps Caddy's certificates for browsers
//! and opens this port to rabbits directly.
//!
//! It serves the same router as the plain port: a rabbit calls
//! `/vl/line` and fetches `/vl/...` over it alike.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use rustls::ServerConfig;
use rustls::crypto::ring as provider;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::AlwaysResolvesServerRawPublicKeys;
use rustls::sign::CertifiedKey;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;

use crate::keys::P256;

/// What the rabbit's firmware will speak, and nothing else: the
/// cheapest suite for an ARM7 without AES instructions that is still
/// TLS 1.3's mandatory one, and the curve its WPA3 code already has.
pub fn crypto() -> rustls::crypto::CryptoProvider {
    let mut p = provider::default_provider();
    p.cipher_suites = vec![provider::cipher_suite::TLS13_AES_128_GCM_SHA256];
    p.kx_groups = vec![provider::kx_group::SECP256R1];
    p
}

pub fn server_config(key: &P256) -> anyhow::Result<Arc<ServerConfig>> {
    let crypto = Arc::new(crypto());
    let signing = crypto
        .key_provider
        .load_private_key(PrivateKeyDer::Pkcs8(key.pkcs8.clone().into()))?;
    let certified = Arc::new(CertifiedKey::new(
        vec![CertificateDer::from(key.spki())],
        signing,
    ));
    let mut config = ServerConfig::builder_with_provider(crypto)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(AlwaysResolvesServerRawPublicKeys::new(certified)));
    // lapin offers no PSK mode and skips tickets: each would be a record
    // it deciphers (in steps, 50 ms a kilobyte) for nothing
    config.send_tls13_tickets = 0;
    Ok(Arc::new(config))
}

/// TCP accepted, TLS shaken hands on its own task (ten seconds at most,
/// so a caller that stalls holds nothing but its own task), then handed
/// to axum.
pub struct TlsListener {
    rx: mpsc::Receiver<(TlsStream<TcpStream>, SocketAddr)>,
    local: SocketAddr,
}

impl TlsListener {
    pub async fn bind(addr: SocketAddr, config: Arc<ServerConfig>) -> std::io::Result<TlsListener> {
        let tcp = TcpListener::bind(addr).await?;
        let local = tcp.local_addr()?;
        let acceptor = TlsAcceptor::from(config);
        let (tx, rx) = mpsc::channel(64);
        tokio::spawn(async move {
            loop {
                let Ok((sock, peer)) = tcp.accept().await else {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                };
                let (acceptor, tx) = (acceptor.clone(), tx.clone());
                tokio::spawn(async move {
                    if let Ok(Ok(tls)) =
                        tokio::time::timeout(Duration::from_secs(10), acceptor.accept(sock)).await
                    {
                        let _ = tx.send((tls, peer)).await;
                    }
                });
            }
        });
        Ok(TlsListener { rx, local })
    }
}

impl axum::serve::Listener for TlsListener {
    type Io = TlsStream<TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        match self.rx.recv().await {
            Some(accepted) => accepted,
            // the accepting task never ends while the listener lives
            None => std::future::pending().await,
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        Ok(self.local)
    }
}

/// The caller of a TLS connection, as axum hands it over.
#[derive(Clone, Copy, Debug)]
pub struct TlsPeer(pub SocketAddr);

impl axum::extract::connect_info::Connected<axum::serve::IncomingStream<'_, TlsListener>>
    for TlsPeer
{
    fn connect_info(stream: axum::serve::IncomingStream<'_, TlsListener>) -> Self {
        TlsPeer(*stream.remote_addr())
    }
}

/// Serves `router` on the TLS listener: every route finds its caller's
/// address where the plain port puts it.
pub async fn serve(listener: TlsListener, router: axum::Router) -> std::io::Result<()> {
    use axum::extract::{ConnectInfo, Request};
    use axum::middleware::{self, Next};
    let router = router.layer(middleware::from_fn(
        |mut req: Request, next: Next| async move {
            if let Some(ConnectInfo(TlsPeer(addr))) =
                req.extensions().get::<ConnectInfo<TlsPeer>>().copied()
            {
                req.extensions_mut().insert(ConnectInfo(addr));
            }
            next.run(req).await
        },
    ));
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<TlsPeer>(),
    )
    .await
}
