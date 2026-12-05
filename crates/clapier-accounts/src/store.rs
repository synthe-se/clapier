//! Where the accounts live: one SQLite database, `state/clapier.db`, in
//! the state folder (`<overlay>/state/` unless told otherwise), private to
//! the server's user, through sqlx on the server's own tokio runtime.
//!
//! - **One transaction per operation.** [`Store::write`] begins an
//!   immediate transaction (the write lock taken at once, so two writers
//!   queue instead of failing half-way); the work runs on [`Db`] and the
//!   caller commits. A refusal, an error or an early return drops the
//!   transaction, which rolls it back. [`Store::read`] begins a deferred
//!   one: a consistent view that never waits for a writer (WAL).
//! - **Foreign keys on**, so a household's members, rabbits and
//!   invitations, an account's passkeys, codes, sessions and links go with
//!   them. **Busy timeout** five seconds.
//! - **`synchronous = FULL`**: a commit waits for the disk. The changes are
//!   a person's gestures, a few a minute at most, and the common home is a
//!   Raspberry Pi on an SD card that is unplugged without warning: `NORMAL`
//!   keeps the database whole but may forget the last commits before the
//!   power went, a claim among them.
//! - **Migrations** are the numbered files of `migrations/`, applied in
//!   order at start (`sqlx::migrate!`); a database of a newer clapier (a
//!   migration this build does not know) stops the server rather than
//!   being misread. An integrity check and a foreign-key check run at
//!   start, before anything is served.
//! - **The JSON state** of the first accounts (`state/clapier.json`,
//!   `audit.jsonl`) is imported once into an empty database, then set
//!   aside as `*.imported`, never deleted.
//! - **Queries are checked at compile time** (`sqlx::query!`) against the
//!   schema, from the offline data in `.sqlx/` at the repository's root:
//!   building needs no database and no network.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use sqlx::sqlite::{
    SqliteAutoVacuum, SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous,
};
use sqlx::{Sqlite, SqlitePool, Transaction};

mod services;
pub use services::{Clock, ServiceRow};

use crate::audit::Entry;
use crate::{
    Account, Email, Household, Id, Invitation, Membership, Ownership, PasskeyEntry, Purpose,
    RabbitKey, Refusal, Removed, Role, Session, SessionKind, Token, Unix, now, secret,
};

pub const FILE: &str = "clapier.db";

mod partners;
pub use partners::{
    Partner, RELATION_INVITATION_TTL, Relation, normalize_relation_code, relation_code,
};

/// The schema's steps, from `migrations/`, built into the program.
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// Why a change, or a look, did not go through.
#[derive(Debug, PartialEq, Eq)]
pub enum Fail {
    /// The change made no sense (a stable code).
    Refused(Refusal),
    /// It made sense, but the database would not keep it.
    Disk,
}

impl From<Refusal> for Fail {
    fn from(code: Refusal) -> Self {
        Fail::Refused(code)
    }
}

impl From<sqlx::Error> for Fail {
    fn from(e: sqlx::Error) -> Self {
        // a constraint is the database saying what the rules say
        if let sqlx::Error::Database(db) = &e
            && db.is_unique_violation()
        {
            return Fail::Refused("conflict");
        }
        eprintln!("clapier state: {e}");
        Fail::Disk
    }
}

#[derive(Debug)]
pub enum OpenError {
    Io(std::io::Error),
    Sqlite(sqlx::Error),
    Migrate(sqlx::migrate::MigrateError),
    Damaged(String),
    Import(String),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::Io(e) => write!(f, "{e}"),
            OpenError::Sqlite(e) => write!(f, "{e}"),
            OpenError::Migrate(sqlx::migrate::MigrateError::VersionMissing(v)) => write!(
                f,
                "the database was migrated by a newer clapier (step {v} is unknown here): run that one, or restore a backup"
            ),
            OpenError::Migrate(e) => write!(f, "the database could not be brought up to date: {e}"),
            OpenError::Damaged(why) => write!(
                f,
                "the database fails its integrity check ({why}): restore a backup (docs/accounts.md)"
            ),
            OpenError::Import(why) => write!(f, "the JSON state could not be imported: {why}"),
        }
    }
}

impl std::error::Error for OpenError {}

impl From<sqlx::Error> for OpenError {
    fn from(e: sqlx::Error) -> Self {
        OpenError::Sqlite(e)
    }
}

impl From<sqlx::migrate::MigrateError> for OpenError {
    fn from(e: sqlx::migrate::MigrateError) -> Self {
        OpenError::Migrate(e)
    }
}

/// The rabbits' keys, by MAC, as the last commit left them: what the
/// lines read on every call a rabbit makes, without a query. `None` while
/// they could not be read again after a change: then no key is served at
/// all (a released rabbit's key must not outlive its release), and they
/// are read again every second until they are.
#[derive(Default)]
struct KeyMap {
    map: RwLock<Option<HashMap<String, RabbitKey>>>,
    /// Reloads to fail on purpose (tests of the stale map).
    failures: std::sync::atomic::AtomicU32,
}

type Keys = Arc<KeyMap>;

impl KeyMap {
    async fn reload(&self, pool: &SqlitePool) -> Result<(), sqlx::Error> {
        use std::sync::atomic::Ordering;
        if self
            .failures
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok()
        {
            return Err(sqlx::Error::PoolTimedOut);
        }
        let fresh = load_keys(pool).await?;
        *self.map.write().expect("keys") = Some(fresh);
        Ok(())
    }

    /// After a committed change to the rabbits: read them again, three
    /// tries; failing that, serve none and keep trying in the background.
    async fn refresh(self: &Arc<Self>, pool: &SqlitePool) {
        for attempt in 1..=3u64 {
            if self.reload(pool).await.is_ok() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50 * attempt)).await;
        }
        *self.map.write().expect("keys") = None;
        eprintln!(
            "clapier state: the rabbits' keys could not be read again; none served until they are"
        );
        let (me, pool) = (self.clone(), pool.clone());
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(1)).await;
                if me.reload(&pool).await.is_ok() {
                    break;
                }
            }
        });
    }
}

/// How the database is doing: what the log says at start and
/// `clapier --db-status` prints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Health {
    pub path: Option<PathBuf>,
    pub size_bytes: u64,
    pub page_size: u64,
    pub free_pages: u64,
    /// The write-ahead log's size on disk, before the next checkpoint.
    pub wal_bytes: u64,
    /// 2: incremental, as every clapier database should be.
    pub auto_vacuum: i64,
    /// 1: deleted content overwritten.
    pub secure_delete: i64,
    pub schema: i64,
    pub last_maintenance: Option<Maintenance>,
}

/// One run of the chores on the database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Maintenance {
    pub at: Unix,
    /// Pages handed back to the file system.
    pub freed_pages: u64,
    /// Free pages left inside the file afterwards.
    pub free_pages: u64,
    pub size_bytes: u64,
    /// The write-ahead log was folded into the database and emptied.
    pub checkpointed: bool,
}

impl std::fmt::Display for Health {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let place = self
            .path
            .as_ref()
            .map_or_else(|| "in memory".to_string(), |p| p.display().to_string());
        write!(
            f,
            "accounts database {place}: {} KiB, {} free page(s) of {} B, write-ahead log {} KiB, schema {}, auto_vacuum {}, secure_delete {}",
            self.size_bytes / 1024,
            self.free_pages,
            self.page_size,
            self.wal_bytes / 1024,
            self.schema,
            match self.auto_vacuum {
                2 => "incremental",
                1 => "full",
                _ => "none",
            },
            if self.secure_delete == 1 { "on" } else { "off" },
        )?;
        match &self.last_maintenance {
            Some(m) => write!(
                f,
                "; last maintenance {}s ago: {} page(s) freed, {} free left, log {}",
                crate::now().saturating_sub(m.at),
                m.freed_pages,
                m.free_pages,
                if m.checkpointed {
                    "emptied"
                } else {
                    "busy, left for next time"
                },
            ),
            None => write!(f, "; no maintenance yet"),
        }
    }
}

/// Steps of `PRAGMA incremental_vacuum(256)` per chore: each step hands
/// back 256 pages (1 MiB at 4 KiB) in one short write, the lock released
/// between steps; at most 64 MiB an hour.
const VACUUM_STEPS: usize = 64;

