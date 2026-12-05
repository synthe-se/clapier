//! One line, the server's half: from the WELCOME to the last frame.
//!
//! The rabbit is a 33 MHz VM with a stop-and-wait TCP: the server never
//! sends it more than one order at a time per verb asked, never more
//! than [`Config::max_pending`](crate::Config) in flight, and holds
//! nothing for it beyond one frame being read and the orders awaiting
//! their answers.

use std::collections::HashMap;
use std::time::Instant;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::oneshot;
use tokio::time::{Duration, sleep_until, timeout};

use crate::auth::{Dir, Key, Session, nonce};
use crate::frame::{self, Auth, FLAG_TAGGED, Frame, Header, Kind, MAX_BODY, MAX_FRAME, Welcome};
use crate::hub::{Admission, Command, Event, LineView, Mode, OrderError};

const VERSION: u8 = 1;
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// Whether a HELLO (`garenne 0.18.0 tag=all`) says the rabbit tags every
/// frame it sends.
pub fn tags_all(hello: &[u8]) -> bool {
    std::str::from_utf8(hello).is_ok_and(|h| h.split(' ').skip(2).any(|w| w == "tag=all"))
}

/// Text from the rabbit, made fit to log and keep: valid UTF-8, no
/// control characters, bounded.
pub fn plain_text(b: &[u8]) -> String {
    String::from_utf8_lossy(&b[..b.len().min(MAX_BODY)])
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

struct Wire<S> {
    stream: S,
    buf: Vec<u8>,
    tx_seq: u16,
    rx_seq: u16,
    session: Option<Session>,
}

#[derive(Debug)]
enum Fault {
    Closed,
    Io(std::io::Error),
    Silent,
    Protocol(&'static str),
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fault::Closed => write!(f, "closed by the rabbit"),
            Fault::Io(e) => write!(f, "{e}"),
            Fault::Silent => write!(f, "silent"),
            Fault::Protocol(why) => write!(f, "{why}"),
        }
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> Wire<S> {
    /// One frame out: numbered, tagged on a keyed line (the server tags
    /// everything it sends there; the rabbit checks what carries
    /// authority).
    async fn send(&mut self, kind: Kind, refn: u16, body: &[u8]) -> Result<u16, Fault> {
        let body = &body[..body.len().min(MAX_BODY)];
        self.tx_seq = self.tx_seq.wrapping_add(1);
        let header = Header {
            kind: kind as u8,
            flags: if self.session.is_some() {
                FLAG_TAGGED
            } else {
                0
            },
            len: body.len() as u16,
            seq: self.tx_seq,
            refn,
        };
        let hb = header.to_bytes();
        let tag = self
            .session
            .as_ref()
            .map(|s| s.tag(Dir::FromServer, &hb, body));
        let bytes = frame::encode(&header, body, tag.as_ref());
        match timeout(WRITE_TIMEOUT, self.stream.write_all(&bytes)).await {
            Ok(Ok(())) => Ok(self.tx_seq),
            Ok(Err(e)) => Err(Fault::Io(e)),
            Err(_) => Err(Fault::Silent),
        }
    }

    /// The next frame in, checked: its number follows the last, and its
    /// tag (when it has one) verifies. Whether an untagged frame is
    /// acceptable is the caller's to say.
    async fn recv(&mut self) -> Result<Frame, Fault> {
        loop {
            match frame::split(&self.buf) {
                Err(_) => return Err(Fault::Protocol("malformed frame")),
                Ok(Some((f, n))) => {
                    self.buf.drain(..n);
                    if f.header.seq != self.rx_seq.wrapping_add(1) {
                        return Err(Fault::Protocol("frame out of sequence"));
                    }
                    self.rx_seq = f.header.seq;
                    if let (Some(tag), Some(s)) = (&f.tag, &self.session)
                        && !s.verify(Dir::FromRabbit, &f.header.to_bytes(), &f.body, tag)
                    {
                        return Err(Fault::Protocol("frame that does not verify"));
                    }
                    if f.tag.is_some() && self.session.is_none() {
                        return Err(Fault::Protocol("tagged frame on an open line"));
                    }
                    return Ok(f);
                }
                Ok(None) => {}
            }
            let mut chunk = [0u8; 1024];
            let n = self.stream.read(&mut chunk).await.map_err(Fault::Io)?;
            if n == 0 {
                return Err(Fault::Closed);
            }
            self.buf.extend_from_slice(&chunk[..n]);
            debug_assert!(self.buf.len() <= MAX_FRAME + chunk.len());
        }
    }
}

/// What a line may say: a bucket of frames, refilled every second.
struct Chatter {
    tokens: f64,
    burst: f64,
    per_s: f64,
    at: Instant,
}

impl Chatter {
    fn new(burst: u32, per_s: u32) -> Self {
        Chatter {
            tokens: burst as f64,
            burst: burst as f64,
            per_s: per_s as f64,
            at: Instant::now(),
        }
    }

    fn take(&mut self) -> bool {
        let now = Instant::now();
        self.tokens =
            (self.tokens + now.duration_since(self.at).as_secs_f64() * self.per_s).min(self.burst);
        self.at = now;
        if self.tokens < 1.0 {
            return false;
        }
        self.tokens -= 1.0;
        true
    }
}

/// A voice the rabbit records while its head is held (garenne's
/// `talk.mtl`), sent as it comes in VOICE frames, each a part and its
/// bytes: BEGIN (the format, 1 for the codec's IMA ADPCM in 256-byte
/// blocks, and the rate), DATA (the blocks, in order), END (how many
/// bytes were sent, four bytes: all came or nothing is kept), CANCEL.
/// On a keyed line only; kept in memory up to [`MAX`](voice::MAX), ten
/// seconds, and handed over whole.
pub mod voice {
    pub const BEGIN: u8 = 1;
    pub const DATA: u8 = 2;
    pub const END: u8 = 3;
    pub const CANCEL: u8 = 4;
    pub const IMA_ADPCM: u8 = 1;
    /// 159 blocks of 256 bytes: ten seconds at 8 kHz.
    pub const MAX: usize = 40_704;
}

/// The voice a line is in the middle of.
struct Voice {
    rate: u16,
    bytes: Vec<u8>,
}

/// Runs the line to its end. `stream` is the upgraded connection.
pub async fn serve<S: AsyncRead + AsyncWrite + Unpin>(stream: S, adm: Admission) {
    let hub = adm.hub.clone();
    let mac = adm.call.mac.clone();
    let keyed = matches!(adm.mode, Mode::Keyed(_));
    let ns = nonce();
    let session = match &adm.mode {
        Mode::Keyed(k) => Some(k.session(&adm.call.mac_bytes, &adm.call.nonce, &ns)),
        Mode::Open { .. } => None,
    };
    let (offer, stale) = match &adm.mode {
        Mode::Open { offer, stale } => (offer.clone(), *stale),
        Mode::Keyed(_) => (None, false),
    };
    let mut wire = Wire {
        stream,
        buf: Vec::with_capacity(MAX_FRAME),
        tx_seq: 0,
        rx_seq: 0,
        session,
    };
    let welcome = Welcome {
        version: VERSION,
        auth: if keyed { Auth::Keyed } else { Auth::Open },
        keepalive_s: hub.config.keepalive_s,
        nonce: ns,
        server: hub.config.server.clone(),
    };
    if wire
        .send(Kind::Welcome, 0, &welcome.to_bytes())
        .await
        .is_err()
    {
        return;
    }
    // The HELLO, first and in time, tagged on a keyed line: until then
    // the caller is nobody.
    // A garenne on lapin 0.2 tags every frame (its HMAC is native, the
    // cost that kept it to the HELLO is gone) and says so in its HELLO,
    // which its tag vouches for: from it, an untagged frame ends the line.
    // An older garenne says nothing and is held to the HELLO alone.
    let all_tagged = match timeout(hub.config.hello_timeout, wire.recv()).await {
        Ok(Ok(f)) if f.header.kind == Kind::Hello as u8 && (f.tag.is_some() || !keyed) => {
            keyed && tags_all(&f.body)
        }
        _ => {
            hub.counters
                .bad_frames
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return;
        }
    };
    let view = LineView {
        id: 0,
        via: adm.via.clone(),
        tls: adm.tls,
        mac: mac.clone(),
        peer: adm.peer,
        since: Instant::now(),
        keyed,
        stale_key: stale,
        version: adm.call.version.clone(),
    };
    let Some((id, mut commands)) = hub.register(view) else {
        let _ = wire
            .send(
                Kind::Bye,
                0,
                &frame::bye_body(600, "this rabbit's line is held by its key"),
            )
            .await;
        return;
    };
    tracing::info!(
        "🐰 {mac} line up from {} ({}, garenne {})",
        adm.peer,
        if keyed { "keyed" } else { "open" },
        adm.call.version
    );

    // An unkeyed rabbit, a server that trusts first contact: its key.
    let mut offered: Option<(u16, Key)> = None;
    if let Some(k) = offer {
        match wire.send(Kind::Key, 0, &k.0).await {
            Ok(seq) => offered = Some((seq, k)),
            Err(_) => {
                hub.unregister(&mac, id, "write failed".into());
                return;
            }
        }
    }

    let mut pending: HashMap<u16, oneshot::Sender<Result<String, OrderError>>> = HashMap::new();
    let mut chatter = if keyed {
        Chatter::new(hub.config.keyed_burst, hub.config.keyed_per_s)
    } else {
        Chatter::new(hub.config.open_burst, hub.config.open_per_s)
    };
    let silence = hub.config.silence();
    let mut deadline = tokio::time::Instant::now() + silence;
    let mut said: Option<Voice> = None;
    let why: String = loop {
        tokio::select! {
            frame = wire.recv() => {
                let f = match frame {
                    Ok(f) => f,
                    Err(fault) => {
                        if matches!(fault, Fault::Protocol(_)) {
                            hub.counters.bad_frames.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        }
                        break fault.to_string();
                    }
                };
                deadline = tokio::time::Instant::now() + silence;
                if !chatter.take() {
                    hub.counters.bad_frames.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let _ = wire.send(Kind::Bye, 0, &frame::bye_body(600, "too many frames")).await;
                    break "too many frames".into();
                }
                if all_tagged && f.tag.is_none() {
                    hub.counters.bad_frames.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    break "an untagged frame from a rabbit that tags them all".to_string();
                }
                match Kind::from_u8(f.header.kind) {
                    Some(Kind::Answer) => {
                        if let Some((seq, k)) = &offered
                            && f.header.refn == *seq
                        {
                            let said = plain_text(&f.body);
                            if said.eq_ignore_ascii_case(&format!("ok key {}", k.id())) {
                                match hub.keyring.store(&mac, k) {
                                    Ok(()) => {
                                        hub.emit(Event::Keyed { mac: mac.clone(), key_id: k.id() });
                                        let _ = wire.send(Kind::Bye, 0, &frame::bye_body(1, "keyed, call again")).await;
                                        break "keyed".into();
                                    }
                                    Err(e) => tracing::warn!("{mac}: key not kept: {e}"),
                                }
                            }
                            offered = None;
                        } else if let Some(reply) = pending.remove(&f.header.refn) {
                            let _ = reply.send(Ok(plain_text(&f.body)));
                        }
                    }
                    Some(Kind::Ping) => {
                        if !f.body.is_empty() {
                            hub.emit(Event::Pulse { mac: mac.clone(), peer: adm.peer, line: plain_text(&f.body) });
                        }
                        if let Err(e) = wire.send(Kind::Pong, f.header.seq, b"").await {
                            break e.to_string();
                        }
                    }
                    Some(Kind::Event) => {
                        hub.emit(Event::Said { mac: mac.clone(), text: plain_text(&f.body) });
                    }
                    // a voice, on the rabbit's own line; on an open one,
                    // anyone's, nothing of it is kept
                    Some(Kind::Voice) if keyed => match f.body.split_first() {
                        Some((&voice::BEGIN, [voice::IMA_ADPCM, hi, lo, ..])) => {
                            said = Some(Voice { rate: u16::from_be_bytes([*hi, *lo]), bytes: Vec::new() });
                        }
                        Some((&voice::DATA, blocks)) => match &mut said {
                            Some(v) if v.bytes.len() + blocks.len() <= voice::MAX => v.bytes.extend_from_slice(blocks),
                            // more than a rabbit records: not kept
                            _ => said = None,
                        },
                        Some((&voice::END, total)) => {
                            let sent = total.get(..4).map(|t| u32::from_be_bytes([t[0], t[1], t[2], t[3]]) as usize);
                            let (rate, adpcm) = match said.take() {
                                Some(v) if Some(v.bytes.len()) == sent => (v.rate, v.bytes),
                                other => (other.map_or(0, |v| v.rate), Vec::new()),
                            };
                            hub.emit(Event::Voice { mac: mac.clone(), id, rate, adpcm });
                        }
                        _ => said = None,
                    },
                    Some(Kind::Voice) => {}
                    Some(Kind::Bye) => break format!("bye: {}", plain_text(f.body.get(2..).unwrap_or_default())),
                    Some(Kind::Hello) | Some(Kind::Welcome) | Some(Kind::Order) | Some(Kind::Key) => {
                        hub.counters.bad_frames.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        break "a frame the rabbit does not send".into();
                    }
                    // PONG, and what a later version may add.
                    Some(Kind::Pong) | None => {}
                }
            }
            command = commands.recv() => {
                match command {
                    None => break "replaced by a newer line".into(),
                    Some(Command::Order { body, reply }) => {
                        if pending.len() >= hub.config.max_pending {
                            let _ = reply.send(Err(OrderError::Busy));
                            continue;
                        }
                        pending.retain(|_, r| !r.is_closed());
                        match wire.send(Kind::Order, 0, body.as_bytes()).await {
                            Ok(seq) => { pending.insert(seq, reply); }
                            Err(e) => { let _ = reply.send(Err(OrderError::Gone)); break e.to_string(); }
                        }
                    }
                    Some(Command::Key(k)) => {
                        match wire.send(Kind::Key, 0, &k.0).await {
                            Ok(seq) => offered = Some((seq, k)),
                            Err(e) => break e.to_string(),
                        }
                    }
                    Some(Command::Bye { retry_s, reason }) => {
                        let _ = wire.send(Kind::Bye, 0, &frame::bye_body(retry_s, &reason)).await;
                        break format!("bye: {reason}");
                    }
                }
            }
            _ = sleep_until(deadline) => break "silent".into(),
        }
    };
    for (_, reply) in pending {
        let _ = reply.send(Err(OrderError::Gone));
    }
    let _ = wire.stream.shutdown().await;
    tracing::info!("🐰 {mac} line down: {why}");
    hub.unregister(&mac, id, why);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hello_says_whether_every_frame_is_tagged() {
        assert!(tags_all(b"garenne 0.18.0 tag=all"));
        assert!(!tags_all(b"garenne 0.17.0"));
        assert!(!tags_all(b"garenne tag=all"), "after the version only");
        assert!(!tags_all(b"garenne 0.18.0 tag=allx"));
        assert!(!tags_all(&[0xff, b' ', b't']));
    }

    #[test]
    fn what_a_rabbit_says_is_made_plain() {
        assert_eq!(plain_text(b"button click"), "button click");
        assert_eq!(plain_text(b"log a\r\nb\x1b[31m"), "log a  b [31m");
        assert_eq!(plain_text(&[0xff, 0xfe, b'x']), "\u{fffd}\u{fffd}x");
        assert_eq!(plain_text(&vec![b'a'; 5000]).len(), MAX_BODY);
    }
}
