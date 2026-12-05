//! Signing what clapier hands a rabbit, as lapin 0.2 checks it (nabgcc's
//! `docs/lapin-natives.md`, "Signed programs and images"):
//!
//! ```text
//! body ‖ seq (4 bytes, big-endian) ‖ r (32) ‖ s (32) ‖ mark
//! ```
//!
//! ECDSA P-256 over SHA-256(body ‖ seq ‖ mark), with the program key;
//! the mark is `LPRG` for a program (`bc.jsp`'s bytecode) and `LFWR` for
//! a firmware image. The rabbit keeps the highest seq it has taken,
//! refuses a lower one (a rollback by whoever can answer in our place),
//! and writes its flash only when the seq rises. So:
//!
//! - **seq is one sequence per program key**, programs and images alike,
//!   kept in the database (`signing_seq`): it only rises.
//! - **A body keeps its seq and signature once signed** (`signed`): the
//!   same garenne served at every start is the same bytes, and the rabbit
//!   writes nothing. ECDSA is randomised, so the signature is kept too: a
//!   firmware image's length and checksum, announced before the rabbit
//!   fetches it, must match what it fetches.
//! - **A body that a rabbit would refuse is signed again**: the highest
//!   seq handed to each rabbit is kept (`signed_for`); a body whose seq is
//!   below it (the release rolled back, a rabbit unpinned, an image flashed
//!   since) takes the next seq. A deliberate rollback is thus signed above
//!   whatever the rabbit took, and every rabbit that runs that body writes
//!   its flash once.

use crate::AppState;
use crate::keys::{self, TRAILER};

/// What signing needs: the key, the database.
fn key_id(app: &AppState) -> String {
    app.line.keys.signer.public_hex()
}

fn fail(e: clapier_accounts::store::Fail) -> anyhow::Error {
    anyhow::anyhow!("signing: the database: {e:?}")
}

/// The trailer for `body` under `mark`, for the rabbit `mac` if known:
/// the one kept, or a new one with the next seq.
pub async fn trailer(
    app: &AppState,
    mark: &[u8; 4],
    body: &[u8],
    mac: Option<&str>,
) -> anyhow::Result<[u8; TRAILER]> {
    let key = key_id(app);
    let mark_s = std::str::from_utf8(mark).expect("an ASCII mark");
    let digest =
        clapier_line::auth::hex(ring::digest::digest(&ring::digest::SHA256, body).as_ref());

    // most often: the same body, already signed, already handed
    {
        let mut d = app.store.read().await.map_err(fail)?;
        let kept = d.signature_of(&key, mark_s, &digest).await.map_err(fail)?;
        let handed = match mac {
            Some(mac) => d.seq_handed(&key, mac).await.map_err(fail)?,
            None => None,
        };
        if let Some((seq, sig)) = &kept
            && handed.is_none_or(|h| *seq >= h)
            && (mac.is_none() || handed == Some(*seq))
            && let Ok(sig) = <[u8; 64]>::try_from(sig.as_slice())
        {
            return Ok(keys::trailer(*seq, &sig, mark));
        }
    }

    // a new body, a rabbit not yet noted, or a rollback: in one write,
    // looked at again (another request may have signed it meanwhile)
    let mut d = app.store.write().await.map_err(fail)?;
    let kept = d.signature_of(&key, mark_s, &digest).await.map_err(fail)?;
    let handed = match mac {
        Some(mac) => d.seq_handed(&key, mac).await.map_err(fail)?,
        None => None,
    };
    let reuse = kept.and_then(|(seq, sig)| {
        let sig = <[u8; 64]>::try_from(sig.as_slice()).ok()?;
        handed.is_none_or(|h| seq >= h).then_some((seq, sig))
    });
    let (seq, sig) = match reuse {
        Some(found) => found,
        None => {
            let seq = d.next_seq(&key).await.map_err(fail)?;
            let sig = app.line.keys.signer.sign(body, seq, mark);
            d.keep_signature(&key, mark_s, &digest, seq, &sig)
                .await
                .map_err(fail)?;
            if let Some(h) = handed {
                tracing::info!(
                    "signed {mark_s} {} again at seq {seq}: a rabbit was handed {h}",
                    &digest[..12]
                );
            }
            (seq, sig)
        }
    };
    if let Some(mac) = mac {
        d.hand(&key, mac, seq).await.map_err(fail)?;
    }
    d.commit().await.map_err(fail)?;
    Ok(keys::trailer(seq, &sig, mark))
}

/// `body` signed under `mark`: body ‖ trailer. A body that already ends
/// with a trailer of ours (a file signed before) is signed from what
/// precedes it, so that it follows the sequence as any other.
pub async fn signed(
    app: &AppState,
    mark: &[u8; 4],
    body: &[u8],
    mac: Option<&str>,
) -> anyhow::Result<Vec<u8>> {
    let body = match keys::verify(app.line.keys.signer.key.public(), body, mark) {
        Some(_) => &body[..body.len() - TRAILER],
        None => body,
    };
    let t = trailer(app, mark, body, mac).await?;
    Ok([body, &t[..]].concat())
}
