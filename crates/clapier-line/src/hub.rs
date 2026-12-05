//! The hub: every rabbit's line, by MAC, and the doors to it.
//!
//! - [`Hub::admit`] decides, from a call alone, whether a line may open:
//!   per-address rate, which key (if any) the rabbit must prove, and the
//!   caps, split by trust (below). Nothing is allocated for a call that
//!   is refused.
//! - [`Hub::order`] sends a verb to a rabbit over its line and waits for
//!   its answer, or says why there is none: the one door the server's
//!   API needs, whatever the network between them.
//! - What the rabbits say (pulses, events, lines up and down) leaves on
//!   a bounded channel ([`Event`]); a full channel drops, it never
//!   blocks a line.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::{mpsc, oneshot};

use crate::auth::Key;
use crate::call::Call;
use crate::keyring::Keyring;

/// When a key is issued.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pairing {
    /// Never: every line is open, as the LAN's control port always was.
    Off,
    /// To a rabbit that calls without one: the key the keyring holds for
    /// it, or one the hub makes when the keyring lets it. Trust on first
    /// contact: right at home, where a stranger cannot call first; wrong
    /// for a server on the internet, where anyone can call in a rabbit's
    /// name (its MAC is printed under it).
    FirstContact,
    /// Only through [`Hub::give_key`], on the line that just proved it
    /// is the rabbit (the accounts' claim).
    Claim,
}

/// The caps, by trust. An open (unkeyed) line can be opened by anyone,
/// in any rabbit's name (a MAC is printed under every rabbit): it gets
/// a small share, [`Config::max_per_address`] (32) from one address and
/// [`Config::open_share`] (a quarter of the lines) in all, so that
/// filling even that share takes some eighty addresses, and the other
/// three quarters stay for keyed lines whatever strangers do. A keyed
/// line calls with the id of a key a household holds and must prove the
/// key itself before it is up: one address may hold as many as the
/// server does (a collector's house, a shared IPv4 that hundreds of
/// homes leave through), bounded by [`Config::max_lines`] alone. When
/// the table is full, a keyed call is still admitted ([`KEYED_OVERFLOW`]
/// at most past the ceiling, while open lines are held) and, once its
/// key is proved, an open line makes room for it: the one from the
/// address that holds the most, asked to call again in five minutes.
#[derive(Clone, Debug)]
pub struct Config {
    /// What the rabbits are asked: a PING after this long without a frame.
    pub keepalive_s: u16,
    pub pairing: Pairing,
    /// Lines in all, keyed or not; beyond, calls get a 503 and a pause.
    pub max_lines: usize,
    /// Open lines from one address.
    pub max_per_address: usize,
    /// Open lines in all; None: a quarter of `max_lines`.
    pub max_open_lines: Option<usize>,
    /// Calls an address may make in a burst, and one more per this long.
    pub calls_burst: u32,
    pub calls_every: Duration,
    /// From the WELCOME to the HELLO.
    pub hello_timeout: Duration,
    /// Orders in flight on one line.
    pub max_pending: usize,
    /// Free text in the WELCOME ("clapier 0.7.0").
    pub server: String,
    /// Frames a rabbit may send in a burst on an open line, and how many
    /// more a second; beyond, the line is closed with a BYE asking for a
    /// long pause. Anyone may hold an open line in any MAC's name: what
    /// it says reaches the events every line shares, and the log.
    pub open_burst: u32,
    pub open_per_s: u32,
    /// The same on a keyed line, which is the rabbit's.
    pub keyed_burst: u32,
    pub keyed_per_s: u32,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            keepalive_s: 50,
            pairing: Pairing::FirstContact,
            max_lines: 10_000,
            // open lines: anyone's, in anyone's name (see `Config`)
            max_per_address: 32,
            max_open_lines: None,
            // a power cut puts every rabbit behind it back at once
            calls_burst: 64,
            calls_every: Duration::from_secs(1),
            hello_timeout: Duration::from_secs(15),
            max_pending: 8,
            server: format!("clapier {}", env!("CARGO_PKG_VERSION")),
            open_burst: 40,
            open_per_s: 4,
            keyed_burst: 120,
            keyed_per_s: 20,
        }
    }
}

/// Keyed calls admitted past `max_lines` while each waits for an open
/// line to make room: what a flood of calls naming a known key id (seen
/// on a plain line) can add, at most, for the HELLO's fifteen seconds.
pub const KEYED_OVERFLOW: usize = 64;

