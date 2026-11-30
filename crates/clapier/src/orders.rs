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

#[derive(Debug, PartialEq, Eq)]
pub enum NoReply {
    /// No line, and no LAN road to its address; or an owned rabbit, on a
    /// line its key did not open, asked more than a claim asks.
    Unreachable,
    /// The road is there; the answer did not come.
    Silent,
}

/// A claim by the button waits for a person to press the rabbit's head.
pub const CLAIM_TIMEOUT: Duration = Duration::from_secs(60);

/// What a claim asks: lights, the press, a salute, a ping. All an owned
/// rabbit takes on a line its key did not open (docs/terrier.md).
pub fn claim_verb(verb: &str) -> bool {
    verb.starts_with("led ") || verb.starts_with("claim ") || verb == "dance" || verb == "ping"
}

/// An address a LAN road may be taken to: a network of one's own,
/// never a public address.
pub fn on_lan(ip: IpAddr) -> bool {
    crate::access::is_local(ip)
}

fn last_seen(app: &AppState, mac: &str) -> Option<IpAddr> {
    app.fleet
        .snapshot()
        .into_iter()
        .find(|r| r.mac.as_deref() == Some(mac))
        .map(|r| r.ip)
}

async fn by_lan(app: &AppState, ip: IpAddr, verb: &str) -> Result<String, NoReply> {
    crate::ctl_send_to(ip, app.ctl_port, verb)
        .await
        .map_err(|_| NoReply::Silent)
}

/// A verb to a rabbit, its reply awaited.
pub async fn send(app: &AppState, mac: &str, verb: &str) -> Result<String, NoReply> {
    let lan = last_seen(app, mac).filter(|ip| on_lan(*ip));
    if let Some(line) = app.terrier.hub.line(mac) {
        if !line.keyed && !claim_verb(verb) && app.store.read(|d| d.rabbit_key(mac).is_some()) {
            return Err(NoReply::Unreachable);
        }
        let within = if verb.starts_with("claim ") {
            CLAIM_TIMEOUT
        } else {
            LINE_TIMEOUT
        };
        return match app.terrier.hub.order(mac, verb, within).await {
            Ok(reply) => Ok(reply),
            // the line closed under the order: the LAN may still do
            Err(OrderError::Gone | OrderError::NoLine) => match lan {
                Some(ip) => by_lan(app, ip, verb).await,
                None => Err(NoReply::Silent),
            },
            Err(_) => Err(NoReply::Silent),
        };
    }
    match lan {
        Some(ip) => by_lan(app, ip, verb).await,
        None => Err(NoReply::Unreachable),
    }
}

/// The rabbit's status page, line by line: over its line when it has
/// one (the `status` verb), else from its HTTP port on the LAN.
pub async fn status(app: &AppState, mac: &str, ip: IpAddr) -> Option<String> {
    if app.terrier.hub.is_up(mac) {
        return send(app, mac, "status")
            .await
            .ok()
            .filter(|s| !s.starts_with("err "));
    }
    if on_lan(ip) {
        return crate::fetch_status(ip).await.ok();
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
