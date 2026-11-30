//! The terrier: the line a rabbit opens to its clapier and keeps open,
//! the server's half. The protocol's reference is `docs/terrier.md`;
//! garenne's half is `garenne/terrier.mtl`.
//!
//! A home router lets nothing in: the rabbit calls, with an HTTP
//! request upgraded to `terrier/1` on the port its bytecode comes from,
//! and the server keeps the connection. Over it go the verbs the LAN's
//! control port takes, and come back their answers, the rabbit's
//! pulses, events and log lines.
//!
//! - [`call`] validates the request that opens a line;
//! - [`Hub`] admits calls (rates, ceilings, keys), keeps the lines by
//!   MAC and is the one door to them ([`Hub::order`]);
//! - [`line::serve`] runs one line;
//! - [`frame`] and [`auth`] are the wire, pure;
//! - [`Keyring`] is where keys live: the accounts' seam.

pub mod auth;
pub mod call;
pub mod frame;
pub mod hub;
pub mod keyring;
pub mod line;

pub use auth::Key;
pub use call::{Call, PATH, PROTOCOL};
pub use hub::{Admission, Config, Event, Hub, LineView, OrderError, Pairing, Refusal};
pub use keyring::{DirKeyring, Keyring, MemKeyring};