impl Config {
    /// Open lines in all.
    pub fn open_share(&self) -> usize {
        self.max_open_lines.unwrap_or(self.max_lines / 4)
    }

    /// How long a line may stay silent before it is taken for dead:
    /// two missed keepalives and some slack for a slow rabbit.
    pub fn silence(&self) -> Duration {
        Duration::from_secs(2 * self.keepalive_s as u64 + 20)
    }
}

/// What the rabbits say, for the server to remember.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Up {
        mac: String,
        peer: SocketAddr,
        keyed: bool,
        version: String,
        /// The line's id ([`LineView::id`]): what binds an order, a
        /// press or a key to this very line.
        id: u64,
        /// What the call came with in its path, opaque here
        /// ([`Admission::via`]).
        via: Option<String>,
        /// The line of the same MAC this one took over, if one was up.
        replaced: Option<LineView>,
    },
    Down {
        mac: String,
        why: String,
    },
    /// The pulse line its PINGs carry (`garenne 0.16.0 up=12s link=4 ...`).
    Pulse {
        mac: String,
        peer: SocketAddr,
        line: String,
    },
    /// An EVENT's text: "button click", "ear 0", "log ...".
    Said {
        mac: String,
        text: String,
    },
    /// A key the rabbit confirmed it keeps.
    Keyed {
        mac: String,
        key_id: String,
    },
    /// A voice the rabbit recorded and sent whole over its keyed line
    /// `id` (`session::voice`): the codec's blocks, at `rate` hertz.
    /// Empty when what came was not what the rabbit said it sent: it
    /// still waits for a word on it.
    Voice {
        mac: String,
        id: u64,
        rate: u16,
        adpcm: Vec<u8>,
    },
}

/// Why a call does not open a line: the HTTP status it gets, and the
/// pause asked of the rabbit when there is one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Malformed(&'static str),
    /// Kept for a later version: today a rabbit with a key the server
    /// does not hold gets an open line, on which it takes nothing but a
    /// claim (docs/line.md).
    Key,
    /// This address calls too often, or holds too many lines: 429.
    TooMany {
        retry_s: u16,
    },
    /// The server is full: 503.
    Busy {
        retry_s: u16,
    },
}

impl Refusal {
    pub fn status(&self) -> u16 {
        match self {
            Refusal::Malformed(_) => 400,
            Refusal::Key => 403,
            Refusal::TooMany { .. } => 429,
            Refusal::Busy { .. } => 503,
        }
    }

    pub fn retry_after(&self) -> Option<u16> {
        match self {
            Refusal::TooMany { retry_s } | Refusal::Busy { retry_s } => Some(*retry_s),
            _ => None,
        }
    }

    pub fn reason(&self) -> &'static str {
        match self {
            Refusal::Malformed(why) => why,
            Refusal::Key => "this clapier does not know that key",
            Refusal::TooMany { .. } => "too many calls from this address",
            Refusal::Busy { .. } => "this clapier is full, call again later",
        }
    }
}

/// Why an order got no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderError {
    /// No line from that rabbit.
    NoLine,
    /// Its line has enough orders in flight.
    Busy,
    /// No answer in time.
    Timeout,
    /// The line closed before the answer came.
    Gone,
}

pub(crate) enum Command {
    Order {
        body: String,
        reply: oneshot::Sender<Result<String, OrderError>>,
    },
    Key(Key),
    Bye {
        retry_s: u16,
        reason: String,
    },
}

/// A line as the rest of the server may see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineView {
    /// This line's own number, never reused while the hub lives: a line
    /// that takes over from another has a new one.
    pub id: u64,
    pub mac: String,
    pub peer: SocketAddr,
    pub since: Instant,
    pub keyed: bool,
    /// The rabbit holds a key this server does not (it was let go, or
    /// claimed again elsewhere): on this open line it takes only a claim.
    pub stale_key: bool,
    pub version: String,
    /// What the call came with in its path ([`Admission::via`]).
    pub via: Option<String>,
    /// The call came inside TLS ([`Admission::tls`]).
    pub tls: bool,
}

struct Line {
    id: u64,
    view: LineView,
    tx: mpsc::Sender<Command>,
}

struct Bucket {
    tokens: f64,
    at: Instant,
}

#[derive(Default)]
struct State {
    lines: HashMap<String, Line>,
    /// Admitted open calls (lines and handshakes) per address.
    per_address: HashMap<IpAddr, usize>,
    /// Admitted calls in all, and the open ones among them.
    admitted: usize,
    admitted_open: usize,
    buckets: HashMap<IpAddr, Bucket>,
}

