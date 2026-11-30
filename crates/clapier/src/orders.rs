//! One door to a rabbit, whatever lies between: "send this verb to
//! this rabbit, get its answer or know there is none". The web app and
//! the API never choose the road.
//!
//! - A rabbit whose line is up (it called, `terrier.rs`) is reached over
//!   it: the only road to a rabbit behind a home router, and the one
//!   preferred everywhere, as it needs nothing of the network.
//! - Otherwise, a rabbit at a private address (the LAN) is reached the
//!   old way: its UDP control port, its HTTP status page. A garenne from
//!   before the terrier is reached exactly as it always was.
//! - Nothing is ever sent to a public address the server did not hear a
//!   line from: a server on the internet does not aim packets at an
//!   address a pulse or a request named.

use std::net::IpAddr;
use std::time::Duration;

use clapier_terrier::OrderError;

use crate::AppState;

/// How long a rabbit gets to answer an order over its line: it checks
/// the order's tag first (a quarter of a second on its VM) and its
/// radio may be retransmitting.
pub const LINE_TIMEOUT: Duration = Duration::from_secs(8);

/// A rabbit as the API names it: by its MAC when known, and where it
/// was last heard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rabbit {
    pub mac: Option<String>,
    pub ip: IpAddr,
}

#[derive(Debug, PartialEq, Eq)]
pub enum NoReply {
    /// No line, and no LAN road to its address.
    Unreachable,
    /// The road is there; the answer did not come.
    Silent,
}

/// An address a LAN road may be taken to: private, link-local,
/// loopback (a rabbit beside the server, a test), never public.
pub fn on_lan(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local() || v4.is_loopback(),
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local(),
    }
}

/// A verb to a rabbit, its reply awaited.
pub async fn send(app: &AppState, rabbit: &Rabbit, verb: &str) -> Result<String, NoReply> {
    if let Some(mac) = &rabbit.mac
        && app.terrier.hub.is_up(mac)
    {
        return match app.terrier.hub.order(mac, verb, LINE_TIMEOUT).await {
            Ok(reply) => Ok(reply),
            // the line closed under the order: the LAN may still do
            Err(OrderError::Gone | OrderError::NoLine) if on_lan(rabbit.ip) => {
                crate::ctl_send(rabbit.ip, verb)
                    .await
                    .map_err(|_| NoReply::Silent)
            }
            Err(_) => Err(NoReply::Silent),
        };
    }
    if on_lan(rabbit.ip) {
        return crate::ctl_send(rabbit.ip, verb)
            .await
            .map_err(|_| NoReply::Silent);
    }
    Err(NoReply::Unreachable)
}

/// The rabbit's status page, line by line: over its line when it has
/// one (the `status` verb), else from its HTTP port on the LAN.
pub async fn status(app: &AppState, rabbit: &Rabbit) -> Option<String> {
    if let Some(mac) = &rabbit.mac
        && app.terrier.hub.is_up(mac)
    {
        return app
            .terrier
            .hub
            .order(mac, "status", LINE_TIMEOUT)
            .await
            .ok()
            .filter(|s| !s.starts_with("err "));
    }
    if on_lan(rabbit.ip) {
        return crate::fetch_status(rabbit.ip).await.ok();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lan_roads_lead_to_private_addresses_only() {
        for ip in [
            "192.168.1.155",
            "10.0.0.7",
            "172.16.4.2",
            "169.254.1.1",
            "127.0.0.1",
            "fd00::1",
            "fe80::1",
            "::ffff:192.168.1.2",
        ] {
            assert!(on_lan(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "203.0.113.9",
            "8.8.8.8",
            "2001:db8::1",
            "::ffff:8.8.8.8",
            "172.32.0.1",
        ] {
            assert!(!on_lan(ip.parse().unwrap()), "{ip}");
        }
    }
}
