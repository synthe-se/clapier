//! A rabbit's brain: which garenne it gets at each start.
//!
//! The rabbit fetches `/vl/bc.jsp` at every start. clapier answers, in
//! this order:
//!
//! 1. **its pin**: `rabbits/<mac>/garenne.pin` and `rabbits/<mac>/vl/bc.jsp`
//!    both there, the rabbit's own build (a canary, or a rabbit held
//!    back). Only whoever runs clapier writes there (`just deploy <mac>`);
//!    no route of the API does.
//! 2. **the tribe's**: `common/vl/bc.jsp`, when the one running clapier
//!    put one there (`just deploy`).
//! 3. **clapier's own** `garenne.bin` (`--garenne`), to a rabbit that
//!    names itself (`m=`): the build that came
//!    with this clapier. A new clapier brings its rabbits a new garenne
//!    at their next start, with nothing to run.
//! 4. Otherwise the content tree (a Violet base tree, say).
//!
//! Never a household's folder: a household keeps sounds and images, not
//! code for rabbits (its own or anyone's).
//!
//! A `bc.jsp` in a rabbit's folder without `garenne.pin` beside it is the
//! copy older clapiers installed at adoption: it is no longer served.
//!
//! Rolling back: put the previous `garenne.bin` back (every release
//! archive carries one) and restart clapier, or pin the rabbits that
//! need it. A rabbit cannot be bricked by a bad garenne: its boot fetches
//! `bc.jsp` again at every start.
//!
//! **Signed.** Whatever the source, a `bc.jsp` shaped as the boot takes
//! it (`amber`, 8 hex digits of length, the bytecode, `Mind`) is served
//! with the program's trailer inside the container, after the bytecode,
//! the length covering both (`signing.rs`). lapin 0.2 given a program key
//! checks it; r3, lapin 0.1 and a rabbit given no key run the same file,
//! their loader taking the bytecode's length from its own header. A
//! rolled-back garenne is signed again above what the rabbit took.

use std::path::{Path, PathBuf};

use axum::{
    body::Body,
    http::{HeaderValue, Method, Response, StatusCode, Uri, header},
};

use crate::AppState;

/// Where a rabbit's brain came from, for the log and the tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Pinned,
    Tribe,
    Release,
}

/// Whether `uri` asks for the bytecode (`/vl/bc.jsp`, however slashed).
pub fn is_brain(uri: &Uri) -> bool {
    let parts: Vec<&str> = uri.path().split('/').filter(|p| !p.is_empty()).collect();
    parts == ["vl", "bc.jsp"]
}

/// The file a rabbit gets, or `None` for the content tree to answer.
pub fn choose(app: &AppState, mac: Option<&str>) -> Option<(Source, PathBuf)> {
    if let (Some(overlay), Some(mac)) = (&app.tree.overlay, mac) {
        let burrow = overlay.join("rabbits").join(mac);
        let own = burrow.join("vl/bc.jsp");
        if burrow.join("garenne.pin").is_file() && own.is_file() {
            return Some((Source::Pinned, own));
        }
    }
    if let Some(overlay) = &app.tree.overlay {
        let tribe = overlay.join("common/vl/bc.jsp");
        if tribe.is_file() {
            return Some((Source::Tribe, tribe));
        }
    }
    // only to a rabbit that names itself, as adoption always was
    mac?;
    app.garenne
        .as_ref()
        .filter(|p| p.is_file())
        .map(|p| (Source::Release, p.clone()))
}

fn bytes_response(bytes: Vec<u8>) -> Response<Body> {
    let len = bytes.len();
    let mut resp = Response::new(Body::from(bytes));
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    h.insert(header::CONNECTION, HeaderValue::from_static("close"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    resp
}

/// Where the bytecode is in a `bc.jsp`, as the boot finds it
/// (`getbytecode`): `amber`, 8 hex digits of length, that many bytes,
/// `Mind`.
pub fn container(file: &[u8]) -> Option<std::ops::Range<usize>> {
    let digits = std::str::from_utf8(file.strip_prefix(b"amber")?.get(..8)?).ok()?;
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let len = usize::from_str_radix(digits, 16).ok()?;
    let end = 13usize.checked_add(len)?;
    (file.get(end..end.checked_add(4)?)? == b"Mind").then_some(13..end)
}

/// `file` (an operator's: clapier chose it) with its bytecode signed
/// inside the container; unchanged if it is not shaped as a `bc.jsp`, or
/// not in the signed set (a rabbit given a key then refuses it and runs
/// what it ran).
pub async fn signed(app: &AppState, file: Vec<u8>) -> Vec<u8> {
    let Some(inner) = container(&file) else {
        tracing::warn!("a bc.jsp that is not an amber container: served unsigned");
        return file;
    };
    match crate::signing::signed(app, crate::keys::PROGRAM, &file[inner.clone()]).await {
        Ok(Some(body)) => {
            let mut out = Vec::with_capacity(body.len() + 17 + file.len() - inner.end - 4);
            out.extend_from_slice(b"amber");
            out.extend_from_slice(format!("{:08x}", body.len()).as_bytes());
            out.extend_from_slice(&body);
            // `Mind`, and whatever followed it
            out.extend_from_slice(&file[inner.end..]);
            out
        }
        Ok(None) => {
            tracing::warn!("a bc.jsp not in the signed set: served unsigned");
            file
        }
        Err(e) => {
            tracing::error!("bc.jsp served unsigned: {e:#}");
            file
        }
    }
}

/// A `bc.jsp` the content tree answered (no garenne of clapier's for
/// this rabbit), signed as clapier's own.
pub async fn sign_response(app: &AppState, resp: Response<Body>) -> Response<Body> {
    if resp.status() != StatusCode::OK {
        return resp;
    }
    let (parts, body) = resp.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, 4 << 20).await else {
        return Response::from_parts(parts, Body::empty());
    };
    let bytes = signed(app, bytes.to_vec()).await;
    let mut resp = Response::from_parts(parts, Body::empty());
    resp.headers_mut()
        .insert(header::CONTENT_LENGTH, HeaderValue::from(bytes.len()));
    *resp.body_mut() = Body::from(bytes);
    resp
}

/// The brain for this request, or `None` when the content tree answers.
pub async fn serve(
    app: &AppState,
    method: &Method,
    uri: &Uri,
    mac: Option<&str>,
) -> Option<Response<Body>> {
    if !is_brain(uri) || (*method != Method::GET && *method != Method::HEAD) {
        return None;
    }
    let (source, path) = choose(app, mac)?;
    let bytes = tokio::fs::read(&path).await.ok()?;
    if let Some(mac) = mac {
        tracing::debug!("🐰 {mac} brain: {source:?} {}", path.display());
    }
    // signed inside its container, for lapin 0.2 (docs/line.md)
    let bytes = signed(app, bytes).await;
    let mut resp = bytes_response(bytes);
    *resp.status_mut() = StatusCode::OK;
    Some(resp)
}

/// Pins a rabbit to `bin` (what `just deploy <mac>` does by hand).
pub fn pin(overlay: &Path, mac: &str, bin: &[u8]) -> std::io::Result<()> {
    let burrow = overlay.join("rabbits").join(mac);
    std::fs::create_dir_all(burrow.join("vl"))?;
    let tmp = burrow.join("vl/.bc.jsp.tmp");
    std::fs::write(&tmp, bin)?;
    std::fs::rename(&tmp, burrow.join("vl/bc.jsp"))?;
    std::fs::write(burrow.join("garenne.pin"), "pinned\n")
}
