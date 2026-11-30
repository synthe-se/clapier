//! Passkeys: the relying party (kanidm's `webauthn-rs`) and the
//! ceremonies under way. The relying-party id and the one origin a
//! ceremony may come from are the configured public origin's, nothing
//! taken from a request; user verification is required; registration
//! asks the authenticator for a discoverable credential, so that signing
//! in needs no name typed.
//!
//! A ceremony's state stays here, in memory, under a random id handed to
//! the page: it serves once (taken out when finished, whatever the
//! outcome) and for five minutes at most. A replayed answer finds no
//! ceremony; one for another origin or relying party fails the library's
//! checks; a signature counter that goes backwards is refused there too.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use clapier_accounts::{Id, secret};
use webauthn_rs::prelude::*;

/// How long a ceremony may take.
pub const CEREMONY_TTL: Duration = Duration::from_secs(300);

/// Why a registration is under way.
#[derive(Clone, Debug)]
pub enum Why {
    /// The first account of a new clapier.
    Setup { login: String, locale: String },
    /// A new account (by invitation, or where registration is open).
    Register {
        login: String,
        locale: String,
        invitation: Option<String>,
        email: Option<String>,
    },
    /// One more passkey for a signed-in account.
    Add { account: Id },
    /// A new way in after a recovery: replaces the others.
    Recover { account: Id, session: Id },
}

enum Pending {
    Register {
        state: PasskeyRegistration,
        handle: Uuid,
        why: Why,
    },
    SignIn {
        state: DiscoverableAuthentication,
    },
}

pub struct Passkeys {
    pub webauthn: Webauthn,
    pub origin: String,
    pending: Mutex<HashMap<String, (Instant, Pending)>>,
}

#[allow(clippy::large_enum_variant)] // one at a time, moved once
pub enum Finished {
    Registered {
        key: Passkey,
        handle: Uuid,
        why: Why,
    },
    SignedIn {
        handle: Uuid,
        result: AuthenticationResult,
    },
}

impl Passkeys {
    /// The relying party for `origin` (`https://clapier.example`, or
    /// `http://localhost:8080` on one's own machine). `None` with the
    /// reason when passkeys cannot work there.
    pub fn new(origin: &str) -> Result<Self, String> {
        let url = Url::parse(origin).map_err(|e| format!("{origin}: {e}"))?;
        let host = url
            .host_str()
            .ok_or_else(|| format!("{origin}: no host"))?
            .to_string();
        if host.parse::<std::net::IpAddr>().is_ok() || host.starts_with('[') {
            return Err(format!("{origin}: passkeys need a name, not an address"));
        }
        if url.scheme() != "https" && host != "localhost" {
            return Err(format!("{origin}: passkeys need HTTPS (or localhost)"));
        }
        let webauthn = WebauthnBuilder::new(&host, &url)
            .map_err(|e| format!("{origin}: {e}"))?
            .rp_name("Clapier")
            .timeout(CEREMONY_TTL)
            .build()
            .map_err(|e| format!("{origin}: {e}"))?;
        Ok(Self {
            webauthn,
            origin: url.origin().ascii_serialization(),
            pending: Mutex::new(HashMap::new()),
        })
    }

    fn keep(&self, pending: Pending) -> String {
        let id = secret::hex(&secret::random::<16>());
        let mut map = self.pending.lock().expect("ceremonies lock");
        map.retain(|_, (at, _)| at.elapsed() < CEREMONY_TTL);
        // a bounded memory: ceremonies nobody finishes do not pile up
        if map.len() > 10_000 {
            map.clear();
        }
        map.insert(id.clone(), (Instant::now(), pending));
        id
    }

    fn take(&self, id: &str) -> Option<Pending> {
        let (at, pending) = self.pending.lock().expect("ceremonies lock").remove(id)?;
        (at.elapsed() < CEREMONY_TTL).then_some(pending)
    }

    /// Starts a registration: the options for `navigator.credentials.create`.
    pub fn start_register(
        &self,
        handle: Uuid,
        login: &str,
        exclude: Vec<CredentialID>,
        why: Why,
    ) -> Result<(String, CreationChallengeResponse), WebauthnError> {
        let (mut options, state) =
            self.webauthn
                .start_passkey_registration(handle, login, login, Some(exclude))?;
        // a discoverable credential: signing in later needs no name typed
        if let Some(sel) = options.public_key.authenticator_selection.as_mut() {
            sel.require_resident_key = true;
            sel.resident_key = Some(webauthn_rs_proto::ResidentKeyRequirement::Required);
        }
        let id = self.keep(Pending::Register { state, handle, why });
        Ok((id, options))
    }

    /// Starts a sign-in with whatever passkey the person picks.
    pub fn start_sign_in(&self) -> Result<(String, RequestChallengeResponse), WebauthnError> {
        let (mut options, state) = self.webauthn.start_discoverable_authentication()?;
        // a button, not the autofill: the page asks when the person does
        options.mediation = None;
        let id = self.keep(Pending::SignIn { state });
        Ok((id, options))
    }

    pub fn finish_register(
        &self,
        id: &str,
        answer: &RegisterPublicKeyCredential,
    ) -> Result<Finished, &'static str> {
        match self.take(id) {
            Some(Pending::Register { state, handle, why }) => self
                .webauthn
                .finish_passkey_registration(answer, &state)
                .map(|key| Finished::Registered { key, handle, why })
                .map_err(|_| "passkey_refused"),
            _ => Err("ceremony_unknown"),
        }
    }

    /// The user handle and credential id a sign-in's answer names, to
    /// look its credential up; nothing is trusted from it yet.
    pub fn identify(&self, answer: &PublicKeyCredential) -> Option<(Uuid, Vec<u8>)> {
        self.webauthn
            .identify_discoverable_authentication(answer)
            .ok()
            .map(|(handle, cred)| (handle, cred.to_vec()))
    }

    /// Checks a sign-in's answer against `key`, the credential its
    /// identification led to. The ceremony is spent whatever the outcome.
    pub fn finish_sign_in(
        &self,
        id: &str,
        answer: &PublicKeyCredential,
        key: Option<Passkey>,
    ) -> Result<Finished, &'static str> {
        let Some(Pending::SignIn { state }) = self.take(id) else {
            return Err("ceremony_unknown");
        };
        let (handle, _) = self
            .webauthn
            .identify_discoverable_authentication(answer)
            .map_err(|_| "passkey_refused")?;
        let key = key.ok_or("passkey_unknown")?;
        self.webauthn
            .finish_discoverable_authentication_v2(answer, state, &key)
            .map(|result| Finished::SignedIn { handle, result })
            .map_err(|_| "passkey_refused")
    }
}
