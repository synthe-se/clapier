//! Signing what clapier hands a rabbit, as lapin 0.2 checks it (nabgcc's
//! `docs/lapin-natives.md`, "Signed programs and images"):
//!
//! ```text
//! body ‖ seq (4 bytes, big-endian) ‖ r (32) ‖ s (32) ‖ mark
//! ```
//!
//! ECDSA P-256 over SHA-256(body ‖ seq ‖ mark), with the program key;
//! the mark is `LPRG` for a program (`bc.jsp`'s bytecode) and `LFWR` for
//! a firmware image. The rabbit keeps the highest seq it has taken, of
//! programs and images alike, refuses a lower one (a rollback by whoever
//! can answer in our place), and writes its flash only when it rises.
//!
//! **What is signed: the operator's artifacts, and nothing else.** The
//! set is found by looking at the places only the one running clapier
//! writes ([`operator_artifacts`]): clapier's own garenne (`--garenne`),
//! the tribe's `bc.jsp`, the rabbits' folders (`just deploy`), the base
//! tree's `bc.jsp`, and the tribe's firmware images (`common/vl/fw`, fed
//! by `--lapin`). A household's upload is never signed, whatever asks
//! for it: what gets signed is never chosen by a request.
//!
//! **The signed set moves together.** All of it is signed at one seq, the
//! key's last, and kept in the database (`signed`). When the set changes
//! (a new build, a new image, a build put back), the next seq is taken and
//! the whole set is signed again at it. So everything served is always at
//! the highest seq ever signed: a rabbit that took an image at N+1 still
//! takes garenne (at N+1 too), a rolled-back garenne reaches the rabbits
//! (above what they ran), and each rabbit writes its flash once per change.
//!
//! **Serving reads.** A body is served with the trailer its set holds; the
//! same garenne at every start is the same bytes. Nothing is written for a
//! request: the set is signed at start, and again only when an operator's
//! file is found changed (a served body missing from the set), which no
//! request can cause.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::SystemTime;

use crate::AppState;
use crate::keys::{self, FIRMWARE, PROGRAM, TRAILER};

/// One look at the operator's files at a time; and none while they are as
/// the last look found them (their names, sizes and times).
#[derive(Default)]
pub struct Signing {
    last: tokio::sync::Mutex<Option<Fingerprint>>,
}

type Fingerprint = Vec<(PathBuf, u64, Option<SystemTime>)>;

/// An artifact by (mark, digest): its mark and bare body.
type Wanted = BTreeMap<(String, String), (&'static [u8; 4], Vec<u8>)>;

fn key_id(app: &AppState) -> String {
    app.line.keys.signer.public_hex()
}

fn fail(e: clapier_accounts::store::Fail) -> anyhow::Error {
    anyhow::anyhow!("signing: the database: {e:?}")
}

fn digest(body: &[u8]) -> String {
    clapier_line::auth::hex(ring::digest::digest(&ring::digest::SHA256, body).as_ref())
}

fn mark_str(mark: &[u8; 4]) -> &'static str {
    if mark == PROGRAM { "LPRG" } else { "LFWR" }
}

/// `body` without a trailer of ours it may already end with (a file
/// copied from what was served): what is signed is always the bare body.
fn bare_with<'a>(public: &[u8], mark: &[u8; 4], body: &'a [u8]) -> &'a [u8] {
    match keys::verify(public, body, mark) {
        Some(_) => &body[..body.len() - TRAILER],
        None => body,
    }
}

fn bare<'a>(app: &AppState, mark: &[u8; 4], body: &'a [u8]) -> &'a [u8] {
    bare_with(app.line.keys.signer.key.public(), mark, body)
}

/// Where the operator's artifacts are: the places no route of clapier
/// writes.
#[derive(Clone)]
pub struct Places {
    pub garenne: Option<PathBuf>,
    pub base: Option<PathBuf>,
    pub overlay: Option<PathBuf>,
    /// The program key, to recognise a trailer of ours.
    pub public: Vec<u8>,
}

impl Places {
    pub fn of(app: &AppState) -> Places {
        Places {
            garenne: app.garenne.clone(),
            base: app.tree.base.clone(),
            overlay: app.tree.overlay.clone(),
            public: app.line.keys.signer.key.public().to_vec(),
        }
    }
}

