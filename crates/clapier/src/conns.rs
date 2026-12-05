//! Connections before they are anything: how many at once, from one
//! address and in all, how long a TLS handshake, a request head or an
//! idle keep-alive may take, how long a connection may stay in HTTP at
//! all, how big a request head may be. Both ports go through here: the
//! plain one (the web app, the rabbits' fetches and plain lines) and the
//! line's TLS port (rabbits only).
//!
//! A request body must keep coming: each piece within `body_gap` of the
//! last, the whole within `body_grace` plus its declared length at
//! `body_rate` (10 s and 64 KB/s: a JSON body has 10 s, a 4 MB sound
//! about 74 s), never past `body_max`. A caller trickling a body holds
//! its connection seconds, not the HTTP phase's minutes, so that
//! slow uploads cannot fill the plain port's connections.
//!
//! A line upgraded from a request is no longer counted against its
//! address nor timed here: hyper hands its connection over and the
//! line keeps it under its own rules (keepalive, `docs/line.md`), and
//! the hub caps the lines held (`--max-lines`).

use std::collections::HashMap;
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::Router;
use axum::extract::ConnectInfo;
use hyper::body::{Body, Bytes, Frame, Incoming, SizeHint};
use hyper::service::Service as _;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;
use tokio::time::{Instant, Sleep};
use tokio_rustls::TlsAcceptor;
use tracing::debug;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Connections not yet upgraded from one address (an IPv6 /64).
    /// Loopback is not counted: a proxy in front speaks for everyone.
    pub per_address: usize,
    /// Connections not yet upgraded, in all.
    pub total: usize,
    /// The TLS handshake, from the connection accepted.
    pub handshake: Duration,
    /// A request head, and the wait for the next one on a kept connection.
    pub head: Duration,
    /// All of a connection's HTTP, until it is closed or upgraded.
    pub http: Duration,
    /// Bytes of a request head, its start line included.
    pub head_max: usize,
    /// A request body: the longest wait between two of its pieces...
    pub body_gap: Duration,
    /// ...and for the whole, this long plus its declared length at
    /// `body_rate` bytes a second, `body_max` at most.
    pub body_grace: Duration,
    pub body_rate: u64,
    pub body_max: Duration,
}

impl Limits {
    /// The line's TLS port: rabbits, whose call is one short request.
    /// 64 handshakes at once from one address: fifty rabbits behind one
    /// router (or a shared IPv4) back from a power cut all at once.
    pub const TLS: Limits = Limits {
        per_address: 64,
        total: 1024,
        handshake: Duration::from_secs(10),
        head: Duration::from_secs(10),
        http: Duration::from_secs(60),
        head_max: 8 * 1024,
        // a rabbit sends no body
        body_gap: Duration::from_secs(5),
        body_grace: Duration::from_secs(5),
        body_rate: 64 * 1024,
        body_max: Duration::from_secs(10),
    };
    /// The plain port: browsers too, their uploads, a proxy's kept
    /// connections.
    pub const PLAIN: Limits = Limits {
        per_address: 64,
        total: 4096,
        handshake: Duration::ZERO,
        head: Duration::from_secs(30),
        http: Duration::from_secs(600),
        head_max: 16 * 1024,
        body_gap: Duration::from_secs(10),
        body_grace: Duration::from_secs(10),
        body_rate: 64 * 1024,
        body_max: Duration::from_secs(120),
    };
}

#[derive(Default)]
struct Counts {
    total: usize,
    by: HashMap<u128, usize>,
}

/// Who may come in now.
#[derive(Clone)]
pub struct Gate {
    limits: Limits,
    counts: Arc<Mutex<Counts>>,
}

/// A connection counted, until it is dropped.
pub struct Pass {
    counts: Arc<Mutex<Counts>>,
    key: Option<u128>,
}

impl Drop for Pass {
    fn drop(&mut self) {
        let mut c = self.counts.lock().expect("counts");
        c.total -= 1;
        if let Some(k) = self.key
            && let Some(n) = c.by.get_mut(&k)
        {
            *n -= 1;
            if *n == 0 {
                c.by.remove(&k);
            }
        }
    }
}

/// An address as counted: IPv4 whole, IPv6 by its /64 (what one
/// subscriber is usually given); loopback not at all.
fn address_key(ip: IpAddr) -> Option<u128> {
    match ip.to_canonical() {
        ip if ip.is_loopback() => None,
        IpAddr::V4(v4) => Some(u128::from(v4.to_ipv6_mapped())),
        IpAddr::V6(v6) => Some(u128::from(v6) & !((1u128 << 64) - 1)),
    }
}

impl Gate {
    pub fn new(limits: Limits) -> Gate {
        Gate {
            limits,
            counts: Arc::default(),
        }
    }

    pub fn enter(&self, ip: IpAddr) -> Option<Pass> {
        let key = address_key(ip);
        let mut c = self.counts.lock().expect("counts");
        if c.total >= self.limits.total {
            return None;
        }
        if let Some(k) = key {
            let n = c.by.entry(k).or_default();
            if *n >= self.limits.per_address {
                return None;
            }
            *n += 1;
        }
        c.total += 1;
        Some(Pass {
            counts: self.counts.clone(),
            key,
        })
    }

    /// Connections counted now, in all.
    pub fn open(&self) -> usize {
        self.counts.lock().expect("counts").total
    }
}

/// A request body under the limits on its time (see the module's text):
/// past them it fails, the handler answers with an error and the
/// connection is closed.
struct Timed {
    inner: Incoming,
    gap: Duration,
    next: Pin<Box<Sleep>>,
    whole: Pin<Box<Sleep>>,
}

