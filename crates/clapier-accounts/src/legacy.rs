//! The state as the first accounts kept it: one JSON document,
//! `state/clapier.json`. Read once, to be imported into the database
//! (`store::Store::open`), then set aside as `clapier.json.imported`.

use serde::{Deserialize, Serialize};

use crate::{Account, Household, Invitation, Ownership, Session, Token};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Data {
    /// The shape of the document: 1, the only one there was.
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

impl Data {
    /// The document as it was written: anything else is not one.
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        let data: Data = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if data.version > 1 {
            return Err(format!("a JSON state of shape {}, unknown", data.version));
        }
        Ok(data)
    }
}
