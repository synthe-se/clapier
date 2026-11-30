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
//! Everything here works on [`Data`], one value kept whole in a JSON
//! file by [`store::Store`]: each change is made under one lock and
//! written before it is answered.

pub mod audit;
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

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Data {
    /// The shape of this document (`store::VERSION`).
    pub version: u32,
    #[serde(default)]
    pub accounts: Vec<Account>,
    #[serde(default)]
    pub households: Vec<Household>,
    #[serde(default)]
    pub rabbits: Vec<Ownership>,
    #[serde(default)]
    pub invitations: Vec<Invitation>,
    #[serde(default)]
    pub sessions: Vec<Session>,
    #[serde(default)]
    pub tokens: Vec<Token>,
}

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

fn same_login(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

impl Data {
    pub fn account(&self, id: &Id) -> Option<&Account> {
        self.accounts.iter().find(|a| &a.id == id)
    }

    pub fn account_mut(&mut self, id: &Id) -> Option<&mut Account> {
        self.accounts.iter_mut().find(|a| &a.id == id)
    }

    pub fn by_login(&self, login: &str) -> Option<&Account> {
        self.accounts.iter().find(|a| same_login(&a.login, login))
    }

    pub fn by_handle(&self, handle: &uuid::Uuid) -> Option<&Account> {
        self.accounts.iter().find(|a| &a.handle == handle)
    }

    /// The account a verified address belongs to.
    pub fn by_email(&self, address: &str) -> Option<&Account> {
        self.accounts.iter().find(|a| {
            a.email
                .as_ref()
                .is_some_and(|e| e.verified && e.address.eq_ignore_ascii_case(address))
        })
    }

    /// A new account. The first one runs the clapier.
    pub fn create_account(&mut self, login: &str) -> Result<Id, Refusal> {
        let login = vet_login(login)?;
        if self.by_login(&login).is_some() {
            return Err("login_taken");
        }
        let id = Id::new();
        let admin = self.accounts.is_empty();
        self.accounts.push(Account {
            id: id.clone(),
            login,
            created: now(),
            admin,
            handle: uuid::Builder::from_random_bytes(secret::random::<16>()).into_uuid(),
            password: None,
            passkeys: Vec::new(),
            recovery: Vec::new(),
            email: None,
            locale: default_locale(),
        });
        Ok(id)
    }

    /// Whether `account` can still get in once `without` is gone: a
    /// passkey left, or a password where passwords are allowed.
    pub fn has_way_in(&self, account: &Id, passwords: bool, without: Option<&Id>) -> bool {
        self.account(account).is_some_and(|a| {
            a.passkeys.iter().any(|p| Some(&p.id) != without) || (passwords && a.password.is_some())
        })
    }

    /// The credential already belongs to an account (the spec's "MUST
    /// assert it was not registered before").
    pub fn passkey_taken(&self, cred: &webauthn_rs::prelude::CredentialID) -> bool {
        self.accounts
            .iter()
            .flat_map(|a| &a.passkeys)
            .any(|p| p.key.cred_id() == cred)
    }

    pub fn household(&self, id: &Id) -> Option<&Household> {
        self.households.iter().find(|h| &h.id == id)
    }

    pub fn household_mut(&mut self, id: &Id) -> Option<&mut Household> {
        self.households.iter_mut().find(|h| &h.id == id)
    }

    pub fn create_household(&mut self, name: &str, owner: &Id) -> Id {
        let id = Id::new();
        self.households.push(Household {
            id: id.clone(),
            name: vet_household_name(name).unwrap_or_else(|_| "Clapier".to_string()),
            created: now(),
            members: vec![Membership {
                account: owner.clone(),
                role: Role::Owner,
                since: now(),
            }],
        });
        id
    }

    pub fn role(&self, account: &Id, household: &Id) -> Option<Role> {
        self.household(household)?
            .members
            .iter()
            .find(|m| &m.account == account)
            .map(|m| m.role)
    }

    /// The households `account` belongs to, with its role in each.
    pub fn households_of(&self, account: &Id) -> Vec<(&Household, Role)> {
        self.households
            .iter()
            .filter_map(|h| {
                h.members
                    .iter()
                    .find(|m| &m.account == account)
                    .map(|m| (h, m.role))
            })
            .collect()
    }

    pub fn ownership(&self, mac: &str) -> Option<&Ownership> {
        self.rabbits.iter().find(|r| r.mac == mac)
    }

    /// The rabbit, when `account` may see and drive it: owned by one of
    /// its households. Anything else, owned by others or by nobody, is
    /// the same `None`.
    pub fn rabbit_for(&self, account: &Id, mac: &str) -> Option<&Ownership> {
        self.ownership(mac)
            .filter(|o| self.role(account, &o.household).is_some())
    }

    /// Every rabbit `account` may see and drive.
    pub fn rabbits_of(&self, account: &Id) -> Vec<&Ownership> {
        self.rabbits
            .iter()
            .filter(|o| self.role(account, &o.household).is_some())
            .collect()
    }

    /// A household's rabbits.
    pub fn rabbits_in(&self, household: &Id) -> Vec<&Ownership> {
        self.rabbits
            .iter()
            .filter(|o| &o.household == household)
            .collect()
    }

    /// The household a rabbit belongs to, for the file service.
    pub fn household_of(&self, mac: &str) -> Option<&Id> {
        self.ownership(mac).map(|o| &o.household)
    }

    /// A rabbit nobody owned becomes `household`'s, with a new key.
    pub fn claim(
        &mut self,
        mac: &str,
        household: &Id,
        by: Option<&Id>,
    ) -> Result<&Ownership, Refusal> {
        if self.household(household).is_none() {
            return Err("unknown_household");
        }
        if self.ownership(mac).is_some() {
            return Err("claim_taken");
        }
        self.rabbits.push(Ownership {
            mac: mac.to_string(),
            household: household.clone(),
            claimed: now(),
            claimed_by: by.cloned(),
            key: RabbitKey::issue(),
        });
        Ok(self.rabbits.last().expect("just pushed"))
    }

    /// A rabbit let go: owned by nobody, its key destroyed.
    pub fn release(&mut self, mac: &str) -> Option<Ownership> {
        let i = self.rabbits.iter().position(|o| o.mac == mac)?;
        Some(self.rabbits.remove(i))
    }

    /// The key a rabbit proves itself with: what the transport looks up.
    pub fn rabbit_key(&self, mac: &str) -> Option<&RabbitKey> {
        self.ownership(mac).map(|o| &o.key)
    }

    /// The rabbit a key belongs to, by the key's public id.
    pub fn rabbit_by_key(&self, key_id: &Id) -> Option<&Ownership> {
        self.rabbits.iter().find(|o| &o.key.id == key_id)
    }

    /// A link that lets someone into `household` (or onto this clapier).
    /// Returns the token, shown once.
    pub fn invite(&mut self, household: Option<&Id>, by: &Id) -> (String, &Invitation) {
        let (token, hash) = secret::token();
        self.invitations.push(Invitation {
            id: Id::new(),
            hash,
            household: household.cloned(),
            by: by.clone(),
            created: now(),
            expires: now() + INVITATION_TTL,
        });
        (token, self.invitations.last().expect("just pushed"))
    }

    pub fn invitation(&self, token: &str) -> Option<&Invitation> {
        let hash = secret::digest(token);
        let at = now();
        self.invitations
            .iter()
            .find(|i| secret::same(&i.hash, &hash) && i.expires > at)
    }

    /// Uses an invitation: `account` joins the household it opens (as a
    /// member), or gets a household of its own for one to this clapier.
    pub fn accept(&mut self, token: &str, account: &Id, own_name: &str) -> Result<Id, Refusal> {
        let invitation = self
            .invitation(token)
            .cloned()
            .ok_or("invitation_unknown")?;
        self.invitations.retain(|i| i.id != invitation.id);
        match invitation.household {
            Some(household) => {
                let h = self.household_mut(&household).ok_or("invitation_unknown")?;
                if !h.members.iter().any(|m| &m.account == account) {
                    h.members.push(Membership {
                        account: account.clone(),
                        role: Role::Member,
                        since: now(),
                    });
                }
                Ok(household)
            }
            None => Ok(self.create_household(own_name, account)),
        }
    }

    /// Changes a member's role. A household keeps an owner.
    pub fn set_role(&mut self, household: &Id, account: &Id, role: Role) -> Result<(), Refusal> {
        let h = self.household_mut(household).ok_or("unknown_household")?;
        let owners = h.members.iter().filter(|m| m.role == Role::Owner).count();
        let m = h
            .members
            .iter_mut()
            .find(|m| &m.account == account)
            .ok_or("unknown_member")?;
        if m.role == Role::Owner && role == Role::Member && owners == 1 {
            return Err("last_owner");
        }
        m.role = role;
        Ok(())
    }

    /// `account` leaves `household` (or is removed from it). The last
    /// owner cannot leave others behind without an owner; the last member
    /// leaving takes the household with them.
    pub fn leave(&mut self, household: &Id, account: &Id) -> Result<Removed, Refusal> {
        let h = self.household(household).ok_or("unknown_household")?;
        let me = h
            .members
            .iter()
            .find(|m| &m.account == account)
            .ok_or("unknown_member")?;
        let owners = h.members.iter().filter(|m| m.role == Role::Owner).count();
        if h.members.len() == 1 {
            return Ok(self.delete_household(household));
        }
        if me.role == Role::Owner && owners == 1 {
            return Err("last_owner");
        }
        let h = self.household_mut(household).expect("just found");
        h.members.retain(|m| &m.account != account);
        Ok(Removed::default())
    }

    /// A household gone: its rabbits let go, its invitations void.
    pub fn delete_household(&mut self, household: &Id) -> Removed {
        let rabbits: Vec<String> = self
            .rabbits
            .iter()
            .filter(|o| &o.household == household)
            .map(|o| o.mac.clone())
            .collect();
        self.rabbits.retain(|o| &o.household != household);
        self.invitations
            .retain(|i| i.household.as_ref() != Some(household));
        self.households.retain(|h| &h.id != household);
        Removed {
            households: vec![household.clone()],
            rabbits,
        }
    }

    /// An account deleted, with what only it held: the households it is
    /// alone in (and their rabbits), its sessions, links and invitations.
    /// Refused while it is the last owner of a household others are in:
    /// they would be left with nobody to run it.
    pub fn delete_account(&mut self, account: &Id) -> Result<Removed, Refusal> {
        for (h, role) in self.households_of(account) {
            let owners = h.members.iter().filter(|m| m.role == Role::Owner).count();
            if role == Role::Owner && owners == 1 && h.members.len() > 1 {
                return Err("household_has_members");
            }
        }
        let mut removed = Removed::default();
        let mine: Vec<Id> = self
            .households_of(account)
            .into_iter()
            .map(|(h, _)| h.id.clone())
            .collect();
        for household in mine {
            let gone = self.leave(&household, account)?;
            removed.households.extend(gone.households);
            removed.rabbits.extend(gone.rabbits);
        }
        self.sessions.retain(|s| &s.account != account);
        self.tokens.retain(|t| &t.account != account);
        self.invitations.retain(|i| &i.by != account);
        for o in &mut self.rabbits {
            if o.claimed_by.as_ref() == Some(account) {
                o.claimed_by = None;
            }
        }
        self.accounts.retain(|a| &a.id != account);
        Ok(removed)
    }

    /// A new session for `account`; returns the token for the cookie.
    pub fn open_session(
        &mut self,
        account: &Id,
        kind: SessionKind,
        ip: Option<String>,
        agent: Option<String>,
    ) -> (String, &Session) {
        let (token, hash) = secret::token();
        let at = now();
        self.sessions.push(Session {
            id: Id::new(),
            hash,
            account: account.clone(),
            kind,
            created: at,
            seen: at,
            ip,
            agent,
        });
        (token, self.sessions.last().expect("just pushed"))
    }

    /// The live session a cookie's token opens.
    pub fn session(&self, token: &str) -> Option<&Session> {
        let hash = secret::digest(token);
        let at = now();
        self.sessions
            .iter()
            .find(|s| secret::same(&s.hash, &hash))
            .filter(|s| s.alive(at))
    }

    pub fn close_session(&mut self, id: &Id) {
        self.sessions.retain(|s| &s.id != id);
    }

    /// Signs `account` out everywhere, but for `keep`.
    pub fn close_sessions(&mut self, account: &Id, keep: Option<&Id>) {
        self.sessions
            .retain(|s| &s.account != account || Some(&s.id) == keep);
    }

    /// A single-use link for `account`; returns its token.
    pub fn issue_token(&mut self, account: &Id, purpose: Purpose) -> String {
        let ttl = match purpose {
            Purpose::Verify { .. } => VERIFY_TTL,
            Purpose::Recover => RECOVER_TTL,
        };
        // one live link of a kind per account: the newest
        self.tokens.retain(|t| {
            &t.account != account
                || std::mem::discriminant(&t.purpose) != std::mem::discriminant(&purpose)
        });
        let (token, hash) = secret::token();
        self.tokens.push(Token {
            hash,
            account: account.clone(),
            purpose,
            expires: now() + ttl,
        });
        token
    }

    /// Uses a link: it is gone whether it was still good or not.
    pub fn take_token(&mut self, token: &str) -> Option<Token> {
        let hash = secret::digest(token);
        let i = self
            .tokens
            .iter()
            .position(|t| secret::same(&t.hash, &hash))?;
        let t = self.tokens.remove(i);
        (t.expires > now()).then_some(t)
    }

    /// Uses one of `account`'s recovery codes: true when it was one, and
    /// it is no more.
    pub fn take_recovery_code(&mut self, account: &Id, typed: &str) -> bool {
        let hash = secret::digest(&secret::normalize_code(typed));
        let Some(a) = self.account_mut(account) else {
            return false;
        };
        let before = a.recovery.len();
        a.recovery.retain(|kept| !secret::same(kept, &hash));
        a.recovery.len() < before
    }

    /// Forgets what has expired: sessions, links, invitations.
    pub fn prune(&mut self) -> bool {
        let at = now();
        let before = (
            self.sessions.len(),
            self.tokens.len(),
            self.invitations.len(),
        );
        self.sessions.retain(|s| s.alive(at));
        self.tokens.retain(|t| t.expires > at);
        self.invitations.retain(|i| i.expires > at);
        before
            != (
                self.sessions.len(),
                self.tokens.len(),
                self.invitations.len(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_households() -> (Data, Id, Id, Id, Id) {
        let mut d = Data::default();
        let lea = d.create_account("Léa").unwrap();
        let tom = d.create_account("Tom").unwrap();
        let h1 = d.create_household("Chez Léa", &lea);
        let h2 = d.create_household("Chez Tom", &tom);
        (d, lea, tom, h1, h2)
    }

    #[test]
    fn logins_are_unique_whatever_their_case() {
        let mut d = Data::default();
        let first = d.create_account(" Léa ").unwrap();
        assert!(
            d.account(&first).unwrap().admin,
            "the first account runs the clapier"
        );
        assert_eq!(d.create_account("LÉA"), Err("login_taken"));
        let second = d.create_account("Tom").unwrap();
        assert!(!d.account(&second).unwrap().admin);
        assert_eq!(vet_login("x"), Err("login_length"));
        assert_eq!(vet_login("a\tb"), Err("login_chars"));
    }

    #[test]
    fn a_rabbit_is_seen_by_its_household_only() {
        let (mut d, lea, tom, h1, _) = two_households();
        d.claim("0019db000001", &h1, Some(&lea)).unwrap();
        assert!(d.rabbit_for(&lea, "0019db000001").is_some());
        assert!(d.rabbit_for(&tom, "0019db000001").is_none());
        assert_eq!(d.rabbits_of(&tom).len(), 0);
        assert_eq!(
            d.claim("0019db000001", &h1, Some(&lea)).unwrap_err(),
            "claim_taken"
        );
        // a member Léa invites sees it too
        let (token, _) = d.invite(Some(&h1), &lea);
        d.accept(&token, &tom, "Tom").unwrap();
        assert!(d.rabbit_for(&tom, "0019db000001").is_some());
        assert!(d.invitation(&token).is_none(), "an invitation is used once");
    }

    #[test]
    fn a_rabbit_let_go_loses_its_key() {
        let (mut d, lea, _, h1, h2) = two_households();
        let key = d
            .claim("0019db000001", &h1, Some(&lea))
            .unwrap()
            .key
            .clone();
        assert_eq!(key.secret.len(), 64);
        assert_eq!(d.rabbit_by_key(&key.id).unwrap().mac, "0019db000001");
        d.release("0019db000001").unwrap();
        assert!(d.rabbit_key("0019db000001").is_none());
        let again = d.claim("0019db000001", &h2, None).unwrap().key.clone();
        assert_ne!(again.secret, key.secret, "a new owner, a new key");
    }

    #[test]
    fn a_household_keeps_an_owner() {
        let (mut d, lea, tom, h1, _) = two_households();
        let (token, _) = d.invite(Some(&h1), &lea);
        d.accept(&token, &tom, "Tom").unwrap();
        assert_eq!(d.set_role(&h1, &lea, Role::Member), Err("last_owner"));
        assert_eq!(d.leave(&h1, &lea).unwrap_err(), "last_owner");
        assert_eq!(d.delete_account(&lea).unwrap_err(), "household_has_members");
        d.set_role(&h1, &tom, Role::Owner).unwrap();
        d.leave(&h1, &lea).unwrap();
        assert_eq!(d.role(&tom, &h1), Some(Role::Owner));
    }

    #[test]
    fn deleting_an_account_takes_what_only_it_held() {
        let (mut d, lea, tom, h1, h2) = two_households();
        d.claim("0019db000001", &h1, Some(&lea)).unwrap();
        d.claim("0019db000002", &h2, Some(&tom)).unwrap();
        d.open_session(&lea, SessionKind::Full, None, None);
        d.issue_token(&lea, Purpose::Recover);
        let removed = d.delete_account(&lea).unwrap();
        assert_eq!(removed.households, vec![h1]);
        assert_eq!(removed.rabbits, vec!["0019db000001".to_string()]);
        assert!(d.account(&lea).is_none());
        assert!(d.sessions.is_empty() && d.tokens.is_empty());
        assert!(
            d.ownership("0019db000002").is_some(),
            "Tom's rabbit stays his"
        );
    }

    #[test]
    fn sessions_open_and_close() {
        let (mut d, lea, _, _, _) = two_households();
        let (token, s) = d.open_session(&lea, SessionKind::Full, None, None);
        let id = s.id.clone();
        assert_eq!(d.session(&token).unwrap().account, lea);
        assert!(d.session("not a token").is_none());
        let (other, _) = d.open_session(&lea, SessionKind::Full, None, None);
        d.close_sessions(&lea, Some(&id));
        assert!(d.session(&token).is_some());
        assert!(d.session(&other).is_none());
        let mut old = d.sessions[0].clone();
        old.seen = old.seen.saturating_sub(SESSION_IDLE + 1);
        assert!(!old.alive(now()), "a session unused a month is over");
    }

    #[test]
    fn links_and_codes_are_single_use() {
        let (mut d, lea, _, _, _) = two_households();
        let first = d.issue_token(&lea, Purpose::Recover);
        let second = d.issue_token(&lea, Purpose::Recover);
        assert!(d.take_token(&first).is_none(), "the newest link only");
        assert_eq!(d.take_token(&second).unwrap().account, lea);
        assert!(d.take_token(&second).is_none(), "used once");
        let (shown, kept) = secret::recovery_codes();
        d.account_mut(&lea).unwrap().recovery = kept;
        assert!(d.take_recovery_code(&lea, &shown[0]));
        assert!(!d.take_recovery_code(&lea, &shown[0]), "a code serves once");
        assert!(d.take_recovery_code(&lea, &shown[1].to_uppercase()));
    }

    #[test]
    fn addresses_are_vetted() {
        assert_eq!(
            vet_email(" lea@example.org ").as_deref(),
            Ok("lea@example.org")
        );
        for bad in [
            "lea",
            "lea@",
            "@example.org",
            "lea@example",
            "a b@example.org",
            "a@b@c.org",
        ] {
            assert!(vet_email(bad).is_err(), "{bad}");
        }
    }
}
