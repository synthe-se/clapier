//! Who may see and drive which rabbit: accounts, households, the rabbits
//! a household owns, and what lets a person in. Data only - the HTTP
//! side (cookies, ceremonies, mail) lives in the `clapier` binary.
//!
//! The shape, in one paragraph: a person has an **account**; an account
//! belongs to one or several **households** (as their owner, or as a
//! member an owner invited); a **rabbit** is owned by one household,
//! which every member sees and drives, and nobody else; a household is
//! the unit relations will be made between later (ear pairing, messages
//! between friends: households agreeing, never imposed). A rabbit owned
//! has a **key** of its own, issued when it is claimed, for the rabbit
//! to prove itself with once its firmware can.
//!
//! These are the types; [`store`] keeps them in SQLite and is where every
//! rule about them is applied, one transaction per change.

pub mod audit;
pub mod legacy;
pub mod limits;
pub mod secret;
pub mod store;

use serde::{Deserialize, Serialize};

/// Seconds since the Unix epoch.
pub type Unix = u64;

pub fn now() -> Unix {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// An opaque identifier: 16 hex characters, 64 random bits.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Id(String);

impl Id {
    pub fn new() -> Self {
        Self(secret::hex(&secret::random::<8>()))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    /// An id as received: the right shape, or nothing.
    pub fn parse(raw: &str) -> Option<Self> {
        (raw.len() == 16
            && raw
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
        .then(|| Self(raw.to_string()))
    }
}

impl Default for Id {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for Id {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A refusal, as a stable code the web app words itself.
pub type Refusal = &'static str;

/// How long a session lasts unused, and at most.
pub const SESSION_IDLE: Unix = 30 * 24 * 3600;
pub const SESSION_MAX: Unix = 365 * 24 * 3600;
/// A recovery session: just long enough to add a new way in.
pub const RECOVERY_SESSION: Unix = 15 * 60;
/// An invitation link, unused.
pub const INVITATION_TTL: Unix = 7 * 24 * 3600;
/// A link sent by mail: to check an address, or to recover.
pub const VERIFY_TTL: Unix = 24 * 3600;
pub const RECOVER_TTL: Unix = 30 * 60;
/// An account whose address must be verified (a hosted clapier) and never
/// was: removed with what it holds after two days.
pub const UNVERIFIED_TTL: Unix = 48 * 3600;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Account {
    pub id: Id,
    /// What the person signs in with and is shown as: a name, unique on
    /// this clapier whatever its case.
    pub login: String,
    pub created: Unix,
    /// Runs this clapier: the first account. Sees the requests no rabbit
    /// signed and invites people to the clapier itself.
    #[serde(default)]
    pub admin: bool,
    /// The WebAuthn user handle: random, never the login (it is stored
    /// in the person's authenticators).
    pub handle: uuid::Uuid,
    /// An Argon2id PHC string; `None` for an account without a password.
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub passkeys: Vec<PasskeyEntry>,
    /// Digests of the recovery codes not used yet.
    #[serde(default)]
    pub recovery: Vec<String>,
    #[serde(default)]
    pub email: Option<Email>,
    /// The language mail to this person is written in: `fr` or `en`.
    #[serde(default = "default_locale")]
    pub locale: String,
}

fn default_locale() -> String {
    "fr".to_string()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PasskeyEntry {
    pub id: Id,
    /// What the person called it ("Pixel de Léa"), or the default.
    pub name: String,
    pub added: Unix,
    #[serde(default)]
    pub used: Option<Unix>,
    /// The credential as the relying party keeps it: its id, public key,
    /// counter and backup flags.
    pub key: webauthn_rs::prelude::Passkey,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Email {
    pub address: String,
    /// Proven by a link sent to it.
    pub verified: bool,
    pub since: Unix,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Invites and removes members, lets the household's rabbits go.
    Owner,
    /// Sees and drives the household's rabbits, adds sounds.
    Member,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Household {
    pub id: Id,
    pub name: String,
    pub created: Unix,
    pub members: Vec<Membership>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Membership {
    pub account: Id,
    pub role: Role,
    pub since: Unix,
}

/// A rabbit a household owns. Rabbits nobody owns are not listed: the
/// fleet knows them from the wire.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ownership {
    /// 12 lowercase hex characters.
    pub mac: String,
    pub household: Id,
    pub claimed: Unix,
    /// Who proved having it at hand; `None` for a rabbit taken over at
    /// the first launch of an existing burrow.
    #[serde(default)]
    pub claimed_by: Option<Id>,
    pub key: RabbitKey,
}

/// The rabbit's own secret, issued when it is claimed and destroyed when
/// it is let go. 256 bits, kept whole: the rabbit will prove itself by
/// computing with it (an HMAC over a challenge), which the server must be
/// able to check. Nothing consumes it yet; see docs/accounts.md.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RabbitKey {
    /// A short public name for the key (16 hex), to say which one.
    pub id: Id,
    /// 64 hex characters.
    pub secret: String,
    pub issued: Unix,
}

impl RabbitKey {
    pub fn issue() -> Self {
        Self {
            id: Id::new(),
            secret: secret::hex(&secret::random::<32>()),
            issued: now(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Invitation {
    pub id: Id,
    /// The digest of the link's token.
    pub hash: String,
    /// The household it lets into; `None` invites to this clapier, with
    /// a household of one's own (an instance that registers by
    /// invitation only).
    pub household: Option<Id>,
    pub by: Id,
    pub created: Unix,
    pub expires: Unix,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SessionKind {
    /// Signed in.
    Full,
    /// Came back through a recovery code or link: may only add a new way
    /// in, for a quarter of an hour.
    Recovery,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    /// A public name for the session (shown, revoked by it).
    pub id: Id,
    /// The digest of the cookie's token.
    pub hash: String,
    pub account: Id,
    pub kind: SessionKind,
    pub created: Unix,
    pub seen: Unix,
    /// Where it was opened from, and with what (a short user agent).
    #[serde(default)]
    pub ip: Option<String>,
    #[serde(default)]
    pub agent: Option<String>,
}

impl Session {
    pub fn alive(&self, at: Unix) -> bool {
        match self.kind {
            SessionKind::Full => at < self.created + SESSION_MAX && at < self.seen + SESSION_IDLE,
            SessionKind::Recovery => at < self.created + RECOVERY_SESSION,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Purpose {
    /// Proves the person reads this address.
    Verify { address: String },
    /// Opens a recovery session.
    Recover,
}

/// A link sent by mail: single use, short-lived, kept as a digest.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Token {
    pub hash: String,
    pub account: Id,
    pub purpose: Purpose,
    pub expires: Unix,
}

/// What deleting something took with it, for the caller to remove on
/// disk (household files, rabbits' burrows) and to say.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Removed {
    pub households: Vec<Id>,
    pub rabbits: Vec<String>,
}

/// A login as typed, made fit to keep: trimmed, 2 to 64 characters, one
/// line.
pub fn vet_login(raw: &str) -> Result<String, Refusal> {
    let login = raw.trim();
    let n = login.chars().count();
    if !(2..=64).contains(&n) {
        return Err("login_length");
    }
    if login.chars().any(char::is_control) {
        return Err("login_chars");
    }
    Ok(login.to_string())
}

/// A password long enough to resist guessing, short enough not to make
/// hashing a weapon. No composition rules (NIST SP 800-63B).
pub fn vet_password(raw: &str) -> Result<(), Refusal> {
    let n = raw.chars().count();
    if n < 10 {
        return Err("password_short");
    }
    if raw.len() > 256 {
        return Err("password_long");
    }
    Ok(())
}

/// An address as typed: one `@`, something on each side, no spaces.
/// Whether it is real is for the link sent to it to say.
pub fn vet_email(raw: &str) -> Result<String, Refusal> {
    let address = raw.trim();
    let ok = address.len() <= 254
        && address.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
        })
        && address.matches('@').count() == 1
        && !address.chars().any(|c| {
            c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | ',' | ';' | '"')
        });
    ok.then(|| address.to_string()).ok_or("email_shape")
}

/// A household's name as typed: like a rabbit's, a short line.
pub fn vet_household_name(raw: &str) -> Result<String, Refusal> {
    let name = raw.trim();
    let n = name.chars().count();
    if !(1..=48).contains(&n) {
        return Err("household_name_length");
    }
    if name.chars().any(char::is_control) {
        return Err("household_name_chars");
    }
    Ok(name.to_string())
}

/// A new household's name until its owner gives it one, in their language: « La maisonnée de
/// Léa », "Léa’s household" (an invitation then reads "Léa invites you to join Léa’s
/// household", not "… to join Léa"). A login too long for it is the name by itself.
pub fn default_household_name(login: &str, locale: &str) -> String {
    let login = login.trim();
    let named = if locale.starts_with("fr") {
        format!("La maisonnée de {login}")
    } else {
        format!("{login}’s household")
    };
    if named.chars().count() <= 48 {
        named
    } else {
        login.chars().take(48).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::default_household_name;

    #[test]
    fn a_household_is_named_after_its_owner_in_their_language() {
        assert_eq!(default_household_name("Léa", "fr"), "La maisonnée de Léa");
        assert_eq!(default_household_name("Léa", "en"), "Léa’s household");
        let long = "x".repeat(60);
        assert_eq!(default_household_name(&long, "en").chars().count(), 48);
        assert!(super::vet_household_name(&default_household_name(&long, "fr")).is_ok());
    }
}
