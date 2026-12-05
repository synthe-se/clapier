//! Letting go: a rabbit given away or deleted, a person taking their
//! data with them, an account deleted. Each removes what it says, on
//! disk and in memory:
//!
//! - **a rabbit let go**: its ownership and key, its name, where its ears
//!   stand, its choreographies, its lines of the journal. Its garenne
//!   stays (it keeps working, owned by nobody until claimed again).
//! - **a household gone** (its last member left): its rabbits let go as
//!   above, its sounds and firmware images, its invitations.
//! - **an account deleted**: its households where it was alone (as
//!   above), its memberships elsewhere, its passkeys, password, recovery
//!   codes, address, sessions, pending links and invitations; its lines
//!   of the audit trail lose the account and the address.

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use clapier_accounts::{Id, Removed, audit::Entry};
use serde::Deserialize;

use crate::access::Signed;
use crate::{ApiError, AppState, household_dir, mac_ok, read_ears_up, read_name};

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/account/export", get(api_export))
        .route("/api/account/delete", post(api_delete))
}

/// Removes from disk and memory what `removed` names.
pub async fn clean(app: &AppState, removed: &Removed) {
    for mac in &removed.rabbits {
        forget_rabbit(app, mac).await;
    }
    if let Some(overlay) = &app.tree.overlay {
        for h in &removed.households {
            let dir = household_dir(overlay, h);
            if let Err(e) = tokio::fs::remove_dir_all(&dir).await
                && e.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!("household {h}: files not removed: {e}");
            }
        }
    }
}

/// What the burrow keeps about a rabbit for its household, removed. Its
/// bytecode stays: the rabbit keeps working.
async fn forget_rabbit(app: &AppState, mac: &str) {
    app.journal.forget(mac);
    app.services.forget(mac);
    let Some(overlay) = &app.tree.overlay else {
        return;
    };
    let burrow = overlay.join("rabbits").join(mac);
    for file in ["name", "ears-up"] {
        let _ = tokio::fs::remove_file(burrow.join(file)).await;
    }
    let _ = tokio::fs::remove_dir_all(burrow.join("vl/chor")).await;
}

/// An owner lets a rabbit go: to give it away (its next person claims
/// it) or to be done with it.
pub async fn api_release(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path(mac): Path<String>,
) -> Result<StatusCode, ApiError> {
    if !mac_ok(&mac) {
        return Err(ApiError::new(StatusCode::BAD_REQUEST, "bad_mac"));
    }
    let owned = me.rabbit(&app, &mac).await?;
    me.owner_of(&app, &owned.household).await?;
    // told over its keyed line to forget its key while it still can be
    crate::line::before_release(&app, &mac).await;
    let mut d = app.store.write().await?;
    d.release(&mac).await?.ok_or("unknown_rabbit")?;
    d.commit().await?;
    clean(
        &app,
        &Removed {
            households: Vec::new(),
            rabbits: vec![mac.clone()],
        },
    )
    .await;
    app.audit(
        Entry::new("rabbit.released")
            .account(&me.account.id)
            .household(&owned.household)
            .rabbit(&mac)
            .ip(me.ip),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct DeleteRequest {
    /// The login, typed again.
    confirm: String,
    /// The password, for an account that has one.
    #[serde(default)]
    password: Option<String>,
}

async fn api_delete(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Json(req): Json<DeleteRequest>,
) -> Result<Response, ApiError> {
    if req.confirm.trim().to_lowercase() != me.account.login.to_lowercase() {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "confirm_login",
        ));
    }
    if let Some(kept) = me.account.password.clone() {
        let typed = req.password.unwrap_or_default();
        let ok = tokio::task::spawn_blocking(move || {
            clapier_accounts::secret::verify_password(&typed, &kept)
        })
        .await
        .unwrap_or(false);
        if !ok {
            return Err(ApiError::new(StatusCode::UNAUTHORIZED, "password_wrong"));
        }
    }
    // the account, what only it held, and its name in the audit trail, at once
    let mut d = app.store.write().await?;
    let removed = d.delete_account(&me.account.id).await?;
    d.audit(&Entry::new("account.deleted")).await?;
    d.commit().await?;
    clean(&app, &removed).await;
    Ok((
        [(header::SET_COOKIE, crate::access::closing_cookie(&app))],
        StatusCode::NO_CONTENT,
    )
        .into_response())
}

