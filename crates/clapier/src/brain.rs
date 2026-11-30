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

fn bytes_response(bytes: Vec<u8>, extra: Option<(&'static str, String)>) -> Response<Body> {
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
    if let Some((name, value)) = extra
        && let Ok(v) = HeaderValue::from_str(&value)
    {
        h.insert(name, v);
    }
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
    // the signature of what is served, for a boot that checks it
    // (docs/line.md, "Signed bytecode")
    let signature = Some((
        crate::keys::SIGNATURE_HEADER,
        app.line.keys.signer.sign_hex(&bytes),
    ));
    let mut resp = bytes_response(bytes, signature);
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