/// The files that may hold the operator's artifacts: (mark, path).
fn operator_files(places: &Places) -> Vec<(&'static [u8; 4], PathBuf)> {
    let mut out = Vec::new();
    if let Some(garenne) = &places.garenne {
        out.push((PROGRAM, garenne.clone()));
    }
    if let Some(base) = &places.base {
        out.push((PROGRAM, base.join("vl/bc.jsp")));
    }
    if let Some(overlay) = &places.overlay {
        out.push((PROGRAM, overlay.join("common/vl/bc.jsp")));
        // pinned builds, and the copies older clapiers left (the content
        // tree may still serve one where clapier has no garenne of its own)
        if let Ok(dirs) = std::fs::read_dir(overlay.join("rabbits")) {
            for d in dirs.flatten() {
                let bc = d.path().join("vl/bc.jsp");
                if bc.is_file() {
                    out.push((PROGRAM, bc));
                }
            }
        }
        if let Ok(files) = std::fs::read_dir(crate::firmware::dir(overlay)) {
            for f in files.flatten() {
                let name = f.file_name().to_string_lossy().into_owned();
                if crate::firmware::listed_name(&name).is_some() {
                    out.push((FIRMWARE, f.path()));
                }
            }
        }
    }
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

fn fingerprint(places: &Places) -> Fingerprint {
    operator_files(places)
        .into_iter()
        .map(|(_, path)| {
            let meta = std::fs::metadata(&path).ok();
            let len = meta.as_ref().map_or(0, |m| m.len());
            let at = meta.and_then(|m| m.modified().ok());
            (path, len, at)
        })
        .collect()
}

/// Every artifact of the operator's that clapier serves signed: (mark,
/// bare body).
pub fn operator_artifacts(places: &Places) -> Vec<(&'static [u8; 4], Vec<u8>)> {
    let public = places.public.as_slice();
    let mut out = Vec::new();
    for (mark, path) in operator_files(places) {
        let Ok(file) = std::fs::read(&path) else {
            continue;
        };
        if mark == PROGRAM {
            if let Some(inner) = crate::brain::container(&file) {
                out.push((PROGRAM, bare_with(public, PROGRAM, &file[inner]).to_vec()));
            }
        } else {
            let bin = bare_with(public, FIRMWARE, &file).to_vec();
            if crate::firmware::check(&bin).is_ok() {
                out.push((FIRMWARE, bin));
            }
        }
    }
    out
}

async fn fingerprint_of(app: &AppState) -> anyhow::Result<Fingerprint> {
    let places = Places::of(app);
    tokio::task::spawn_blocking(move || fingerprint(&places))
        .await
        .map_err(|e| anyhow::anyhow!("signing: the look at the files: {e}"))
}

/// Looks at the operator's artifacts, and signs the whole set again at
/// the next seq if it is not the one signed. True when it signed.
pub async fn refresh(app: &AppState) -> anyhow::Result<bool> {
    let mut last = app.signing.last.lock().await;
    let fp = fingerprint_of(app).await?;
    let changed = refresh_locked(app).await?;
    *last = Some(fp);
    Ok(changed)
}

async fn refresh_locked(app: &AppState) -> anyhow::Result<bool> {
    // the files, off the runtime's threads
    let places = Places::of(app);
    let artifacts = tokio::task::spawn_blocking(move || operator_artifacts(&places))
        .await
        .map_err(|e| anyhow::anyhow!("signing: the look at the files: {e}"))?;
    let mut want: Wanted = BTreeMap::new();
    for (mark, body) in artifacts {
        want.insert((mark_str(mark).to_string(), digest(&body)), (mark, body));
    }
    let wanted: Vec<(String, String)> = want.keys().cloned().collect();
    let key = key_id(app);
    {
        let mut d = app.store.read().await.map_err(fail)?;
        if d.signed_set(&key).await.map_err(fail)? == wanted {
            return Ok(false);
        }
    }
    let mut d = app.store.write().await.map_err(fail)?;
    if d.signed_set(&key).await.map_err(fail)? == wanted {
        return Ok(false);
    }
    let seq = d.next_seq(&key).await.map_err(fail)?;
    let set: Vec<(String, String, Vec<u8>)> = want
        .into_iter()
        .map(|((mark, digest), (m, body))| {
            let sig = app.line.keys.signer.sign(&body, seq, m);
            (mark, digest, sig.to_vec())
        })
        .collect();
    d.replace_signed(&key, seq, &set).await.map_err(fail)?;
    d.commit().await.map_err(fail)?;
    tracing::info!("signed {} program(s) and image(s) at seq {seq}", set.len());
    Ok(true)
}

/// The trailer `body` has in the signed set, if it is in it. Reads only.
pub async fn trailer(
    app: &AppState,
    mark: &[u8; 4],
    body: &[u8],
) -> anyhow::Result<Option<[u8; TRAILER]>> {
    let mut d = app.store.read().await.map_err(fail)?;
    let kept = d
        .signature_of(&key_id(app), mark_str(mark), &digest(body))
        .await
        .map_err(fail)?;
    Ok(kept.and_then(|(seq, sig)| {
        let sig = <[u8; 64]>::try_from(sig.as_slice()).ok()?;
        Some(keys::trailer(seq, &sig, mark))
    }))
}

/// An operator's `body` (the caller says it is one: a brain clapier
/// chose, one of the tribe's images) as served: body ‖ trailer. `None`
/// when it is not in the signed set even after a look at the operator's
/// files: it is then served unsigned, and a rabbit given a key refuses it.
pub async fn signed(
    app: &AppState,
    mark: &[u8; 4],
    body: &[u8],
) -> anyhow::Result<Option<Vec<u8>>> {
    let body = bare(app, mark, body);
    let with = |t: [u8; TRAILER]| [body, &t[..]].concat();
    if let Some(t) = trailer(app, mark, body).await? {
        return Ok(Some(with(t)));
    }
    // not in the set: an operator's file changed since the last look
    {
        let mut last = app.signing.last.lock().await;
        // a look under way may have signed it
        if let Some(t) = trailer(app, mark, body).await? {
            return Ok(Some(with(t)));
        }
        // the operator's files as the last look found them: not one of theirs
        let fp = fingerprint_of(app).await?;
        if last.as_ref() == Some(&fp) {
            return Ok(None);
        }
        refresh_locked(app).await?;
        *last = Some(fp);
    }
    Ok(trailer(app, mark, body).await?.map(with))
}
