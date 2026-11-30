//! Where the server keeps each rabbit's key.
//!
//! This is the seam the accounts work plugs into: a key is issued when
//! a rabbit is claimed, and whoever owns the claim owns the keyring.
//! [`DirKeyring`] keeps one file per rabbit in the overlay, beside its
//! name and its bytecode, for the clapier at home.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::auth::Key;

pub trait Keyring: Send + Sync + 'static {
    /// The key this rabbit holds, as far as the server knows.
    fn key(&self, mac: &str) -> Option<Key>;
    fn store(&self, mac: &str, key: &Key) -> io::Result<()>;
    fn forget(&self, mac: &str) -> io::Result<()>;
    /// Whether the hub may make a key itself for a rabbit that has none
    /// (`Pairing::FirstContact`). A keyring whose keys come from
    /// elsewhere (the accounts' claims) says no: the hub then only hands
    /// over the keys it holds.
    fn mints(&self) -> bool {
        true
    }
}

/// `rabbits/<mac>/terrier.key` under a root (the overlay), one line of
/// hex, readable by the owner alone. `mac` reaches the path only as 12
/// lowercase hex digits (call.rs validates it; checked again here).
pub struct DirKeyring {
    root: PathBuf,
}

impl DirKeyring {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn path(&self, mac: &str) -> io::Result<PathBuf> {
        if mac.len() != 12
            || !mac
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
        {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a mac"));
        }
        Ok(self.root.join("rabbits").join(mac).join("terrier.key"))
    }
}

fn write_private(path: &Path, text: &str) -> io::Result<()> {
    let dir = path.parent().expect("a key lives in a burrow");
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(".terrier.key.tmp");
    {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        let mut f = opts.open(&tmp)?;
        io::Write::write_all(&mut f, text.as_bytes())?;
        f.sync_all()?;
    }
    std::fs::rename(tmp, path)
}

impl Keyring for DirKeyring {
    fn key(&self, mac: &str) -> Option<Key> {
        let text = std::fs::read_to_string(self.path(mac).ok()?).ok()?;
        Key::from_hex(text.lines().next()?)
    }

    fn store(&self, mac: &str, key: &Key) -> io::Result<()> {
        write_private(&self.path(mac)?, &format!("{}\n", key.to_hex()))
    }

    fn forget(&self, mac: &str) -> io::Result<()> {
        match std::fs::remove_file(self.path(mac)?) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

/// In memory: for tests, and for a clapier with no overlay (its keys
/// then last as long as it runs).
#[derive(Default)]
pub struct MemKeyring {
    keys: Mutex<HashMap<String, Key>>,
}

impl Keyring for MemKeyring {
    fn key(&self, mac: &str) -> Option<Key> {
        self.keys.lock().expect("keyring").get(mac).cloned()
    }

    fn store(&self, mac: &str, key: &Key) -> io::Result<()> {
        self.keys
            .lock()
            .expect("keyring")
            .insert(mac.to_string(), key.clone());
        Ok(())
    }

    fn forget(&self, mac: &str) -> io::Result<()> {
        self.keys.lock().expect("keyring").remove(mac);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_kept_in_the_burrow_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let ring = DirKeyring::new(dir.path());
        let k = Key::generate();
        assert!(ring.key("0019db9c2815").is_none());
        ring.store("0019db9c2815", &k).unwrap();
        assert_eq!(ring.key("0019db9c2815"), Some(k));
        let path = dir.path().join("rabbits/0019db9c2815/terrier.key");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        ring.forget("0019db9c2815").unwrap();
        ring.forget("0019db9c2815").unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn only_a_mac_reaches_the_filesystem() {
        let dir = tempfile::tempdir().unwrap();
        let ring = DirKeyring::new(dir.path());
        for bad in [
            "../../etc/pa",
            "0019DB9C2815",
            "0019db9c281",
            "0019db9c2815/",
        ] {
            assert!(ring.store(bad, &Key::generate()).is_err(), "{bad}");
            assert!(ring.key(bad).is_none());
        }
    }
}
