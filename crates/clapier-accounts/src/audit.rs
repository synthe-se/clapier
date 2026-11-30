//! The audit trail: who did what sensitive thing, when, from where. Kept
//! in the `audit` table beside the accounts (`store::Store::audit`), a
//! year (`RETENTION`), pruned at start and every hour. When an account is
//! deleted its lines lose the account they name and the address they came
//! from.

use serde::{Deserialize, Serialize};

use crate::{Id, Unix, now};

/// How long a line is kept: a year, in seconds.
pub const RETENTION: Unix = 365 * 24 * 3600;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Entry {
    pub at: Unix,
    /// What happened, as a dotted name: `signin.ok`, `rabbit.claimed`.
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub household: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rabbit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ip: Option<String>,
}

impl Entry {
    pub fn new(action: &str) -> Self {
        Self {
            at: now(),
            action: action.to_string(),
            account: None,
            household: None,
            rabbit: None,
            ip: None,
        }
    }
    pub fn account(mut self, id: &Id) -> Self {
        self.account = Some(id.clone());
        self
    }
    pub fn household(mut self, id: &Id) -> Self {
        self.household = Some(id.clone());
        self
    }
    pub fn rabbit(mut self, mac: &str) -> Self {
        self.rabbit = Some(mac.to_string());
        self
    }
    pub fn ip(mut self, ip: impl ToString) -> Self {
        self.ip = Some(ip.to_string());
        self
    }
}
