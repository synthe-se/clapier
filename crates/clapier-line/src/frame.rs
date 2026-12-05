//! The frame, both ways: an 8-byte header, a body of at most
//! [`MAX_BODY`] bytes, and a 16-byte tag when the header says so.
//!
//! ```text
//! 0  type   1 byte
//! 1  flags  1 byte    bit 0: a tag follows the body
//! 2  len    2 bytes   body length, big-endian, 0..=1024
//! 4  seq    2 bytes   this frame's number in its direction, from 1
//! 6  ref    2 bytes   the number of the frame this one answers, 0 if none
//! 8  body   len bytes
//!    tag    16 bytes  when flagged (auth.rs)
//! ```

/// The largest body either side sends or takes.
pub const MAX_BODY: usize = 1024;
pub const HEADER: usize = 8;
pub const TAG: usize = 16;
/// A whole frame at its largest: what a reader ever needs to hold.
pub const MAX_FRAME: usize = HEADER + MAX_BODY + TAG;
pub const FLAG_TAGGED: u8 = 1;

/// The frame types of version 1. A receiver ignores a type it does not
/// know (once its tag, if any, is checked): later versions may add some.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    /// Server, first frame: version, auth, keepalive, server nonce.
    Welcome = 1,
    /// Rabbit, first frame: who speaks (tagged on a keyed line).
    Hello = 2,
    /// Server: a verb, as the control port takes it.
    Order = 3,
    /// Rabbit: the verb's reply, `ref` naming the order.
    Answer = 4,
    /// Rabbit: something happened ("button click", "log ...").
    Event = 5,
    /// Either: are you there (the rabbit's carry its pulse line).
    Ping = 6,
    /// Either: yes, `ref` naming the ping.
    Pong = 7,
    /// Either: closing; 2 bytes of seconds before calling again, a reason.
    Bye = 8,
    /// Server: the rabbit's key, 32 bytes.
    Key = 9,
    /// Rabbit, on a keyed line: a part of a voice it records
    /// (`session::voice`).
    Voice = 10,
}

