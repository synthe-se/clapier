//! Where [`Data`] lives: one JSON document, `clapier.json`, in the state
//! folder (`<overlay>/state/` unless told otherwise), with the audit
//! trail beside it. Every change is made under one lock, then the whole
//! document is written to a temporary file, flushed to the disk and
//! renamed over the old one: a crash leaves the old state or the new,
//! never half of one. The folder and its files are readable by the
//! server's user only.
//!
//! A document carries its shape's `version`. An older one is brought up
//! to date at start ([`migrate`]), after a copy of it is kept as
//! `clapier.json.v<N>`; a newer one (a downgrade) stops the server
//! rather than being misread.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::{Data, Refusal};

/// The shape this build reads and writes.
pub const VERSION: u32 = 1;
pub const FILE: &str = "clapier.json";

pub struct Store {
    /// `None`: kept in memory only (tests).
    path: Option<PathBuf>,
    data: Mutex<Data>,
}

/// Why a change was not kept.
#[derive(Debug, PartialEq, Eq)]
pub enum Fail {
    /// The change made no sense (a stable code).
    Refused(Refusal),
    /// It made sense, but the disk would not keep it.
    Disk,
}

impl From<Refusal> for Fail {
    fn from(code: Refusal) -> Self {
        Fail::Refused(code)
    }
}

#[derive(Debug)]
pub enum OpenError {
    Io(std::io::Error),
    Unreadable(String),
    Newer(u32),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::Io(e) => write!(f, "{e}"),
            OpenError::Unreadable(e) => write!(f, "not a state this clapier can read: {e}"),
            OpenError::Newer(v) => write!(
                f,
                "written by a newer clapier (shape {v}, this one reads {VERSION}): run that one, or restore a backup"
            ),
        }
    }
}

impl std::error::Error for OpenError {}

/// Brings a document of any older shape to [`VERSION`]. Each step is one
/// `match` arm, from N to N+1; there is only the first shape so far.
pub fn migrate(mut doc: serde_json::Value) -> Result<Data, OpenError> {
    let version = doc
        .get("version")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0) as u32;
    if version > VERSION {
        return Err(OpenError::Newer(version));
    }
    let mut at = version;
    while at < VERSION {
        doc = match at {
            // 0: a document without a version is an empty one
            0 => serde_json::json!({ "version": 1 }),
            _ => unreachable!("every older shape has its step"),
        };
        at += 1;
    }
    serde_json::from_value(doc).map_err(|e| OpenError::Unreadable(e.to_string()))
}

impl Store {
    pub fn memory() -> Self {
        Self {
            path: None,
            data: Mutex::new(Data {
                version: VERSION,
                ..Data::default()
            }),
        }
    }

    /// Opens the state in `dir`, making the folder (private) if needed.
    pub fn open(dir: &Path) -> Result<Self, OpenError> {
        make_private_dir(dir).map_err(OpenError::Io)?;
        let path = dir.join(FILE);
        let data = match std::fs::read(&path) {
            Ok(bytes) => {
                let doc: serde_json::Value = serde_json::from_slice(&bytes)
                    .map_err(|e| OpenError::Unreadable(e.to_string()))?;
                let version = doc.get("version").and_then(serde_json::Value::as_u64);
                let data = migrate(doc)?;
                if version != Some(u64::from(VERSION)) {
                    let keep = dir.join(format!("{FILE}.v{}", version.unwrap_or(0)));
                    std::fs::write(&keep, &bytes).map_err(OpenError::Io)?;
                    write_atomic(&path, &data).map_err(OpenError::Io)?;
                }
                data
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Data {
                version: VERSION,
                ..Data::default()
            },
            Err(e) => return Err(OpenError::Io(e)),
        };
        Ok(Self {
            path: Some(path),
            data: Mutex::new(data),
        })
    }

    /// Where the state is kept, if on disk.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// A look at the state, under the lock.
    pub fn read<R>(&self, f: impl FnOnce(&Data) -> R) -> R {
        f(&self.data.lock().expect("state lock"))
    }

    /// A change, kept on disk before it is answered. A change refused, or
    /// one the disk would not take, leaves the state as it was.
    pub fn write<R>(&self, f: impl FnOnce(&mut Data) -> Result<R, Refusal>) -> Result<R, Fail> {
        let mut data = self.data.lock().expect("state lock");
        let mut next = data.clone();
        let out = f(&mut next)?;
        if let Some(path) = &self.path
            && write_atomic(path, &next).is_err()
        {
            return Err(Fail::Disk);
        }
        *data = next;
        Ok(out)
    }

    /// A change only worth keeping if it lands (a session's last use):
    /// made in memory, written along with the next change or now if
    /// `flush`.
    pub fn touch(&self, f: impl FnOnce(&mut Data), flush: bool) {
        let mut data = self.data.lock().expect("state lock");
        f(&mut data);
        if flush && let Some(path) = &self.path {
            let _ = write_atomic(path, &data);
        }
    }
}

fn write_atomic(path: &Path, data: &Data) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(data).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    {
        use std::io::Write;
        let mut f = create_private(&tmp)?;
        f.write_all(&bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    if let Some(dir) = path.parent()
        && let Ok(d) = std::fs::File::open(dir)
    {
        let _ = d.sync_all();
    }
    Ok(())
}

#[cfg(unix)]
fn create_private(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
fn create_private(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::File::create(path)
}

#[cfg(unix)]
fn make_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    if !dir.exists() {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
    }
    let mut perms = std::fs::metadata(dir)?.permissions();
    if perms.mode() & 0o077 != 0 {
        perms.set_mode(0o700);
        std::fs::set_permissions(dir, perms)?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn make_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_kept_across_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        let store = Store::open(&state).unwrap();
        let id = store.write(|d| d.create_account("Léa")).unwrap();
        drop(store);
        let again = Store::open(&state).unwrap();
        assert_eq!(
            again
                .read(|d| d.account(&id).map(|a| a.login.clone()))
                .as_deref(),
            Some("Léa")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&state), 0o700);
            assert_eq!(mode(&state.join(FILE)), 0o600);
        }
    }

    #[test]
    fn a_refused_change_leaves_nothing() {
        let store = Store::memory();
        store.write(|d| d.create_account("Léa")).unwrap();
        let refused = store.write(|d| {
            d.create_account("Tom")?;
            d.create_account("léa")
        });
        assert_eq!(refused, Err(Fail::Refused("login_taken")));
        assert_eq!(
            store.read(|d| d.accounts.len()),
            1,
            "Tom went with the refusal"
        );
    }

    #[test]
    fn older_shapes_are_brought_up_and_newer_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(FILE), "{}").unwrap();
        let store = Store::open(dir.path()).unwrap();
        assert_eq!(store.read(|d| d.version), VERSION);
        assert!(
            dir.path().join(format!("{FILE}.v0")).exists(),
            "the old one is kept"
        );
        std::fs::write(dir.path().join(FILE), r#"{"version":99}"#).unwrap();
        assert!(matches!(Store::open(dir.path()), Err(OpenError::Newer(99))));
    }
}