/// Counters for the record (`/api/status` shows them).
#[derive(Default, Debug)]
pub struct Counters {
    pub calls: AtomicU64,
    pub refused: AtomicU64,
    pub bad_frames: AtomicU64,
    pub events_dropped: AtomicU64,
}

pub struct Hub {
    pub config: Config,
    pub keyring: Arc<dyn Keyring>,
    pub counters: Counters,
    state: Mutex<State>,
    events: mpsc::Sender<Event>,
    next_id: AtomicU64,
}

/// How a line is to be opened, decided at admission.
#[derive(Clone, Debug)]
pub enum Mode {
    /// `offer`: a key to hand over once the line is up (first contact).
    /// `stale`: the rabbit presented a key this server does not hold.
    Open {
        offer: Option<Key>,
        stale: bool,
    },
    Keyed(Key),
}

/// An admitted call: holds its place in the per-address and overall
/// counts until it is dropped, whatever becomes of the line.
pub struct Admission {
    pub(crate) hub: Arc<Hub>,
    pub call: Call,
    pub peer: SocketAddr,
    pub mode: Mode,
    /// Set by the server after [`Hub::admit`]: what the call came with in
    /// its path (clapier: a claim token). The hub carries it to the
    /// line's view and its `Up` event, and reads nothing in it.
    pub via: Option<String>,
    /// Set by the server after [`Hub::admit`]: the call came inside TLS
    /// (its own port for the rabbits). Carried to the line's view.
    pub tls: bool,
}

impl Drop for Admission {
    fn drop(&mut self) {
        let mut s = self.hub.state.lock().expect("hub");
        s.admitted = s.admitted.saturating_sub(1);
        if matches!(self.mode, Mode::Keyed(_)) {
            return;
        }
        s.admitted_open = s.admitted_open.saturating_sub(1);
        let ip = counted(self.peer.ip());
        if let Some(n) = s.per_address.get_mut(&ip) {
            *n -= 1;
            if *n == 0 {
                s.per_address.remove(&ip);
            }
        }
    }
}

/// The address a call is counted under: an IPv6 one cut to its /64, the
/// smallest network a host is given, any address of which it may call
/// from (as the accounts' limits count, `clapier_accounts::limits`).
fn counted(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => IpAddr::V6(Ipv6Addr::from(v6.to_bits() & !(u128::MAX >> 64))),
        v4 => v4,
    }
}

/// A jittered pause, so that the rabbits refused together do not come
/// back together.
fn spread(base_s: u16) -> u16 {
    let mut b = [0u8; 2];
    let _ = getrandom::fill(&mut b);
    base_s + u16::from_be_bytes(b) % base_s.max(1)
}

impl Hub {
    pub fn new(config: Config, keyring: Arc<dyn Keyring>) -> (Arc<Hub>, mpsc::Receiver<Event>) {
        let (events, rx) = mpsc::channel(4096);
        let hub = Arc::new(Hub {
            config,
            keyring,
            counters: Counters::default(),
            state: Mutex::new(State::default()),
            events,
            next_id: AtomicU64::new(1),
        });
        (hub, rx)
    }