/// Everything the burrow keeps for this person, as a tar archive: the
/// account, each household they belong to (its members, its rabbits and
/// what is kept about them, its sounds and images), the requests their
/// rabbits made that the journal still remembers, the audit lines that
/// name them.
async fn api_export(State(app): State<Arc<AppState>>, me: Signed) -> Result<Response, ApiError> {
    let id = me.account.id.clone();
    let mut d = app.store.read().await?;
    let account = crate::accounts::account_view(&mut d, &id).await?;
    let mut households: Vec<serde_json::Value> = Vec::new();
    for (h, role) in d.households_of(&id).await? {
        let mut members = Vec::new();
        for m in &h.members {
            members.push(serde_json::json!({
                "login": d.account(&m.account).await?.map(|a| a.login),
                "role": m.role,
                "since": m.since,
            }));
        }
        let mut rabbits: Vec<serde_json::Value> = Vec::new();
        for o in d.rabbits_in(&h.id).await? {
            // what it does by itself: its clock, its services and their settings
            let clock = d.clock_of(&o.mac).await?;
            let services: Vec<serde_json::Value> = d
                .services_of(&o.mac)
                .await?
                .into_iter()
                .map(|s| {
                    serde_json::json!({
                        "kind": s.kind,
                        "enabled": s.enabled,
                        "settings": serde_json::from_str::<serde_json::Value>(&s.settings).unwrap_or_default(),
                        "last_run": s.last_run,
                    })
                })
                .collect();
            rabbits.push(serde_json::json!({
                "mac": o.mac,
                "claimed": o.claimed,
                "clock": clock.map(|c| serde_json::json!({ "tz": c.tz, "lang": c.lang })),
                "services": services,
            }));
        }
        households.push(serde_json::json!({
            "id": h.id,
            "name": h.name,
            "role": role,
            "created": h.created,
            "members": members,
            "rabbits": rabbits,
        }));
    }
    let audit = d.audit_entries(Some(&id)).await?;
    drop(d);
    let mut tar = Vec::new();
    tar.push(Part::Made(
        "clapier-export/account.json".into(),
        serde_json::to_vec_pretty(&account).unwrap_or_default(),
    ));
    let overlay = app.tree.overlay.clone();
    let mut macs = Vec::new();
    for mut h in households {
        let hid = h["id"].as_str().and_then(Id::parse).expect("an id");
        let base = format!("clapier-export/households/{hid}");
        if let Some(rabbits) = h["rabbits"].as_array_mut() {
            for r in rabbits {
                let mac = r["mac"].as_str().unwrap_or_default().to_string();
                if let Some(overlay) = &overlay {
                    r["name"] = serde_json::json!(read_name(overlay, &mac));
                    r["ears_up"] = serde_json::json!(read_ears_up(overlay, &mac));
                    add_folder(
                        &mut tar,
                        &overlay.join("rabbits").join(&mac).join("vl/chor"),
                        &format!("{base}/rabbits/{mac}/chor"),
                    )
                    .await;
                }
                macs.push(mac);
            }
        }
        tar.push(Part::Made(
            format!("{base}/household.json"),
            serde_json::to_vec_pretty(&h).unwrap_or_default(),
        ));
        if let Some(overlay) = &overlay {
            let dir = household_dir(overlay, &hid);
            add_folder(&mut tar, &dir.join("vl/sound"), &format!("{base}/sounds")).await;
            add_folder(&mut tar, &dir.join("vl/fw"), &format!("{base}/firmware")).await;
        }
    }
    let journal: Vec<serde_json::Value> = app
        .journal
        .snapshot()
        .into_iter()
        .filter(|h| h.mac.as_ref().is_some_and(|m| macs.contains(m)))
        .map(|h| {
            serde_json::json!({
                "seconds_ago": h.at.elapsed().as_secs(),
                "rabbit": h.mac,
                "peer": h.peer.to_string(),
                "method": h.method.to_string(),
                "uri": h.uri,
                "status": h.status.as_u16(),
            })
        })
        .collect();
    tar.push(Part::Made(
        "clapier-export/journal.json".into(),
        serde_json::to_vec_pretty(&journal).unwrap_or_default(),
    ));
    tar.push(Part::Made(
        "clapier-export/audit.json".into(),
        serde_json::to_vec_pretty(&audit).unwrap_or_default(),
    ));
    app.audit(Entry::new("account.exported").account(&id).ip(me.ip))
        .await;
    Ok((
        [
            (header::CONTENT_TYPE, "application/x-tar".to_string()),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"clapier-export.tar\"".to_string(),
            ),
            (header::CACHE_CONTROL, "no-store".to_string()),
        ],
        stream(tar),
    )
        .into_response())
}

async fn add_folder(tar: &mut Vec<Part>, dir: &std::path::Path, under: &str) {
    let Ok(mut entries) = tokio::fs::read_dir(dir).await else {
        return;
    };
    while let Ok(Some(e)) = entries.next_entry().await {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || !e.file_type().await.is_ok_and(|t| t.is_file()) {
            continue;
        }
        tar.push(Part::File(format!("{under}/{name}"), e.path()));
    }
}