pub struct Store {
    pool: SqlitePool,
    path: Option<PathBuf>,
    keys: Keys,
}

/// Every rabbit's key, read whole (a few thousand rows at the very most).
async fn load_keys(pool: &SqlitePool) -> Result<HashMap<String, RabbitKey>, sqlx::Error> {
    Ok(
        sqlx::query!(r#"SELECT mac AS "mac!", key_id, key_secret, key_issued FROM rabbits"#)
            .fetch_all(pool)
            .await?
            .into_iter()
            .map(|r| {
                let key = RabbitKey {
                    id: Id(r.key_id),
                    secret: r.key_secret,
                    issued: unix(r.key_issued),
                };
                (r.mac, key)
            })
            .collect(),
    )
}

/// The connection settings every connection gets.
///
/// - `secure_delete = ON`: what is deleted is overwritten with zeros, on
///   its page and on pages that go to the free list. `FAST` would skip the
///   overwrite whenever it costs an extra write, which is exactly when a
///   whole page of deleted rows (an account's) goes free. The cost is the
///   extra writes of a deletion, here a few pages per account deleted.
/// - `auto_vacuum = INCREMENTAL`, set before the first table of a new
///   database (migration 3 converts an older one): free pages are handed
///   back to the file system by the chores, a few at a time.
/// - `wal_autocheckpoint = 256` pages (1 MiB): the log is folded into the
///   database that often, so deleted rows' old images do not linger in it;
///   writes are a person's gestures, so a checkpoint per MiB costs nothing.
/// - `journal_size_limit = 1 MiB`: the log file is cut back to that after a
///   checkpoint instead of keeping its largest size forever.
fn options(path: &Path) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .auto_vacuum(SqliteAutoVacuum::Incremental)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Full)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5))
        .pragma("secure_delete", "ON")
        .pragma("wal_autocheckpoint", "256")
        .pragma("journal_size_limit", "1048576")
}

/// The database's own checks: whole, and no row pointing nowhere.
pub async fn check(pool: &SqlitePool) -> Result<(), OpenError> {
    let verdict: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(pool)
        .await?;
    if verdict != "ok" {
        return Err(OpenError::Damaged(verdict));
    }
    let dangling: Option<String> = sqlx::query_scalar("PRAGMA foreign_key_check")
        .fetch_optional(pool)
        .await?;
    if let Some(table) = dangling {
        return Err(OpenError::Damaged(format!(
            "a row of {table} points nowhere"
        )));
    }
    Ok(())
}

impl Store {
    /// A database in memory (tests, tools): one connection, as a memory
    /// database is that connection's own.
    pub async fn memory() -> Self {
        let options = SqliteConnectOptions::from_str("sqlite::memory:")
            .expect("memory url")
            .foreign_keys(true)
            .pragma("secure_delete", "ON");
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .expect("sqlite in memory");
        MIGRATOR.run(&pool).await.expect("schema");
        let keys = Keys::default();
        *keys.map.write().expect("keys") = Some(HashMap::new());
        Self {
            pool,
            path: None,
            keys,
        }
    }

    /// Opens the database in `dir` (made private if needed), checks it,
    /// brings it up to date, and imports the JSON state of before if the
    /// database holds no account yet.
    pub async fn open(dir: &Path) -> Result<Self, OpenError> {
        make_private_dir(dir).map_err(OpenError::Io)?;
        let path = dir.join(FILE);
        let pool = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(options(&path))
            .await?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        check(&pool).await?;
        MIGRATOR.run(&pool).await?;
        let store = Self {
            pool,
            path: Some(path),
            keys: Keys::default(),
        };
        store.import_json(dir).await?;
        store.keys.reload(&store.pool).await?;
        Ok(store)
    }

    /// Where the database is, if on disk.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// A consistent look at the state.
    pub async fn read(&self) -> Result<Db, Fail> {
        Ok(Db {
            tx: self.pool.begin().await?,
            keys: None,
            rabbits_changed: false,
        })
    }

    /// A change: an immediate transaction, kept only by [`Db::commit`].
    pub async fn write(&self) -> Result<Db, Fail> {
        Ok(Db {
            tx: self.pool.begin_with("BEGIN IMMEDIATE").await?,
            keys: Some((self.keys.clone(), self.pool.clone())),
            rabbits_changed: false,
        })
    }

    /// A rabbit's key, from memory: no query, no waiting. Current as of
    /// the last committed claim or release; none at all while the keys
    /// could not be read again after one.
    pub fn rabbit_key(&self, mac: &str) -> Option<RabbitKey> {
        self.keys
            .map
            .read()
            .expect("keys")
            .as_ref()?
            .get(mac)
            .cloned()
    }

    /// Makes the next `n` reloads of the keys fail (tests).
    #[doc(hidden)]
    pub fn fail_key_reloads(&self, n: u32) {
        self.keys
            .failures
            .store(n, std::sync::atomic::Ordering::SeqCst);
    }