    /// Whether `call`, from `peer`, opens a line, and how.
    pub fn admit(self: &Arc<Self>, call: Call, peer: SocketAddr) -> Result<Admission, Refusal> {
        self.counters.calls.fetch_add(1, Ordering::Relaxed);
        let refused = |r: Refusal| {
            self.counters.refused.fetch_add(1, Ordering::Relaxed);
            Err(r)
        };
        let ip = counted(peer.ip());
        {
            let mut s = self.state.lock().expect("hub");
            let now = Instant::now();
            if s.buckets.len() > 65_536 {
                // Forget the addresses that have earned their burst back.
                let full = self.config.calls_burst as f64;
                let every = self.config.calls_every.as_secs_f64();
                s.buckets.retain(|_, b| {
                    b.tokens + now.duration_since(b.at).as_secs_f64() / every < full
                });
            }
            let burst = self.config.calls_burst as f64;
            let every = self.config.calls_every.as_secs_f64();
            let b = s.buckets.entry(ip).or_insert(Bucket {
                tokens: burst,
                at: now,
            });
            b.tokens = (b.tokens + now.duration_since(b.at).as_secs_f64() / every).min(burst);
            b.at = now;
            if b.tokens < 1.0 {
                drop(s);
                return refused(Refusal::TooMany {
                    retry_s: spread(self.config.calls_every.as_secs().max(1) as u16 * 4),
                });
            }
            b.tokens -= 1.0;
        }
        let first_contact = self.config.pairing == Pairing::FirstContact;
        let mode = match (self.keyring.key(&call.mac), &call.key_id) {
            (Some(k), Some(id)) if k.id() == *id => Mode::Keyed(k),
            // owned, and the rabbit without its key: at home it is handed
            // over; hosted it must be claimed again on this very line
            (Some(k), None) => Mode::Open {
                offer: first_contact.then_some(k),
                stale: false,
            },
            (Some(_), Some(_)) | (None, Some(_)) => Mode::Open {
                offer: None,
                stale: true,
            },
            (None, None) => Mode::Open {
                offer: (first_contact && self.keyring.mints()).then(Key::generate),
                stale: false,
            },
        };
        // The caps, by trust (`Config`).
        let mut s = self.state.lock().expect("hub");
        if matches!(mode, Mode::Keyed(_)) {
            let room = s.admitted < self.config.max_lines
                || (s.admitted_open > 0 && s.admitted < self.config.max_lines + KEYED_OVERFLOW);
            if !room {
                drop(s);
                return refused(Refusal::Busy {
                    retry_s: spread(60),
                });
            }
        } else {
            if s.admitted >= self.config.max_lines || s.admitted_open >= self.config.open_share() {
                drop(s);
                return refused(Refusal::Busy {
                    retry_s: spread(60),
                });
            }
            if s.per_address.get(&ip).copied().unwrap_or(0) >= self.config.max_per_address {
                drop(s);
                return refused(Refusal::TooMany {
                    retry_s: spread(60),
                });
            }
            s.admitted_open += 1;
            *s.per_address.entry(ip).or_insert(0) += 1;
        }
        s.admitted += 1;
        drop(s);
        Ok(Admission {
            hub: self.clone(),
            call,
            peer,
            mode,
            via: None,
            tls: false,
        })
    }