impl Kind {
    pub fn from_u8(v: u8) -> Option<Kind> {
        Some(match v {
            1 => Kind::Welcome,
            2 => Kind::Hello,
            3 => Kind::Order,
            4 => Kind::Answer,
            5 => Kind::Event,
            6 => Kind::Ping,
            7 => Kind::Pong,
            8 => Kind::Bye,
            9 => Kind::Key,
            10 => Kind::Voice,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub kind: u8,
    pub flags: u8,
    pub len: u16,
    pub seq: u16,
    pub refn: u16,
}

impl Header {
    pub fn tagged(&self) -> bool {
        self.flags & FLAG_TAGGED != 0
    }

    /// The whole frame's length, header and tag included.
    pub fn frame_len(&self) -> usize {
        HEADER + self.len as usize + if self.tagged() { TAG } else { 0 }
    }

    pub fn to_bytes(&self) -> [u8; HEADER] {
        let mut h = [0u8; HEADER];
        h[0] = self.kind;
        h[1] = self.flags;
        h[2..4].copy_from_slice(&self.len.to_be_bytes());
        h[4..6].copy_from_slice(&self.seq.to_be_bytes());
        h[6..8].copy_from_slice(&self.refn.to_be_bytes());
        h
    }

    pub fn parse(b: &[u8]) -> Option<Header> {
        let b: &[u8; HEADER] = b.get(..HEADER)?.try_into().ok()?;
        Some(Header {
            kind: b[0],
            flags: b[1],
            len: u16::from_be_bytes([b[2], b[3]]),
            seq: u16::from_be_bytes([b[4], b[5]]),
            refn: u16::from_be_bytes([b[6], b[7]]),
        })
    }
}

/// A frame as read off the line: its header bytes kept as they came,
/// since the tag covers them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub header: Header,
    pub body: Vec<u8>,
    pub tag: Option<[u8; TAG]>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Malformed {
    /// The header announces a body over [`MAX_BODY`].
    TooLong(u16),
    /// Flags this version does not define.
    Flags(u8),
}

/// Splits one frame off the front of `buf`: `Ok(None)` while it is not
/// all there, the frame and its length once it is.
pub fn split(buf: &[u8]) -> Result<Option<(Frame, usize)>, Malformed> {
    let Some(header) = Header::parse(buf) else {
        return Ok(None);
    };
    if header.len as usize > MAX_BODY {
        return Err(Malformed::TooLong(header.len));
    }
    if header.flags & !FLAG_TAGGED != 0 {
        return Err(Malformed::Flags(header.flags));
    }
    let n = header.frame_len();
    if buf.len() < n {
        return Ok(None);
    }
    let body_end = HEADER + header.len as usize;
    let body = buf[HEADER..body_end].to_vec();
    let tag = header
        .tagged()
        .then(|| buf[body_end..n].try_into().expect("tag length"));
    Ok(Some((Frame { header, body, tag }, n)))
}

/// The bytes of a frame; `tag` is computed by the caller over the
/// header and body (auth.rs) and appended when given.
pub fn encode(header: &Header, body: &[u8], tag: Option<&[u8; TAG]>) -> Vec<u8> {
    let mut out = Vec::with_capacity(header.frame_len());
    out.extend_from_slice(&header.to_bytes());
    out.extend_from_slice(body);
    if let Some(tag) = tag {
        out.extend_from_slice(tag);
    }
    out
}

/// The body of a WELCOME.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Welcome {
    pub version: u8,
    pub auth: Auth,
    pub keepalive_s: u16,
    pub nonce: [u8; 8],
    /// Free text: who answers ("clapier 0.7.0").
    pub server: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Auth {
    /// Nothing is tagged: the line is as open as the LAN's control port.
    Open = 0,
    /// Both sides proved the rabbit's key; frames carrying authority
    /// are tagged.
    Keyed = 1,
}

impl Welcome {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = vec![self.version, self.auth as u8];
        b.extend_from_slice(&self.keepalive_s.to_be_bytes());
        b.extend_from_slice(&self.nonce);
        b.extend_from_slice(self.server.as_bytes());
        b
    }
}

/// The body of a BYE: seconds before calling again (0: the rabbit's
/// own backoff), and a reason.
pub fn bye_body(retry_s: u16, reason: &str) -> Vec<u8> {
    let mut b = retry_s.to_be_bytes().to_vec();
    b.extend_from_slice(reason.as_bytes());
    b.truncate(MAX_BODY);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_round_trips() {
        let h = Header {
            kind: 3,
            flags: 1,
            len: 12,
            seq: 2,
            refn: 7,
        };
        assert_eq!(h.to_bytes(), [3, 1, 0, 12, 0, 2, 0, 7]);
        assert_eq!(Header::parse(&h.to_bytes()), Some(h));
        assert_eq!(h.frame_len(), 8 + 12 + 16);
    }

    #[test]
    fn a_frame_waits_for_its_last_byte() {
        let h = Header {
            kind: 4,
            flags: 0,
            len: 2,
            seq: 1,
            refn: 1,
        };
        let f = encode(&h, b"ok", None);
        for cut in 0..f.len() {
            assert_eq!(split(&f[..cut]), Ok(None), "{cut}");
        }
        let (frame, n) = split(&f).unwrap().unwrap();
        assert_eq!(n, f.len());
        assert_eq!(frame.body, b"ok");
        assert_eq!(frame.tag, None);
    }

    #[test]
    fn a_frame_too_long_is_refused_from_its_header() {
        let h = [3u8, 0, 0x04, 0x01, 0, 1, 0, 0];
        assert_eq!(split(&h), Err(Malformed::TooLong(1025)));
        assert_eq!(split(&[3u8, 2, 0, 0, 0, 1, 0, 0]), Err(Malformed::Flags(2)));
    }
}