    /// A consistent copy of the database at `to`, taken while it runs
    /// (`VACUUM INTO`): what a backup is. `to` must not exist. The copy is
    /// then opened and checked whole (`integrity_check`): a backup that
    /// would not restore is refused, and removed.
    pub async fn backup(&self, to: &Path) -> Result<(), Fail> {
        let target = to.to_string_lossy().into_owned();
        sqlx::query!("VACUUM INTO ?1", target)
            .execute(&self.pool)
            .await?;
        let copy = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                SqliteConnectOptions::new()
                    .filename(to)
                    .read_only(true)
                    .create_if_missing(false),
            )
            .await?;
        let verdict: Result<String, _> = sqlx::query_scalar("PRAGMA integrity_check")
            .fetch_one(&copy)
            .await;
        copy.close().await;
        if !matches!(verdict.as_deref(), Ok("ok")) {
            let _ = std::fs::remove_file(to);
            return Err(Fail::Refused("backup_damaged"));
        }
        Ok(())
    }

    async fn pragma_int(&self, sql: &'static str) -> Result<i64, Fail> {
        Ok(sqlx::query_scalar(sql).fetch_one(&self.pool).await?)
    }

    /// The database's size, free pages, log, settings and last maintenance.
    pub async fn health(&self) -> Result<Health, Fail> {
        let page_size = self.pragma_int("PRAGMA page_size").await?;
        let pages = self.pragma_int("PRAGMA page_count").await?;
        let free = self.pragma_int("PRAGMA freelist_count").await?;
        let auto_vacuum = self.pragma_int("PRAGMA auto_vacuum").await?;
        let secure_delete = self.pragma_int("PRAGMA secure_delete").await?;
        let schema =
            sqlx::query_scalar!(r#"SELECT max(version) AS "v: i64" FROM _sqlx_migrations"#)
                .fetch_one(&self.pool)
                .await?
                .unwrap_or(0);
        let last = sqlx::query!(
            "SELECT at, freed_pages, free_pages, size_bytes, checkpointed FROM maintenance ORDER BY at DESC, id DESC LIMIT 1"
        )
        .fetch_optional(&self.pool)
        .await?
        .map(|m| Maintenance {
            at: unix(m.at),
            freed_pages: unix(m.freed_pages),
            free_pages: unix(m.free_pages),
            size_bytes: unix(m.size_bytes),
            checkpointed: m.checkpointed != 0,
        });
        let wal_bytes = self
            .path
            .as_ref()
            .and_then(|p| std::fs::metadata(p.with_extension("db-wal")).ok())
            .map_or(0, |m| m.len());
        Ok(Health {
            path: self.path.clone(),
            size_bytes: unix(page_size * pages),
            page_size: unix(page_size),
            free_pages: unix(free),
            wal_bytes,
            auto_vacuum,
            secure_delete,
            schema,
            last_maintenance: last,
        })
    }

    /// The chores a healthy SQLite wants, run hourly and safe to run any
    /// time: free pages handed back a few at a time (never holding the
    /// write lock for more than one short step), the query planner's
    /// statistics kept current (`PRAGMA optimize`), the write-ahead log
    /// folded in and emptied (`wal_checkpoint(TRUNCATE)`: deleted rows'
    /// old images leave it), and what was done remembered.
    pub async fn maintain(&self) -> Result<Maintenance, Fail> {
        let before = self.pragma_int("PRAGMA freelist_count").await?;
        for _ in 0..VACUUM_STEPS {
            if self.pragma_int("PRAGMA freelist_count").await? == 0 {
                break;
            }
            sqlx::query("PRAGMA incremental_vacuum(256)")
                .execute(&self.pool)
                .await?;
            // others' writes go between two steps
            tokio::task::yield_now().await;
        }
        sqlx::query("PRAGMA optimize").execute(&self.pool).await?;
        let checkpointed = self.checkpoint().await?;
        let free = self.pragma_int("PRAGMA freelist_count").await?;
        let size = self.pragma_int("PRAGMA page_count").await?
            * self.pragma_int("PRAGMA page_size").await?;
        let done = Maintenance {
            at: now(),
            freed_pages: unix((before - free).max(0)),
            free_pages: unix(free),
            size_bytes: unix(size),
            checkpointed,
        };
        let (at, freed, left, bytes, horizon) = (
            sql(done.at),
            sql(done.freed_pages),
            sql(done.free_pages),
            sql(done.size_bytes),
            sql(done.at.saturating_sub(90 * 24 * 3600)),
        );
        let mut d = self.write().await?;
        sqlx::query!(
            "INSERT INTO maintenance (at, freed_pages, free_pages, size_bytes, checkpointed) VALUES (?1, ?2, ?3, ?4, ?5)",
            at,
            freed,
            left,
            bytes,
            checkpointed
        )
        .execute(&mut *d.tx)
        .await?;
        sqlx::query!("DELETE FROM maintenance WHERE at < ?1", horizon)
            .execute(&mut *d.tx)
            .await?;
        d.commit().await?;
        Ok(done)
    }

    /// Folds the write-ahead log into the database and empties its file.
    /// False when a reader kept it from finishing (it will next time).
    pub async fn checkpoint(&self) -> Result<bool, Fail> {
        let (busy, _, _): (i64, i64, i64) = sqlx::query_as("PRAGMA wal_checkpoint(TRUNCATE)")
            .fetch_one(&self.pool)
            .await?;
        Ok(busy == 0)
    }

    /// One line of the audit trail, in a transaction of its own.
    pub async fn audit(&self, entry: Entry) -> Result<(), Fail> {
        let mut d = self.write().await?;
        d.audit(&entry).await?;
        d.commit().await
    }

    /// Closes the database cleanly (a server that stops, a tool that
    /// exits): the planner's statistics kept, the log folded in and
    /// emptied, then the connections closed.
    pub async fn close(&self) {
        let _ = sqlx::query("PRAGMA optimize").execute(&self.pool).await;
        let _ = self.checkpoint().await;
        self.pool.close().await;
    }

    /// Imports `clapier.json` and `audit.jsonl` of a state folder into a
    /// database that holds no account yet, then sets them aside.
    async fn import_json(&self, dir: &Path) -> Result<(), OpenError> {
        let json = dir.join("clapier.json");
        let lines = dir.join("audit.jsonl");
        let failed = |e: Fail| OpenError::Import(format!("{e:?}"));
        if json.exists() {
            let bytes = std::fs::read(&json).map_err(OpenError::Io)?;
            let data = crate::legacy::Data::read(&bytes).map_err(OpenError::Import)?;
            let mut d = self.write().await.map_err(failed)?;
            if d.accounts_empty().await.map_err(failed)? {
                d.import(&data).await.map_err(failed)?;
            }
            d.commit().await.map_err(failed)?;
            std::fs::rename(&json, dir.join("clapier.json.imported")).map_err(OpenError::Io)?;
        }
        if lines.exists() {
            let text = std::fs::read_to_string(&lines).map_err(OpenError::Io)?;
            let mut d = self.write().await.map_err(failed)?;
            for e in text
                .lines()
                .filter_map(|l| serde_json::from_str::<Entry>(l).ok())
            {
                d.audit(&e).await.map_err(failed)?;
            }
            d.commit().await.map_err(failed)?;
            std::fs::rename(&lines, dir.join("audit.jsonl.imported")).map_err(OpenError::Io)?;
        }
        Ok(())
    }
}

/// The state, inside one transaction: every rule about accounts lives in
/// these methods. Dropped without [`Db::commit`], nothing it did is kept.
pub struct Db {
    tx: Transaction<'static, Sqlite>,
    /// For a change: the keys in memory, reloaded if it touched a rabbit.
    keys: Option<(Keys, SqlitePool)>,
    rabbits_changed: bool,
}

fn role_text(role: Role) -> &'static str {
    match role {
        Role::Owner => "owner",
        Role::Member => "member",
    }
}

fn role_of(text: &str) -> Role {
    if text == "owner" {
        Role::Owner
    } else {
        Role::Member
    }
}

fn kind_text(kind: SessionKind) -> &'static str {
    match kind {
        SessionKind::Full => "full",
        SessionKind::Recovery => "recovery",
    }
}

fn login_key(login: &str) -> String {
    login.trim().to_lowercase()
}

/// Seconds as SQLite keeps them.
fn sql(t: Unix) -> i64 {
    i64::try_from(t).unwrap_or(i64::MAX)
}

fn unix(t: i64) -> Unix {
    u64::try_from(t).unwrap_or(0)
}

/// An account row, before its passkeys and codes are read.
struct AccountRow {
    id: String,
    login: String,
    created: i64,
    admin: bool,
    handle: String,
    password: Option<String>,
    locale: String,
    email: Option<String>,
    email_verified: bool,
    email_since: Option<i64>,
}

struct OwnershipRow {
    mac: String,
    household: String,
    claimed: i64,
    claimed_by: Option<String>,
    key_id: String,
    key_secret: String,
    key_issued: i64,
}

impl From<OwnershipRow> for Ownership {
    fn from(r: OwnershipRow) -> Self {
        Ownership {
            mac: r.mac,
            household: Id(r.household),
            claimed: unix(r.claimed),
            claimed_by: r.claimed_by.map(Id),
            key: RabbitKey {
                id: Id(r.key_id),
                secret: r.key_secret,
                issued: unix(r.key_issued),
            },
        }
    }
}

struct InvitationRow {
    id: String,
    digest: String,
    household: Option<String>,
    by_account: String,
    created: i64,
    expires: i64,
}

impl From<InvitationRow> for Invitation {
    fn from(r: InvitationRow) -> Self {
        Invitation {
            id: Id(r.id),
            hash: r.digest,
            household: r.household.map(Id),
            by: Id(r.by_account),
            created: unix(r.created),
            expires: unix(r.expires),
        }
    }
}

impl Db {
    /// Keeps what this transaction did.
    pub async fn commit(self) -> Result<(), Fail> {
        self.tx.commit().await?;
        if self.rabbits_changed
            && let Some((keys, pool)) = self.keys
        {
            keys.refresh(&pool).await;
        }
        Ok(())
    }

    // ── accounts ──

    async fn complete(&mut self, row: Option<AccountRow>) -> Result<Option<Account>, Fail> {
        let Some(r) = row else {
            return Ok(None);
        };
        let keys = sqlx::query!(
            r#"SELECT id AS "id!", name, added, used, key FROM passkeys WHERE account = ?1 ORDER BY added, id"#,
            r.id
        )
        .fetch_all(&mut *self.tx)
        .await?;
        let passkeys = keys
            .into_iter()
            .filter_map(|k| {
                Some(PasskeyEntry {
                    id: Id(k.id),
                    name: k.name,
                    added: unix(k.added),
                    used: k.used.map(unix),
                    key: serde_json::from_str(&k.key).ok()?,
                })
            })
            .collect();
        let recovery =
            sqlx::query_scalar!("SELECT digest FROM recovery_codes WHERE account = ?1", r.id)
                .fetch_all(&mut *self.tx)
                .await?;
        Ok(Some(Account {
            id: Id(r.id),
            login: r.login,
            created: unix(r.created),
            admin: r.admin,
            handle: uuid::Uuid::parse_str(&r.handle).unwrap_or_default(),
            password: r.password,
            passkeys,
            recovery,
            email: r.email.map(|address| Email {
                address,
                verified: r.email_verified,
                since: r.email_since.map(unix).unwrap_or(0),
            }),
            locale: r.locale,
        }))
    }