    /// The line is up: it takes over from any older line of the same
    /// rabbit (a connection the rabbit gave up on, which the server had
    /// not noticed yet). Returns its id and its command queue.
    /// None when an open line would push a keyed one aside: whoever
    /// calls in a keyed rabbit's name without its key waits.
    pub(crate) fn register(&self, mut view: LineView) -> Option<(u64, mpsc::Receiver<Command>)> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        view.id = id;
        let (tx, rx) = mpsc::channel(16);
        let mac = view.mac.clone();
        let mut s = self.state.lock().expect("hub");
        if !view.keyed && s.lines.get(&mac).is_some_and(|l| l.view.keyed) {
            return None;
        }
        let mut up = Event::Up {
            mac: mac.clone(),
            peer: view.peer,
            keyed: view.keyed,
            version: view.version.clone(),
            id,
            via: view.via.clone(),
            replaced: None,
        };
        // A keyed line, its key proved, past the ceiling: an open line
        // makes room, the one from the address that holds the most.
        let evicted = if view.keyed && s.admitted > self.config.max_lines {
            let s = &mut *s;
            let victim = s
                .lines
                .values()
                .filter(|l| !l.view.keyed && l.view.mac != mac)
                .max_by_key(|l| {
                    (
                        s.per_address
                            .get(&counted(l.view.peer.ip()))
                            .copied()
                            .unwrap_or(0),
                        l.view.since,
                    )
                })
                .map(|l| l.view.mac.clone());
            victim.and_then(|v| s.lines.remove(&v))
        } else {
            None
        };
        // Dropping the old line's queue ends it.
        let old = s.lines.insert(mac, Line { id, view, tx });
        drop(s);
        if let (Event::Up { replaced, .. }, Some(old)) = (&mut up, &old) {
            *replaced = Some(old.view.clone());
        }
        drop(old);
        if let Some(line) = evicted {
            let _ = line.tx.try_send(Command::Bye {
                retry_s: spread(300),
                reason: "room for a keyed line".into(),
            });
            self.emit(Event::Down {
                mac: line.view.mac.clone(),
                why: "made room for a keyed line".into(),
            });
        }
        self.emit(up);
        Some((id, rx))
    }

    pub(crate) fn unregister(&self, mac: &str, id: u64, why: String) {
        let mut s = self.state.lock().expect("hub");
        if s.lines.get(mac).is_some_and(|l| l.id == id) {
            s.lines.remove(mac);
            drop(s);
            self.emit(Event::Down {
                mac: mac.to_string(),
                why,
            });
        }
    }

    pub(crate) fn emit(&self, event: Event) {
        if self.events.try_send(event).is_err() {
            self.counters.events_dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn sender(&self, mac: &str) -> Option<mpsc::Sender<Command>> {
        self.state
            .lock()
            .expect("hub")
            .lines
            .get(mac)
            .map(|l| l.tx.clone())
    }

    /// The queue of `mac`'s line, only while it is line `id`: a line
    /// that took over since is another caller, perhaps not the rabbit.
    fn sender_on(&self, mac: &str, id: u64) -> Option<mpsc::Sender<Command>> {
        self.state
            .lock()
            .expect("hub")
            .lines
            .get(mac)
            .filter(|l| l.id == id)
            .map(|l| l.tx.clone())
    }

    pub fn is_up(&self, mac: &str) -> bool {
        self.state.lock().expect("hub").lines.contains_key(mac)
    }

    pub fn line(&self, mac: &str) -> Option<LineView> {
        self.state
            .lock()
            .expect("hub")
            .lines
            .get(mac)
            .map(|l| l.view.clone())
    }

    pub fn lines(&self) -> Vec<LineView> {
        self.state
            .lock()
            .expect("hub")
            .lines
            .values()
            .map(|l| l.view.clone())
            .collect()
    }

    /// A verb to a rabbit over its line, its answer awaited `within`.
    pub async fn order(
        &self,
        mac: &str,
        verb: &str,
        within: Duration,
    ) -> Result<String, OrderError> {
        let tx = self.sender(mac).ok_or(OrderError::NoLine)?;
        Self::order_by(tx, verb, within).await
    }

    /// The same, over line `id` of `mac` only: `NoLine` once another
    /// line took over. The answer comes back on the line the order went
    /// out on, never on another.
    pub async fn order_on(
        &self,
        mac: &str,
        id: u64,
        verb: &str,
        within: Duration,
    ) -> Result<String, OrderError> {
        let tx = self.sender_on(mac, id).ok_or(OrderError::NoLine)?;
        Self::order_by(tx, verb, within).await
    }

    async fn order_by(
        tx: mpsc::Sender<Command>,
        verb: &str,
        within: Duration,
    ) -> Result<String, OrderError> {
        let (reply, answer) = oneshot::channel();
        tx.try_send(Command::Order {
            body: verb.to_string(),
            reply,
        })
        .map_err(|e| match e {
            mpsc::error::TrySendError::Full(_) => OrderError::Busy,
            mpsc::error::TrySendError::Closed(_) => OrderError::Gone,
        })?;
        match tokio::time::timeout(within, answer).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(OrderError::Gone),
            Err(_) => Err(OrderError::Timeout),
        }
    }

    /// Hands `key` to a rabbit over its line; the keyring is told once
    /// the rabbit confirms it keeps it ([`Event::Keyed`]), and the line
    /// is closed for a keyed call. The claim's seam: called for the
    /// rabbit a person just proved, on the line that proved it.
    pub fn give_key(&self, mac: &str, key: Key) -> Result<(), OrderError> {
        let tx = self.sender(mac).ok_or(OrderError::NoLine)?;
        tx.try_send(Command::Key(key)).map_err(|_| OrderError::Busy)
    }

    /// The same, over line `id` of `mac` only: refused (`NoLine`) once
    /// that line is gone or another took over. What a claim uses: the key
    /// goes to the caller that proved it, never to whoever holds the MAC
    /// at the moment.
    pub fn give_key_on(&self, mac: &str, id: u64, key: Key) -> Result<(), OrderError> {
        let tx = self.sender_on(mac, id).ok_or(OrderError::NoLine)?;
        tx.try_send(Command::Key(key)).map_err(|_| OrderError::Busy)
    }

    /// Every line closed with a BYE asking for a spread-out pause: for
    /// a server going down, so its rabbits do not all call back at once.
    pub async fn bye_all(&self, reason: &str) {
        let senders: Vec<_> = self
            .state
            .lock()
            .expect("hub")
            .lines
            .values()
            .map(|l| l.tx.clone())
            .collect();
        for tx in senders {
            let _ = tx.try_send(Command::Bye {
                retry_s: spread(30),
                reason: reason.to_string(),
            });
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
}