/// What an archive holds, in order: bytes made for it (what is kept
/// about the person, a few kilobytes), or a file, read as it is sent.
pub enum Part {
    Made(String, Vec<u8>),
    File(String, std::path::PathBuf),
}

/// A file is read this much at a time.
pub const CHUNK: usize = 64 * 1024;

/// The archive of `parts`, written as it is sent: a file a chunk at a
/// time, four chunks waiting at most for a slow reader. An export holds
/// about 320 KiB in memory, whatever the size of the households' files
/// (50 MB each, and a person may be in several). A file that shrinks
/// meanwhile is completed with zeros, one that grows is cut at the size
/// its header said.
pub fn stream(parts: Vec<Part>) -> axum::body::Body {
    use tokio::io::AsyncReadExt as _;
    let (mut tx, body) = http_body_util::channel::Channel::<axum::body::Bytes>::new(4);
    tokio::spawn(async move {
        let pad = |len: u64| vec![0u8; ((512 - len % 512) % 512) as usize];
        for part in parts {
            match part {
                Part::Made(name, bytes) => {
                    let len = bytes.len() as u64;
                    for chunk in [header(&name, len).to_vec(), bytes, pad(len)] {
                        if tx.send_data(chunk.into()).await.is_err() {
                            return;
                        }
                    }
                }
                Part::File(name, path) => {
                    let Ok(mut file) = tokio::fs::File::open(&path).await else {
                        continue;
                    };
                    let Ok(len) = file.metadata().await.map(|m| m.len()) else {
                        continue;
                    };
                    if tx
                        .send_data(header(&name, len).to_vec().into())
                        .await
                        .is_err()
                    {
                        return;
                    }
                    let mut left = len;
                    while left > 0 {
                        let mut chunk = vec![0u8; left.min(CHUNK as u64) as usize];
                        let mut at = 0;
                        while at < chunk.len() {
                            match file.read(&mut chunk[at..]).await {
                                Ok(0) | Err(_) => break,
                                Ok(n) => at += n,
                            }
                        }
                        left -= chunk.len() as u64;
                        if tx.send_data(chunk.into()).await.is_err() {
                            return;
                        }
                    }
                    if tx.send_data(pad(len).into()).await.is_err() {
                        return;
                    }
                }
            }
        }
        let _ = tx.send_data(vec![0u8; 1024].into()).await;
    });
    axum::body::Body::new(body)
}

/// A ustar header: a plain file, its name up to 100 bytes (the export's
/// are short).
fn header(name: &str, size: u64) -> [u8; 512] {
    let mut head = [0u8; 512];
    let name = name.as_bytes();
    head[..name.len().min(100)].copy_from_slice(&name[..name.len().min(100)]);
    let mut field = |at: usize, len: usize, value: &str| {
        head[at..at + value.len().min(len)]
            .copy_from_slice(&value.as_bytes()[..value.len().min(len)]);
    };
    field(100, 8, "0000644\0");
    field(108, 8, "0000000\0");
    field(116, 8, "0000000\0");
    field(124, 12, &format!("{size:011o}\0"));
    field(136, 12, &format!("{:011o}\0", clapier_accounts::now()));
    field(156, 1, "0");
    field(257, 6, "ustar\0");
    field(263, 2, "00");
    head[148..156].fill(b' ');
    let sum: u32 = head.iter().map(|&b| u32::from(b)).sum();
    let sum = format!("{sum:06o}\0 ");
    head[148..156].copy_from_slice(sum.as_bytes());
    head
}

/// A ustar archive, written whole in memory: what [`stream`] sends, for
/// the tests.
#[derive(Default)]
pub struct Tar {
    out: Vec<u8>,
}

impl Tar {
    pub fn add(&mut self, name: &str, bytes: &[u8]) {
        self.out
            .extend_from_slice(&header(name, bytes.len() as u64));
        self.out.extend_from_slice(bytes);
        let pad = (512 - bytes.len() % 512) % 512;
        self.out.extend(std::iter::repeat_n(0u8, pad));
    }

    pub fn finish(mut self) -> Vec<u8> {
        self.out.extend(std::iter::repeat_n(0u8, 1024));
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tar_reads_back() {
        let mut tar = Tar::default();
        tar.add("a/b.txt", b"carotte");
        let out = tar.finish();
        assert_eq!(out.len() % 512, 0);
        assert_eq!(&out[..7], b"a/b.txt");
        assert_eq!(&out[257..262], b"ustar");
        assert_eq!(&out[512..519], b"carotte");
        // the checksum is the sum of the header with its own field as spaces
        let mut head = out[..512].to_vec();
        let kept = std::str::from_utf8(&head[148..154]).unwrap().to_string();
        head[148..156].fill(b' ');
        let sum: u32 = head.iter().map(|&b| u32::from(b)).sum();
        assert_eq!(u32::from_str_radix(&kept, 8).unwrap(), sum);
    }
}