impl Timed {
    fn new(inner: Incoming, limits: &Limits) -> Timed {
        let declared = inner.size_hint().exact().unwrap_or(u64::MAX);
        let whole = limits
            .body_grace
            .saturating_add(Duration::from_secs(declared / limits.body_rate.max(1)))
            .min(limits.body_max);
        let now = Instant::now();
        Timed {
            inner,
            gap: limits.body_gap,
            next: Box::pin(tokio::time::sleep_until(now + limits.body_gap)),
            whole: Box::pin(tokio::time::sleep_until(now + whole)),
        }
    }
}

impl Body for Timed {
    type Data = Bytes;
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        let this = self.get_mut();
        match Pin::new(&mut this.inner).poll_frame(cx) {
            Poll::Ready(Some(Ok(frame))) => {
                this.next.as_mut().reset(Instant::now() + this.gap);
                Poll::Ready(Some(Ok(frame)))
            }
            Poll::Ready(Some(Err(e))) => Poll::Ready(Some(Err(e.into()))),
            Poll::Ready(None) => Poll::Ready(None),
            Poll::Pending => {
                if this.whole.as_mut().poll(cx).is_ready() || this.next.as_mut().poll(cx).is_ready()
                {
                    Poll::Ready(Some(Err("the request body came too slowly".into())))
                } else {
                    Poll::Pending
                }
            }
        }
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.inner.size_hint()
    }
}

/// One connection's HTTP: the caller's address where the routes look for
/// it, the head bounded in size and time, the whole bounded in time
/// unless upgraded. `direct`: nothing proxies this port, so no
/// `X-Forwarded-For` is believed (the routes would otherwise take it from
/// a caller on a private address).
pub async fn http<I>(io: I, peer: SocketAddr, router: Router, limits: Limits, direct: bool)
where
    I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let svc = TowerToHyperService::new(router);
    let service = hyper::service::service_fn(move |req: hyper::Request<Incoming>| {
        let mut req = req.map(|body| Timed::new(body, &limits));
        if direct {
            req.headers_mut().remove("x-forwarded-for");
        }
        req.extensions_mut().insert(ConnectInfo(peer));
        svc.call(req)
    });
    let mut builder = hyper::server::conn::http1::Builder::new();
    builder
        .timer(TokioTimer::new())
        .header_read_timeout(limits.head)
        .max_buf_size(limits.head_max.max(8192))
        .max_header_size(limits.head_max);
    let conn = builder
        .serve_connection(TokioIo::new(io), service)
        .with_upgrades();
    if tokio::time::timeout(limits.http, conn).await.is_err() {
        debug!("{peer}: connection over its time, closed");
    }
}

/// Accepts on `listener` for ever: each connection counted by `gate`
/// (refused at once beyond it), shaken hands with `tls` when given, then
/// served `router`.
pub async fn serve(listener: TcpListener, router: Router, gate: Gate, tls: Option<TlsAcceptor>) {
    let limits = gate.limits;
    loop {
        let (sock, peer) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(_) => {
                // out of descriptors, most likely: a moment for some to close
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };
        let Some(pass) = gate.enter(peer.ip()) else {
            drop(sock);
            continue;
        };
        let _ = sock.set_nodelay(true);
        let (router, tls) = (router.clone(), tls.clone());
        tokio::spawn(async move {
            let _pass = pass;
            match tls {
                Some(acceptor) => {
                    let Ok(Ok(stream)) =
                        tokio::time::timeout(limits.handshake, acceptor.accept(sock)).await
                    else {
                        return;
                    };
                    http(stream, peer, router, limits, true).await;
                }
                None => http(sock, peer, router, limits, false).await,
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate(per_address: usize, total: usize) -> Gate {
        Gate::new(Limits {
            per_address,
            total,
            ..Limits::TLS
        })
    }

    #[test]
    fn one_address_has_its_share_and_no_more() {
        let g = gate(2, 100);
        let a: IpAddr = "203.0.113.7".parse().unwrap();
        let b: IpAddr = "203.0.113.8".parse().unwrap();
        let p1 = g.enter(a).unwrap();
        let _p2 = g.enter(a).unwrap();
        assert!(g.enter(a).is_none(), "a third from the same address");
        assert!(g.enter(b).is_some(), "another address is not held back");
        drop(p1);
        assert!(g.enter(a).is_some(), "room again once one ended");
    }

    #[test]
    fn an_ipv6_subscriber_is_its_slash_64() {
        let g = gate(2, 100);
        let _p1 = g.enter("2001:db8:1:2::1".parse().unwrap()).unwrap();
        let _p2 = g.enter("2001:db8:1:2:ffff::9".parse().unwrap()).unwrap();
        assert!(g.enter("2001:db8:1:2::abcd".parse().unwrap()).is_none());
        assert!(g.enter("2001:db8:1:3::1".parse().unwrap()).is_some());
        // an IPv4 caller seen through a dual-stack socket is itself
        let _q1 = g.enter("::ffff:198.51.100.1".parse().unwrap()).unwrap();
        let _q2 = g.enter("198.51.100.1".parse().unwrap()).unwrap();
        assert!(g.enter("198.51.100.1".parse().unwrap()).is_none());
    }

    #[test]
    fn the_total_holds_whatever_the_addresses_and_loopback_counts_there_only() {
        let g = gate(1, 3);
        let local: IpAddr = "127.0.0.1".parse().unwrap();
        let held: Vec<Pass> = (0..3).map(|_| g.enter(local).unwrap()).collect();
        assert_eq!(g.open(), 3);
        assert!(g.enter("203.0.113.1".parse().unwrap()).is_none());
        drop(held);
        assert_eq!(g.open(), 0);
        assert!(g.enter("203.0.113.1".parse().unwrap()).is_some());
    }
}