    pub async fn account(&mut self, id: &Id) -> Result<Option<Account>, Fail> {
        let id = id.as_str();
        let row = sqlx::query_as!(
            AccountRow,
            r#"SELECT id AS "id!", login, created, admin AS "admin: bool", handle, password, locale,
                      email, email_verified AS "email_verified: bool", email_since
               FROM accounts WHERE id = ?1"#,
            id
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        self.complete(row).await
    }

    pub async fn by_login(&mut self, login: &str) -> Result<Option<Account>, Fail> {
        let key = login_key(login);
        let row = sqlx::query_as!(
            AccountRow,
            r#"SELECT id AS "id!", login, created, admin AS "admin: bool", handle, password, locale,
                      email, email_verified AS "email_verified: bool", email_since
               FROM accounts WHERE login_key = ?1"#,
            key
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        self.complete(row).await
    }

    pub async fn by_handle(&mut self, handle: &uuid::Uuid) -> Result<Option<Account>, Fail> {
        let handle = handle.to_string();
        let row = sqlx::query_as!(
            AccountRow,
            r#"SELECT id AS "id!", login, created, admin AS "admin: bool", handle, password, locale,
                      email, email_verified AS "email_verified: bool", email_since
               FROM accounts WHERE handle = ?1"#,
            handle
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        self.complete(row).await
    }

    /// The account a *verified* address belongs to.
    pub async fn by_email(&mut self, address: &str) -> Result<Option<Account>, Fail> {
        let address = address.trim();
        let row = sqlx::query_as!(
            AccountRow,
            r#"SELECT id AS "id!", login, created, admin AS "admin: bool", handle, password, locale,
                      email, email_verified AS "email_verified: bool", email_since
               FROM accounts WHERE email_verified = 1 AND lower(email) = lower(?1)"#,
            address
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        self.complete(row).await
    }

    pub async fn accounts_empty(&mut self) -> Result<bool, Fail> {
        Ok(
            sqlx::query_scalar!(r#"SELECT NOT EXISTS (SELECT 1 FROM accounts) AS "empty!: bool""#)
                .fetch_one(&mut *self.tx)
                .await?,
        )
    }

    /// A new account; the first one runs the clapier.
    pub async fn create_account(&mut self, login: &str) -> Result<Id, Fail> {
        let login = crate::vet_login(login)?;
        if self.by_login(&login).await?.is_some() {
            return Err("login_taken".into());
        }
        let admin = self.accounts_empty().await?;
        let id = Id::new();
        let handle = uuid::Builder::from_random_bytes(secret::random::<16>())
            .into_uuid()
            .to_string();
        let (sid, key, at) = (id.as_str(), login_key(&login), sql(now()));
        sqlx::query!(
            "INSERT INTO accounts (id, login, login_key, created, admin, handle) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            sid,
            login,
            key,
            at,
            admin,
            handle
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(id)
    }

    pub async fn set_handle(&mut self, id: &Id, handle: &uuid::Uuid) -> Result<(), Fail> {
        let (id, handle) = (id.as_str(), handle.to_string());
        sqlx::query!("UPDATE accounts SET handle = ?2 WHERE id = ?1", id, handle)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    pub async fn set_password(&mut self, id: &Id, hash: Option<&str>) -> Result<(), Fail> {
        let id = id.as_str();
        sqlx::query!("UPDATE accounts SET password = ?2 WHERE id = ?1", id, hash)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    pub async fn set_locale(&mut self, id: &Id, locale: &str) -> Result<(), Fail> {
        let id = id.as_str();
        sqlx::query!("UPDATE accounts SET locale = ?2 WHERE id = ?1", id, locale)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    /// Sets (or removes) an account's address, not verified yet.
    pub async fn set_email(&mut self, id: &Id, address: Option<&str>) -> Result<(), Fail> {
        let (id, since) = (id.as_str(), address.map(|_| sql(now())));
        sqlx::query!(
            "UPDATE accounts SET email = ?2, email_verified = 0, email_since = ?3 WHERE id = ?1",
            id,
            address,
            since
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// The address a link was sent to is proven, if it is still the
    /// account's. Another account's verified address is not taken.
    pub async fn verify_email(&mut self, id: &Id, address: &str) -> Result<(), Fail> {
        let id = id.as_str();
        let done = sqlx::query!(
            "UPDATE accounts SET email_verified = 1 WHERE id = ?1 AND email = ?2",
            id,
            address
        )
        .execute(&mut *self.tx)
        .await;
        match done {
            Ok(r) if r.rows_affected() == 1 => Ok(()),
            Ok(_) => Err("link_unknown".into()),
            Err(e) => match Fail::from(e) {
                Fail::Refused(_) => Err("email_taken".into()),
                other => Err(other),
            },
        }
    }

    pub async fn set_recovery(&mut self, id: &Id, digests: &[String]) -> Result<(), Fail> {
        let id = id.as_str();
        sqlx::query!("DELETE FROM recovery_codes WHERE account = ?1", id)
            .execute(&mut *self.tx)
            .await?;
        for d in digests {
            sqlx::query!(
                "INSERT INTO recovery_codes (account, digest) VALUES (?1, ?2)",
                id,
                d
            )
            .execute(&mut *self.tx)
            .await?;
        }
        Ok(())
    }

    /// Uses one of `account`'s recovery codes: true when it was one, and
    /// it is no more.
    pub async fn take_recovery_code(&mut self, account: &Id, typed: &str) -> Result<bool, Fail> {
        let (id, digest) = (
            account.as_str(),
            secret::digest(&secret::normalize_code(typed)),
        );
        let r = sqlx::query!(
            "DELETE FROM recovery_codes WHERE account = ?1 AND digest = ?2",
            id,
            digest
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(r.rows_affected() == 1)
    }

    /// Whether `typed` is one of `account`'s recovery codes: a look, for
    /// the door to refuse a wrong code without taking the write lock.
    pub async fn has_recovery_code(&mut self, account: &Id, typed: &str) -> Result<bool, Fail> {
        let (id, digest) = (
            account.as_str(),
            secret::digest(&secret::normalize_code(typed)),
        );
        let found = sqlx::query_scalar!(
            "SELECT 1 FROM recovery_codes WHERE account = ?1 AND digest = ?2",
            id,
            digest
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        Ok(found.is_some())
    }

    // ── passkeys ──

    pub async fn add_passkey(&mut self, account: &Id, entry: &PasskeyEntry) -> Result<(), Fail> {
        let key = serde_json::to_string(&entry.key).map_err(|_| Fail::Disk)?;
        let (id, acc, cred) = (
            entry.id.as_str(),
            account.as_str(),
            entry.key.cred_id().as_slice(),
        );
        let (added, used) = (sql(entry.added), entry.used.map(sql));
        let done = sqlx::query!(
            "INSERT INTO passkeys (id, account, cred_id, name, added, used, key) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            id,
            acc,
            cred,
            entry.name,
            added,
            used,
            key
        )
        .execute(&mut *self.tx)
        .await;
        match done {
            Ok(_) => Ok(()),
            Err(e) => match Fail::from(e) {
                Fail::Refused(_) => Err("passkey_taken".into()),
                other => Err(other),
            },
        }
    }

    /// The credential already belongs to an account (the spec's "MUST
    /// assert it was not registered before").
    pub async fn passkey_taken(&mut self, cred: &[u8]) -> Result<bool, Fail> {
        Ok(sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM passkeys WHERE cred_id = ?1) AS "taken!: bool""#,
            cred
        )
        .fetch_one(&mut *self.tx)
        .await?)
    }

    /// A credential after a sign-in: its counter and backup flags as the
    /// authenticator now says, and when it was used.
    pub async fn update_passkey(&mut self, account: &Id, entry: &PasskeyEntry) -> Result<(), Fail> {
        let key = serde_json::to_string(&entry.key).map_err(|_| Fail::Disk)?;
        let (id, acc, used) = (entry.id.as_str(), account.as_str(), entry.used.map(sql));
        sqlx::query!(
            "UPDATE passkeys SET key = ?3, used = ?4 WHERE id = ?1 AND account = ?2",
            id,
            acc,
            key,
            used
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn rename_passkey(&mut self, account: &Id, id: &Id, name: &str) -> Result<(), Fail> {
        let (id, acc) = (id.as_str(), account.as_str());
        let r = sqlx::query!(
            "UPDATE passkeys SET name = ?3 WHERE id = ?1 AND account = ?2",
            id,
            acc,
            name
        )
        .execute(&mut *self.tx)
        .await?;
        if r.rows_affected() == 1 {
            Ok(())
        } else {
            Err("passkey_unknown".into())
        }
    }

    /// Removes a passkey, never the last way in.
    pub async fn remove_passkey(
        &mut self,
        account: &Id,
        id: &Id,
        passwords: bool,
    ) -> Result<(), Fail> {
        let a = self.account(account).await?.ok_or("unknown_account")?;
        if !a.passkeys.iter().any(|p| &p.id == id) {
            return Err("passkey_unknown".into());
        }
        if !way_in(&a, passwords, Some(id)) {
            return Err("last_way_in".into());
        }
        let (id, acc) = (id.as_str(), account.as_str());
        sqlx::query!(
            "DELETE FROM passkeys WHERE id = ?1 AND account = ?2",
            id,
            acc
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// A recovery's new way in replaces every passkey.
    pub async fn replace_passkeys(
        &mut self,
        account: &Id,
        with: Option<&PasskeyEntry>,
    ) -> Result<(), Fail> {
        let acc = account.as_str();
        sqlx::query!("DELETE FROM passkeys WHERE account = ?1", acc)
            .execute(&mut *self.tx)
            .await?;
        if let Some(entry) = with {
            self.add_passkey(account, entry).await?;
        }
        Ok(())
    }

    // ── households ──

    pub async fn household(&mut self, id: &Id) -> Result<Option<Household>, Fail> {
        let hid = id.as_str();
        let Some(h) = sqlx::query!("SELECT name, created FROM households WHERE id = ?1", hid)
            .fetch_optional(&mut *self.tx)
            .await?
        else {
            return Ok(None);
        };
        let members = sqlx::query!(
            "SELECT account, role, since FROM members WHERE household = ?1 ORDER BY since, account",
            hid
        )
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .map(|m| Membership {
            account: Id(m.account),
            role: role_of(&m.role),
            since: unix(m.since),
        })
        .collect();
        Ok(Some(Household {
            id: id.clone(),
            name: h.name,
            created: unix(h.created),
            members,
        }))
    }

    pub async fn create_household(&mut self, name: &str, owner: &Id) -> Result<Id, Fail> {
        let id = Id::new();
        let name = crate::vet_household_name(name).unwrap_or_else(|_| "Clapier".to_string());
        let (hid, acc, at) = (id.as_str(), owner.as_str(), sql(now()));
        sqlx::query!(
            "INSERT INTO households (id, name, created) VALUES (?1, ?2, ?3)",
            hid,
            name,
            at
        )
        .execute(&mut *self.tx)
        .await?;
        sqlx::query!(
            "INSERT INTO members (household, account, role, since) VALUES (?1, ?2, 'owner', ?3)",
            hid,
            acc,
            at
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(id)
    }

    pub async fn rename_household(&mut self, id: &Id, name: &str) -> Result<(), Fail> {
        let name = crate::vet_household_name(name)?;
        let hid = id.as_str();
        let r = sqlx::query!("UPDATE households SET name = ?2 WHERE id = ?1", hid, name)
            .execute(&mut *self.tx)
            .await?;
        if r.rows_affected() == 1 {
            Ok(())
        } else {
            Err("unknown_household".into())
        }
    }

    pub async fn role(&mut self, account: &Id, household: &Id) -> Result<Option<Role>, Fail> {
        let (hid, acc) = (household.as_str(), account.as_str());
        Ok(sqlx::query_scalar!(
            "SELECT role FROM members WHERE household = ?1 AND account = ?2",
            hid,
            acc
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .map(|r| role_of(&r)))
    }

    /// The households `account` belongs to, with its role in each.
    pub async fn households_of(&mut self, account: &Id) -> Result<Vec<(Household, Role)>, Fail> {
        let acc = account.as_str();
        let rows = sqlx::query!(
            "SELECT household, role FROM members WHERE account = ?1 ORDER BY since, household",
            acc
        )
        .fetch_all(&mut *self.tx)
        .await?;
        let mut out = Vec::new();
        for r in rows {
            if let Some(h) = self.household(&Id(r.household)).await? {
                out.push((h, role_of(&r.role)));
            }
        }
        Ok(out)
    }

    async fn counts(&mut self, household: &Id) -> Result<(i64, i64), Fail> {
        let hid = household.as_str();
        let r = sqlx::query!(
            r#"SELECT count(*) AS "members!: i64", coalesce(sum(role = 'owner'), 0) AS "owners!: i64"
               FROM members WHERE household = ?1"#,
            hid
        )
        .fetch_one(&mut *self.tx)
        .await?;
        Ok((r.members, r.owners))
    }

    /// Changes a member's role. A household keeps an owner.
    pub async fn set_role(&mut self, household: &Id, account: &Id, role: Role) -> Result<(), Fail> {
        let was = self
            .role(account, household)
            .await?
            .ok_or("unknown_member")?;
        if was == Role::Owner && role == Role::Member && self.counts(household).await?.1 == 1 {
            return Err("last_owner".into());
        }
        let (hid, acc, role) = (household.as_str(), account.as_str(), role_text(role));
        sqlx::query!(
            "UPDATE members SET role = ?3 WHERE household = ?1 AND account = ?2",
            hid,
            acc,
            role
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// `account` leaves `household` (or is removed). The last owner cannot
    /// leave others behind without an owner; the last member leaving takes
    /// the household with them.
    pub async fn leave(&mut self, household: &Id, account: &Id) -> Result<Removed, Fail> {
        let role = self
            .role(account, household)
            .await?
            .ok_or("unknown_member")?;
        let (members, owners) = self.counts(household).await?;
        if members == 1 {
            return self.delete_household(household).await;
        }
        if role == Role::Owner && owners == 1 {
            return Err("last_owner".into());
        }
        let (hid, acc) = (household.as_str(), account.as_str());
        sqlx::query!(
            "DELETE FROM members WHERE household = ?1 AND account = ?2",
            hid,
            acc
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(Removed::default())
    }

    /// A household gone: its rabbits let go, its invitations void (its
    /// members, rabbits and invitations go with it, by foreign key).
    pub async fn delete_household(&mut self, household: &Id) -> Result<Removed, Fail> {
        self.rabbits_changed = true;
        let rabbits = self
            .rabbits_in(household)
            .await?
            .into_iter()
            .map(|o| o.mac)
            .collect();
        let hid = household.as_str();
        sqlx::query!("DELETE FROM households WHERE id = ?1", hid)
            .execute(&mut *self.tx)
            .await?;
        Ok(Removed {
            households: vec![household.clone()],
            rabbits,
        })
    }

    // ── rabbits ──

    pub async fn ownership(&mut self, mac: &str) -> Result<Option<Ownership>, Fail> {
        Ok(sqlx::query_as!(
            OwnershipRow,
            r#"SELECT mac AS "mac!", household, claimed, claimed_by, key_id, key_secret, key_issued
               FROM rabbits WHERE mac = ?1"#,
            mac
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .map(Ownership::from))
    }

    /// The rabbit, when `account` may see and drive it: owned by one of
    /// its households. Anything else, owned by others or by nobody, is
    /// the same `None`.
    pub async fn rabbit_for(&mut self, account: &Id, mac: &str) -> Result<Option<Ownership>, Fail> {
        let acc = account.as_str();
        Ok(sqlx::query_as!(
            OwnershipRow,
            r#"SELECT r.mac AS "mac!", r.household, r.claimed, r.claimed_by, r.key_id, r.key_secret, r.key_issued
               FROM rabbits r JOIN members m ON m.household = r.household
               WHERE r.mac = ?1 AND m.account = ?2"#,
            mac,
            acc
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .map(Ownership::from))
    }

    /// Every rabbit `account` may see and drive.
    pub async fn rabbits_of(&mut self, account: &Id) -> Result<Vec<Ownership>, Fail> {
        let acc = account.as_str();
        Ok(sqlx::query_as!(
            OwnershipRow,
            r#"SELECT r.mac AS "mac!", r.household, r.claimed, r.claimed_by, r.key_id, r.key_secret, r.key_issued
               FROM rabbits r JOIN members m ON m.household = r.household
               WHERE m.account = ?1 ORDER BY r.mac"#,
            acc
        )
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .map(Ownership::from)
        .collect())
    }

    pub async fn rabbits_in(&mut self, household: &Id) -> Result<Vec<Ownership>, Fail> {
        let hid = household.as_str();
        Ok(sqlx::query_as!(
            OwnershipRow,
            r#"SELECT mac AS "mac!", household, claimed, claimed_by, key_id, key_secret, key_issued
               FROM rabbits WHERE household = ?1 ORDER BY mac"#,
            hid
        )
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .map(Ownership::from)
        .collect())
    }

    /// The household a rabbit belongs to, for the file service (on every
    /// request a rabbit makes: one lookup by primary key).
    pub async fn household_of(&mut self, mac: &str) -> Result<Option<Id>, Fail> {
        Ok(
            sqlx::query_scalar!("SELECT household FROM rabbits WHERE mac = ?1", mac)
                .fetch_optional(&mut *self.tx)
                .await?
                .map(Id),
        )
    }

    /// Every rabbit somebody owns.
    pub async fn owned_macs(&mut self) -> Result<Vec<String>, Fail> {
        Ok(sqlx::query_scalar!(r#"SELECT mac AS "mac!" FROM rabbits"#)
            .fetch_all(&mut *self.tx)
            .await?)
    }

    /// A rabbit nobody owned becomes `household`'s, with a new key.
    pub async fn claim(
        &mut self,
        mac: &str,
        household: &Id,
        by: Option<&Id>,
    ) -> Result<Ownership, Fail> {
        if self.household(household).await?.is_none() {
            return Err("unknown_household".into());
        }
        if self.ownership(mac).await?.is_some() {
            return Err("claim_taken".into());
        }
        let key = RabbitKey::issue();
        self.rabbits_changed = true;
        let (hid, by, at, kid, issued) = (
            household.as_str(),
            by.map(Id::as_str),
            sql(now()),
            key.id.as_str(),
            sql(key.issued),
        );
        sqlx::query!(
            "INSERT INTO rabbits (mac, household, claimed, claimed_by, key_id, key_secret, key_issued) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            mac,
            hid,
            at,
            by,
            kid,
            key.secret,
            issued
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(self.ownership(mac).await?.expect("just claimed"))
    }

    /// A rabbit let go: owned by nobody, its key destroyed.
    pub async fn release(&mut self, mac: &str) -> Result<Option<Ownership>, Fail> {
        let was = self.ownership(mac).await?;
        self.rabbits_changed = true;
        sqlx::query!("DELETE FROM rabbits WHERE mac = ?1", mac)
            .execute(&mut *self.tx)
            .await?;
        Ok(was)
    }

    /// The key a rabbit proves itself with: what the transport looks up.
    pub async fn rabbit_key(&mut self, mac: &str) -> Result<Option<RabbitKey>, Fail> {
        Ok(self.ownership(mac).await?.map(|o| o.key))
    }

    /// The rabbit a key belongs to, by the key's public id.
    pub async fn rabbit_by_key(&mut self, key_id: &Id) -> Result<Option<Ownership>, Fail> {
        let kid = key_id.as_str();
        Ok(sqlx::query_as!(
            OwnershipRow,
            r#"SELECT mac AS "mac!", household, claimed, claimed_by, key_id, key_secret, key_issued
               FROM rabbits WHERE key_id = ?1"#,
            kid
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .map(Ownership::from))
    }

    // ── invitations ──

    /// A link that lets someone into `household` (or onto this clapier).
    /// Returns the token, shown once.
    pub async fn invite(
        &mut self,
        household: Option<&Id>,
        by: &Id,
    ) -> Result<(String, Invitation), Fail> {
        let (token, digest) = secret::token();
        let i = Invitation {
            id: Id::new(),
            hash: digest,
            household: household.cloned(),
            by: by.clone(),
            created: now(),
            expires: now() + crate::INVITATION_TTL,
        };
        let (id, hid, by, created, expires) = (
            i.id.as_str(),
            i.household.as_ref().map(Id::as_str),
            i.by.as_str(),
            sql(i.created),
            sql(i.expires),
        );
        sqlx::query!(
            "INSERT INTO invitations (id, digest, household, by_account, created, expires) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            id,
            i.hash,
            hid,
            by,
            created,
            expires
        )
        .execute(&mut *self.tx)
        .await?;
        Ok((token, i))
    }

    pub async fn invitation(&mut self, token: &str) -> Result<Option<Invitation>, Fail> {
        let (digest, at) = (secret::digest(token), sql(now()));
        Ok(sqlx::query_as!(
            InvitationRow,
            r#"SELECT id AS "id!", digest, household, by_account, created, expires
               FROM invitations WHERE digest = ?1 AND expires > ?2"#,
            digest,
            at
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .map(Invitation::from))
    }

    /// The open invitations into `household` (`None`: to the clapier).
    pub async fn invitations(&mut self, household: Option<&Id>) -> Result<Vec<Invitation>, Fail> {
        let (hid, at) = (household.map(Id::as_str), sql(now()));
        Ok(sqlx::query_as!(
            InvitationRow,
            r#"SELECT id AS "id!", digest, household, by_account, created, expires
               FROM invitations WHERE household IS ?1 AND expires > ?2 ORDER BY created"#,
            hid,
            at
        )
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .map(Invitation::from)
        .collect())
    }

    pub async fn revoke(&mut self, id: &Id, household: Option<&Id>) -> Result<(), Fail> {
        let (id, hid) = (id.as_str(), household.map(Id::as_str));
        let r = sqlx::query!(
            "DELETE FROM invitations WHERE id = ?1 AND household IS ?2",
            id,
            hid
        )
        .execute(&mut *self.tx)
        .await?;
        if r.rows_affected() == 1 {
            Ok(())
        } else {
            Err("invitation_unknown".into())
        }
    }

    /// Uses an invitation: `account` joins the household it opens (as a
    /// member), or gets a household of its own for one to this clapier.
    pub async fn accept(&mut self, token: &str, account: &Id, own_name: &str) -> Result<Id, Fail> {
        let i = self.invitation(token).await?.ok_or("invitation_unknown")?;
        let iid = i.id.as_str();
        sqlx::query!("DELETE FROM invitations WHERE id = ?1", iid)
            .execute(&mut *self.tx)
            .await?;
        match i.household {
            Some(household) => {
                let (hid, acc, at) = (household.as_str(), account.as_str(), sql(now()));
                sqlx::query!(
                    "INSERT OR IGNORE INTO members (household, account, role, since) VALUES (?1, ?2, 'member', ?3)",
                    hid,
                    acc,
                    at
                )
                .execute(&mut *self.tx)
                .await?;
                Ok(household)
            }
            None => self.create_household(own_name, account).await,
        }
    }

    // ── sessions and links ──

    /// A new session for `account`; returns the token for the cookie.
    pub async fn open_session(
        &mut self,
        account: &Id,
        kind: SessionKind,
        ip: Option<String>,
        agent: Option<String>,
    ) -> Result<(String, Session), Fail> {
        let (token, digest) = secret::token();
        let at = now();
        let s = Session {
            id: Id::new(),
            hash: digest,
            account: account.clone(),
            kind,
            created: at,
            seen: at,
            ip,
            agent,
        };
        let (id, acc, k, t) = (s.id.as_str(), s.account.as_str(), kind_text(kind), sql(at));
        sqlx::query!(
            "INSERT INTO sessions (id, digest, account, kind, created, seen, ip, agent) VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6, ?7)",
            id,
            s.hash,
            acc,
            k,
            t,
            s.ip,
            s.agent
        )
        .execute(&mut *self.tx)
        .await?;
        Ok((token, s))
    }

    /// The live session a cookie's token opens.
    pub async fn session(&mut self, token: &str) -> Result<Option<Session>, Fail> {
        let digest = secret::digest(token);
        let s = sqlx::query!(
            r#"SELECT id AS "id!", digest, account, kind, created, seen, ip, agent FROM sessions WHERE digest = ?1"#,
            digest
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .map(|r| Session {
            id: Id(r.id),
            hash: r.digest,
            account: Id(r.account),
            kind: if r.kind == "full" { SessionKind::Full } else { SessionKind::Recovery },
            created: unix(r.created),
            seen: unix(r.seen),
            ip: r.ip,
            agent: r.agent,
        });
        Ok(s.filter(|s| s.alive(now())))
    }

    /// The account a live session (by its public id) belongs to.
    pub async fn live_session_of(&mut self, id: &Id) -> Result<Option<Id>, Fail> {
        let sid = id.as_str();
        let s = sqlx::query!(
            r#"SELECT account, kind, created, seen FROM sessions WHERE id = ?1"#,
            sid
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        Ok(s.and_then(|r| {
            let s = Session {
                id: id.clone(),
                hash: String::new(),
                account: Id(r.account),
                kind: if r.kind == "full" {
                    SessionKind::Full
                } else {
                    SessionKind::Recovery
                },
                created: unix(r.created),
                seen: unix(r.seen),
                ip: None,
                agent: None,
            };
            s.alive(now()).then_some(s.account)
        }))
    }

    pub async fn touch_session(&mut self, id: &Id, at: Unix) -> Result<(), Fail> {
        let (id, at) = (id.as_str(), sql(at));
        sqlx::query!("UPDATE sessions SET seen = ?2 WHERE id = ?1", id, at)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    pub async fn close_session(&mut self, id: &Id) -> Result<(), Fail> {
        let id = id.as_str();
        sqlx::query!("DELETE FROM sessions WHERE id = ?1", id)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    /// Signs `account` out everywhere, but for `keep`.
    pub async fn close_sessions(&mut self, account: &Id, keep: Option<&Id>) -> Result<(), Fail> {
        let (acc, keep) = (account.as_str(), keep.map(Id::as_str));
        sqlx::query!(
            "DELETE FROM sessions WHERE account = ?1 AND id IS NOT ?2",
            acc,
            keep
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// The devices `account` is signed in on.
    pub async fn live_sessions(&mut self, account: &Id) -> Result<usize, Fail> {
        let (acc, at) = (account.as_str(), sql(now()));
        let (max, idle) = (sql(crate::SESSION_MAX), sql(crate::SESSION_IDLE));
        let n = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!: i64" FROM sessions
               WHERE account = ?1 AND kind = 'full' AND created + ?2 > ?4 AND seen + ?3 > ?4"#,
            acc,
            max,
            idle,
            at
        )
        .fetch_one(&mut *self.tx)
        .await?;
        Ok(usize::try_from(n).unwrap_or(0))
    }

    /// A single-use link for `account`; returns its token. One live link
    /// of a kind per account: the newest.
    pub async fn issue_token(&mut self, account: &Id, purpose: Purpose) -> Result<String, Fail> {
        let (kind, address, ttl) = match &purpose {
            Purpose::Verify { address } => ("verify", Some(address.clone()), crate::VERIFY_TTL),
            Purpose::Recover => ("recover", None, crate::RECOVER_TTL),
        };
        let acc = account.as_str();
        sqlx::query!(
            "DELETE FROM tokens WHERE account = ?1 AND purpose = ?2",
            acc,
            kind
        )
        .execute(&mut *self.tx)
        .await?;
        let (token, digest) = secret::token();
        let expires = sql(now() + ttl);
        sqlx::query!(
            "INSERT INTO tokens (digest, account, purpose, address, expires) VALUES (?1, ?2, ?3, ?4, ?5)",
            digest,
            acc,
            kind,
            address,
            expires
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(token)
    }

    /// Uses a link: it is gone whether it was still good or not.
    pub async fn take_token(&mut self, token: &str) -> Result<Option<Token>, Fail> {
        let digest = secret::digest(token);
        let t = self.find_token(&digest).await?;
        sqlx::query!("DELETE FROM tokens WHERE digest = ?1", digest)
            .execute(&mut *self.tx)
            .await?;
        Ok(t.filter(|t| t.expires > now()))
    }

    /// Whether a link was issued and not used yet, expired or not: what
    /// [`Db::take_token`] would remove. A look, for the doors to refuse a
    /// link nobody was sent without taking the write lock.
    pub async fn token_known(&mut self, token: &str) -> Result<bool, Fail> {
        Ok(self.find_token(&secret::digest(token)).await?.is_some())
    }

    async fn find_token(&mut self, digest: &str) -> Result<Option<Token>, Fail> {
        Ok(sqlx::query!(
            r#"SELECT digest AS "digest!", account, purpose, address, expires FROM tokens WHERE digest = ?1"#,
            digest
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .map(|r| Token {
            hash: r.digest,
            account: Id(r.account),
            purpose: if r.purpose == "verify" {
                Purpose::Verify {
                    address: r.address.unwrap_or_default(),
                }
            } else {
                Purpose::Recover
            },
            expires: unix(r.expires),
        }))
    }

    // ── leaving ──

    /// An account deleted, with what only it held: the households it is
    /// alone in (and their rabbits), its passkeys, codes, sessions, links
    /// and invitations. Refused while it is the last owner of a household
    /// others are in. Its lines of the audit trail lose it and the address.
    pub async fn delete_account(&mut self, account: &Id) -> Result<Removed, Fail> {
        let mine = self.households_of(account).await?;
        for (h, role) in &mine {
            let owners = h.members.iter().filter(|m| m.role == Role::Owner).count();
            if *role == Role::Owner && owners == 1 && h.members.len() > 1 {
                return Err("household_has_members".into());
            }
        }
        let mut removed = Removed::default();
        for (h, _) in mine {
            let gone = self.leave(&h.id, account).await?;
            removed.households.extend(gone.households);
            removed.rabbits.extend(gone.rabbits);
        }
        let acc = account.as_str();
        sqlx::query!("DELETE FROM accounts WHERE id = ?1", acc)
            .execute(&mut *self.tx)
            .await?;
        sqlx::query!(
            "UPDATE audit SET account = NULL, ip = NULL WHERE account = ?1",
            acc
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(removed)
    }

    /// Accounts made with an address to verify that never was, older than
    /// `UNVERIFIED_TTL`: deleted, with what they hold. The first account
    /// is never one of them, nor an account whose address came after its
    /// making (one that changed its address and has not verified the new
    /// one yet keeps everything: it had a life before).
    pub async fn purge_unverified(&mut self) -> Result<Removed, Fail> {
        let horizon = sql(now().saturating_sub(crate::UNVERIFIED_TTL));
        let ids = sqlx::query_scalar!(
            r#"SELECT id AS "id!" FROM accounts
               WHERE email IS NOT NULL AND email_verified = 0 AND admin = 0 AND created < ?1
                 AND email_since IS NOT NULL AND email_since <= created + 60"#,
            horizon
        )
        .fetch_all(&mut *self.tx)
        .await?;
        let mut removed = Removed::default();
        for id in ids {
            // one others rely on (the owner of a household with members) stays
            if let Ok(gone) = self.delete_account(&Id(id)).await {
                removed.households.extend(gone.households);
                removed.rabbits.extend(gone.rabbits);
            }
        }
        Ok(removed)
    }

    /// Forgets what has expired: sessions, links, invitations, audit
    /// lines older than a year.
    pub async fn prune(&mut self) -> Result<(), Fail> {
        let at = sql(now());
        let (max, idle, rec) = (
            sql(crate::SESSION_MAX),
            sql(crate::SESSION_IDLE),
            sql(crate::RECOVERY_SESSION),
        );
        sqlx::query!(
            "DELETE FROM sessions WHERE (kind = 'full' AND (created + ?2 <= ?1 OR seen + ?3 <= ?1)) OR (kind = 'recovery' AND created + ?4 <= ?1)",
            at,
            max,
            idle,
            rec
        )
        .execute(&mut *self.tx)
        .await?;
        sqlx::query!("DELETE FROM tokens WHERE expires <= ?1", at)
            .execute(&mut *self.tx)
            .await?;
        sqlx::query!("DELETE FROM invitations WHERE expires <= ?1", at)
            .execute(&mut *self.tx)
            .await?;
        let horizon = sql(now().saturating_sub(crate::audit::RETENTION));
        sqlx::query!("DELETE FROM audit WHERE at < ?1", horizon)
            .execute(&mut *self.tx)
            .await?;
        Ok(())
    }

    // ── signing (migrations/0005_signing.sql) ──

    /// The seq and signature a body has in `key`'s signed set, under `mark`.
    pub async fn signature_of(
        &mut self,
        key: &str,
        mark: &str,
        body: &str,
    ) -> Result<Option<(u32, Vec<u8>)>, Fail> {
        Ok(sqlx::query!(
            "SELECT seq, signature FROM signed WHERE key = ?1 AND mark = ?2 AND body = ?3",
            key,
            mark,
            body
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .map(|r| (u32::try_from(r.seq).unwrap_or(u32::MAX), r.signature)))
    }

    /// `key`'s signed set: (mark, body digest) pairs, sorted.
    pub async fn signed_set(&mut self, key: &str) -> Result<Vec<(String, String)>, Fail> {
        Ok(sqlx::query!(
            "SELECT mark, body FROM signed WHERE key = ?1 ORDER BY mark, body",
            key
        )
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .map(|r| (r.mark, r.body))
        .collect())
    }

    /// Takes the next seq of `key`'s sequence: 1 for a key never used.
    /// Refused once the sequence is spent (2^32 - 1 sets).
    pub async fn next_seq(&mut self, key: &str) -> Result<u32, Fail> {
        let last = sqlx::query_scalar!(
            "INSERT INTO signing_seq (key, last) VALUES (?1, 1) ON CONFLICT (key) DO UPDATE SET last = last + 1 RETURNING last",
            key
        )
        .fetch_one(&mut *self.tx)
        .await?;
        u32::try_from(last).map_err(|_| Fail::Refused("seq_spent"))
    }

    /// Replaces `key`'s signed set: (mark, body digest, signature), all at
    /// `seq`.
    pub async fn replace_signed(
        &mut self,
        key: &str,
        seq: u32,
        set: &[(String, String, Vec<u8>)],
    ) -> Result<(), Fail> {
        let (seq, at) = (i64::from(seq), sql(now()));
        sqlx::query!("DELETE FROM signed WHERE key = ?1", key)
            .execute(&mut *self.tx)
            .await?;
        for (mark, body, signature) in set {
            sqlx::query!(
                "INSERT INTO signed (key, mark, body, seq, signature, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                key,
                mark,
                body,
                seq,
                signature,
                at
            )
            .execute(&mut *self.tx)
            .await?;
        }
        Ok(())
    }

    // ── the audit trail ──

    pub async fn audit(&mut self, e: &Entry) -> Result<(), Fail> {
        let (at, acc, hid) = (
            sql(e.at),
            e.account.as_ref().map(Id::as_str),
            e.household.as_ref().map(Id::as_str),
        );
        sqlx::query!(
            "INSERT INTO audit (at, action, account, household, rabbit, ip) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            at,
            e.action,
            acc,
            hid,
            e.rabbit,
            e.ip
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// The trail, oldest first; one account's when `of` is given.
    pub async fn audit_entries(&mut self, of: Option<&Id>) -> Result<Vec<Entry>, Fail> {
        let of = of.map(Id::as_str);
        Ok(sqlx::query!(
            "SELECT at, action, account, household, rabbit, ip FROM audit WHERE ?1 IS NULL OR account = ?1 ORDER BY at, id",
            of
        )
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .map(|r| Entry {
            at: unix(r.at),
            action: r.action,
            account: r.account.map(Id),
            household: r.household.map(Id),
            rabbit: r.rabbit,
            ip: r.ip,
        })
        .collect())
    }

    /// Moves an account's creation back in time (tests of expiry).
    #[doc(hidden)]
    pub async fn backdate(&mut self, id: &str, created: i64) {
        // its address's date moves with it, as if both were that old
        sqlx::query(
            "UPDATE accounts SET email_since = email_since - (created - ?2), created = ?2 WHERE id = ?1",
        )
            .bind(id)
            .bind(created)
            .execute(&mut *self.tx)
            .await
            .expect("backdate");
    }

    // ── the JSON state of before ──

    /// Everything a JSON state held, into this (empty) database.
    pub async fn import(&mut self, data: &crate::legacy::Data) -> Result<(), Fail> {
        self.rabbits_changed = true;
        for a in &data.accounts {
            let (id, key, created, handle) = (
                a.id.as_str(),
                login_key(&a.login),
                sql(a.created),
                a.handle.to_string(),
            );
            let email = a.email.as_ref().map(|e| e.address.as_str());
            let verified = a.email.as_ref().is_some_and(|e| e.verified);
            let since = a.email.as_ref().map(|e| sql(e.since));
            sqlx::query!(
                "INSERT INTO accounts (id, login, login_key, created, admin, handle, password, locale, email, email_verified, email_since)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                id,
                a.login,
                key,
                created,
                a.admin,
                handle,
                a.password,
                a.locale,
                email,
                verified,
                since
            )
            .execute(&mut *self.tx)
            .await?;
            for p in &a.passkeys {
                self.add_passkey(&a.id, p).await?;
            }
            self.set_recovery(&a.id, &a.recovery).await?;
        }
        for h in &data.households {
            let (hid, created) = (h.id.as_str(), sql(h.created));
            sqlx::query!(
                "INSERT INTO households (id, name, created) VALUES (?1, ?2, ?3)",
                hid,
                h.name,
                created
            )
            .execute(&mut *self.tx)
            .await?;
            for m in &h.members {
                let (acc, role, since) = (m.account.as_str(), role_text(m.role), sql(m.since));
                sqlx::query!(
                    "INSERT INTO members (household, account, role, since) VALUES (?1, ?2, ?3, ?4)",
                    hid,
                    acc,
                    role,
                    since
                )
                .execute(&mut *self.tx)
                .await?;
            }
        }
        for o in &data.rabbits {
            let (hid, at, by, kid, issued) = (
                o.household.as_str(),
                sql(o.claimed),
                o.claimed_by.as_ref().map(Id::as_str),
                o.key.id.as_str(),
                sql(o.key.issued),
            );
            sqlx::query!(
                "INSERT INTO rabbits (mac, household, claimed, claimed_by, key_id, key_secret, key_issued) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                o.mac,
                hid,
                at,
                by,
                kid,
                o.key.secret,
                issued
            )
            .execute(&mut *self.tx)
            .await?;
        }
        for i in &data.invitations {
            let (id, hid, by, created, expires) = (
                i.id.as_str(),
                i.household.as_ref().map(Id::as_str),
                i.by.as_str(),
                sql(i.created),
                sql(i.expires),
            );
            sqlx::query!(
                "INSERT INTO invitations (id, digest, household, by_account, created, expires) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                id,
                i.hash,
                hid,
                by,
                created,
                expires
            )
            .execute(&mut *self.tx)
            .await?;
        }
        for s in &data.sessions {
            let (id, acc, kind, created, seen) = (
                s.id.as_str(),
                s.account.as_str(),
                kind_text(s.kind),
                sql(s.created),
                sql(s.seen),
            );
            sqlx::query!(
                "INSERT INTO sessions (id, digest, account, kind, created, seen, ip, agent) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                id,
                s.hash,
                acc,
                kind,
                created,
                seen,
                s.ip,
                s.agent
            )
            .execute(&mut *self.tx)
            .await?;
        }
        for t in &data.tokens {
            let (kind, address) = match &t.purpose {
                Purpose::Verify { address } => ("verify", Some(address.clone())),
                Purpose::Recover => ("recover", None),
            };
            let (acc, expires) = (t.account.as_str(), sql(t.expires));
            sqlx::query!(
                "INSERT INTO tokens (digest, account, purpose, address, expires) VALUES (?1, ?2, ?3, ?4, ?5)",
                t.hash,
                acc,
                kind,
                address,
                expires
            )
            .execute(&mut *self.tx)
            .await?;
        }
        Ok(())
    }
}

/// Whether an account can still get in once `without` is gone: a
/// passkey left, or a password where passwords are a way in.
pub fn way_in(a: &Account, passwords: bool, without: Option<&Id>) -> bool {
    a.passkeys.iter().any(|p| Some(&p.id) != without) || (passwords && a.password.is_some())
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
