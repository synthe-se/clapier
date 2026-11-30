//! The audit trail: who did what sensitive thing, when, from where. One
//! JSON object per line in `audit.jsonl`, beside the state file; kept a
//! year (`RETENTION`), pruned at start and once a day. When an account
//! is deleted its lines lose the address they came from and the account
//! they name.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::Mutex;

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

pub struct Audit {
    /// `None`: kept in memory (tests, a burrow without a state folder).
    path: Option<PathBuf>,
    memory: Mutex<Vec<Entry>>,
}

impl Audit {
    pub fn memory() -> Self {
        Self {
            path: None,
            memory: Mutex::new(Vec::new()),
        }
    }

    pub fn at(path: PathBuf) -> Self {
        Self {
            path: Some(path),
            memory: Mutex::new(Vec::new()),
        }
    }

    /// One line more. A trail that cannot be written is said in the log
    /// by the caller's tracing, never a reason to refuse the action.
    pub fn record(&self, entry: Entry) -> std::io::Result<()> {
        let mut memory = self.memory.lock().expect("audit lock");
        let Some(path) = &self.path else {
            memory.push(entry);
            return Ok(());
        };
        let line = serde_json::to_string(&entry).map_err(std::io::Error::other)?;
        let mut file = open_append(path)?;
        writeln!(file, "{line}")
    }

    /// Every line, oldest first.
    pub fn entries(&self) -> Vec<Entry> {
        let memory = self.memory.lock().expect("audit lock");
        let Some(path) = &self.path else {
            return memory.clone();
        };
        let Ok(file) = std::fs::File::open(path) else {
            return Vec::new();
        };
        std::io::BufReader::new(file)
            .lines()
            .map_while(Result::ok)
            .filter_map(|l| serde_json::from_str(&l).ok())
            .collect()
    }

    /// Rewrites the trail through `keep`, which may change or drop lines.
    fn rewrite(&self, mut keep: impl FnMut(Entry) -> Option<Entry>) -> std::io::Result<()> {
        let mut memory = self.memory.lock().expect("audit lock");
        let Some(path) = &self.path else {
            *memory = memory.drain(..).filter_map(keep).collect();
            return Ok(());
        };
        let Ok(file) = std::fs::File::open(path) else {
            return Ok(());
        };
        let kept: Vec<String> = std::io::BufReader::new(file)
            .lines()
            .map_while(Result::ok)
            .filter_map(|l| serde_json::from_str::<Entry>(&l).ok())
            .filter_map(&mut keep)
            .filter_map(|e| serde_json::to_string(&e).ok())
            .collect();
        let tmp = path.with_extension("jsonl.tmp");
        {
            let mut out = create_private(&tmp)?;
            for line in kept {
                writeln!(out, "{line}")?;
            }
            out.sync_all()?;
        }
        std::fs::rename(tmp, path)
    }

    /// Drops what is older than the retention.
    pub fn prune(&self) -> std::io::Result<()> {
        let horizon = now().saturating_sub(RETENTION);
        self.rewrite(|e| (e.at >= horizon).then_some(e))
    }

    /// An account deleted: its lines stay (what happened, when), without
    /// the account nor the address.
    pub fn forget_account(&self, id: &Id) -> std::io::Result<()> {
        self.rewrite(|mut e| {
            if e.account.as_ref() == Some(id) {
                e.account = None;
                e.ip = None;
            }
            Some(e)
        })
    }
}

#[cfg(unix)]
fn create_private(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn create_private(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    std::fs::File::create(path)
}

#[cfg(unix)]
fn open_append(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn open_append(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trail_keeps_a_year_and_forgets_on_demand() {
        let dir = tempfile::tempdir().unwrap();
        let audit = Audit::at(dir.path().join("audit.jsonl"));
        let me = Id::new();
        audit
            .record(Entry::new("signin.ok").account(&me).ip("192.0.2.1"))
            .unwrap();
        let mut old = Entry::new("signin.ok");
        old.at = 1;
        audit.record(old).unwrap();
        assert_eq!(audit.entries().len(), 2);
        audit.prune().unwrap();
        assert_eq!(audit.entries().len(), 1);
        audit.forget_account(&me).unwrap();
        let left = audit.entries();
        assert_eq!(left[0].action, "signin.ok");
        assert_eq!(left[0].account, None);
        assert_eq!(left[0].ip, None);
    }
}
