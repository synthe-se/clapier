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

use rustls::ServerConfig;
use rustls::crypto::ring as provider;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::AlwaysResolvesServerRawPublicKeys;
use rustls::sign::CertifiedKey;
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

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

/// The line's TLS port, the same on every clapier: a rabbit that holds a
/// pin calls it and nothing else (garenne's `LN_TLS_PORT`).
pub const PORT: u16 = 4434;

/// The TLS port, bound. It serves rabbits only (`rabbit_router`).
pub struct TlsListener {
    tcp: TcpListener,
    acceptor: TlsAcceptor,
}

impl TlsListener {
    pub async fn bind(addr: SocketAddr, config: Arc<ServerConfig>) -> std::io::Result<TlsListener> {
        Ok(TlsListener {
            tcp: TcpListener::bind(addr).await?,
            acceptor: TlsAcceptor::from(config),
        })
    }

    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.tcp.local_addr()
    }
}

/// Serves `router` on the TLS port for ever, under the port's limits
/// (`conns::Limits::TLS`): each connection counted against its address
/// and in all, ten seconds for the handshake and for a request head, a
/// minute of HTTP at most unless it becomes a line.
pub async fn serve(listener: TlsListener, router: axum::Router) -> std::io::Result<()> {
    serve_with(listener, router, crate::conns::Limits::TLS).await
}

pub async fn serve_with(
    listener: TlsListener,
    router: axum::Router,
    limits: crate::conns::Limits,
) -> std::io::Result<()> {
    crate::conns::serve(
        listener.tcp,
        router,
        crate::conns::Gate::new(limits),
        Some(listener.acceptor),
    )
    .await;
    Ok(())
}
