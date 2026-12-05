//! Messages between paired rabbits: from the web app, a short voice
//! recorded in the browser, or a sound of the household's library, sent
//! through one of the person's rabbits to its partner, which plays it
//! (`docs/partners.md`).
//!
//! - **The voice.** The browser records, decodes and resamples (Web
//!   Audio: no library), and sends a WAV: 16-bit PCM, mono, 32 kHz, at
//!   most [`VOICE_MAX_S`] seconds. The burrow makes it the MP3 a rabbit
//!   plays, as the services' voice does: LAME, a separate program (LGPL,
//!   never linked; `--lame`, found at start), mono, 32 kHz, CBR 48 kbit/s,
//!   one at a time, at the lowest priority, within [`ENCODE_TIMEOUT`].
//!   Without LAME there is no voice: library sounds only.
//! - **Where it waits.** In the partner's own folder,
//!   `rabbits/<mac>/vl/msg/`, which only that rabbit's fetches reach; the
//!   last [`KEPT`] are kept, older ones removed: a sender cannot fill
//!   another household's disk.
//! - **Now or never.** A partner away is said so (`rabbit_away`), and
//!   nothing is kept for it: as for the ears.
//! - **The wall.** A person sends through a rabbit they may drive, to its
//!   partner, which they never name: no rabbit is reached that a pair
//!   both households agreed to does not lead to.

use std::path::{Path as FsPath, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::StatusCode,
    routing::post,
};
use clapier_accounts::{Id, audit::Entry, limits::Rule};
use serde::Deserialize;

use crate::access::Signed;
use crate::{ApiError, AppState, household_dir, mac_ok, too_many};

/// The longest voice message, in seconds.
pub const VOICE_MAX_S: usize = 20;
/// Samples a second.
pub const RATE: u32 = 32_000;
/// Messages kept for a rabbit; older ones go.
pub const KEPT: usize = 3;
/// A sound of the library sent as a message: at most this big.
const SOUND_MAX: u64 = 4 * 1024 * 1024;
/// A person sends a few messages, not a stream of them.
const SEND: Rule = Rule::per_minutes(30, 10);

const WAV_MAX: usize = 44 + VOICE_MAX_S * RATE as usize * 2 + 4096;
/// LAME's longest allowed run for one message.
pub const ENCODE_TIMEOUT: Duration = Duration::from_secs(30);
/// And for a library's sound, minutes long.
const SOUND_ENCODE_TIMEOUT: Duration = Duration::from_secs(90);
/// What LAME may hand back: 20 s at 48 kbit/s, and room to spare.
const MP3_MAX: usize = VOICE_MAX_S * 6000 + 64 * 1024;

pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route(
        "/api/rabbits/{mac}/message",
        post(api_sound)
            .put(api_voice)
            .layer(DefaultBodyLimit::max(WAV_MAX)),
    )
}

/// The samples of a WAV the web app recorded: 16-bit PCM, mono, 32 kHz.
/// Anything else is refused, never guessed at, before LAME sees it.
pub fn pcm_of_wav(bytes: &[u8]) -> Result<Vec<i16>, &'static str> {
    let shape = "message_shape";
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(shape);
    }
    let mut at = 12;
    let mut format_ok = false;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let len = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().expect("4 bytes")) as usize;
        let body = at + 8;
        let end = body.checked_add(len).ok_or(shape)?;
        if id == b"fmt " {
            let f = bytes.get(body..body + 16).ok_or(shape)?;
            let word = |i: usize| u16::from_le_bytes([f[i], f[i + 1]]);
            let rate = u32::from_le_bytes([f[4], f[5], f[6], f[7]]);
            format_ok = word(0) == 1 && word(2) == 1 && rate == RATE && word(14) == 16;
            if !format_ok {
                return Err(shape);
            }
        } else if id == b"data" {
            if !format_ok {
                return Err(shape);
            }
            let data = bytes.get(body..end.min(bytes.len())).ok_or(shape)?;
            if data.len() / 2 > VOICE_MAX_S * RATE as usize {
                return Err("message_length");
            }
            if data.len() < 2 {
                return Err(shape);
            }
            return Ok(data
                .as_chunks::<2>()
                .0
                .iter()
                .map(|s| i16::from_le_bytes(*s))
                .collect());
        }
        // chunks are padded to an even length
        at = end + (len & 1);
    }
    Err(shape)
}

/// LAME, when this burrow has it: what makes a voice the rabbit's MP3.
pub struct Encoder {
    lame: Option<PathBuf>,
    /// One message at a time: the server's CPU is modest.
    turn: tokio::sync::Semaphore,
}

/// A program run at the lowest CPU priority (`nice -n 19` where there is
/// one), as the services' voice runs its own.
fn low_priority(program: &FsPath) -> tokio::process::Command {
    if cfg!(unix) && FsPath::new("/usr/bin/nice").is_file() {
        let mut c = tokio::process::Command::new("/usr/bin/nice");
        c.args(["-n", "19"]).arg(program);
        c
    } else {
        tokio::process::Command::new(program)
    }
}

/// Files of one encoding, removed whatever happens.
struct Work(Vec<PathBuf>);

impl Drop for Work {
    fn drop(&mut self) {
        for p in &self.0 {
            let _ = std::fs::remove_file(p);
        }
    }
}

impl Encoder {
    /// LAME, if `lame --version` runs; else no voice (said in the log).
    pub async fn detect(lame: Option<PathBuf>) -> Encoder {
        let lame = match lame {
            Some(lame) => {
                let runs = tokio::process::Command::new(&lame)
                    .arg("--version")
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .kill_on_drop(true)
                    .status();
                match tokio::time::timeout(Duration::from_secs(5), runs).await {
                    Ok(Ok(s)) if s.success() => Some(lame),
                    _ => {
                        tracing::warn!(
                            "no voice messages: {} does not run (library sounds only)",
                            lame.display()
                        );
                        None
                    }
                }
            }
            None => None,
        };
        Encoder {
            lame,
            turn: tokio::sync::Semaphore::new(1),
        }
    }

    /// A voice can be sent.
    pub fn ready(&self) -> bool {
        self.lame.is_some()
    }

    /// The MP3 of a WAV already checked (`pcm_of_wav`, or made here from
    /// a rabbit's own voice), made in `work`:
    /// mono, 32 kHz, CBR 48 kbit/s, no tag.
    async fn mp3(&self, wav: &[u8], work: &FsPath) -> Result<Vec<u8>, &'static str> {
        self.encode(wav, &[], MP3_MAX, ENCODE_TIMEOUT, work).await
    }

    /// An MP3 someone uploaded, made the rabbit's (`work` as above): mono,
    /// 32 kHz, CBR 48 kbit/s, no tag, whatever it was. A rabbit far from
    /// its clapier takes about 10 KB a second at best (its window is two
    /// segments, each answered from its bytecode): a voice at 6 KB/s
    /// plays, a song at 128 kbit/s stereo (16 KB/s) plays a note, then
    /// waits, then another. One already so is handed back as it is.
    pub async fn rabbit_mp3(&self, mp3: Vec<u8>, work: &FsPath) -> Result<Vec<u8>, &'static str> {
        if rabbit_shaped(&mp3) {
            return Ok(mp3);
        }
        self.encode(
            &mp3,
            &["--mp3input"],
            SOUND_MAX as usize,
            SOUND_ENCODE_TIMEOUT,
            work,
        )
        .await
    }

    async fn encode(
        &self,
        sound: &[u8],
        input: &[&str],
        most: usize,
        time: Duration,
        work: &FsPath,
    ) -> Result<Vec<u8>, &'static str> {
        let lame = self.lame.as_ref().ok_or("no_encoder")?;
        let _turn = self.turn.acquire().await.map_err(|_| "message_encoder")?;
        let id = Id::new();
        let (source, output) = (
            work.join(format!(".{id}.in")),
            work.join(format!(".{id}.out")),
        );
        let _work = Work(vec![source.clone(), output.clone()]);
        tokio::fs::write(&source, sound)
            .await
            .map_err(|_| "message_keep_failed")?;
        let status = tokio::time::timeout(
            time,
            low_priority(lame)
                .args(["--quiet", "-t"])
                .args(input)
                .args(["-m", "m", "--resample", "32", "--cbr", "-b", "48"])
                .arg(&source)
                .arg(&output)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .status(),
        )
        .await
        .map_err(|_| "message_encoder")?
        .map_err(|_| "message_encoder")?;
        if !status.success() {
            return Err("message_encoder");
        }
        let meta = tokio::fs::metadata(&output)
            .await
            .map_err(|_| "message_encoder")?;
        if meta.len() as usize > most {
            return Err("message_encoder");
        }
        let mp3 = tokio::fs::read(&output)
            .await
            .map_err(|_| "message_encoder")?;
        let mp3 = without_tags(mp3);
        if !crate::looks_like_mp3(&mp3) {
            return Err("message_encoder");
        }
        Ok(mp3)
    }
}

/// The frames alone: LAME carries a song's tags over (ID3v2 before the
/// first frame, ID3v1 in the last 128 bytes), and the rabbit's decoder
/// has no use for a title.
fn without_tags(mut mp3: Vec<u8>) -> Vec<u8> {
    if let [b'I', b'D', b'3', _, _, flags, a, b, c, d, ..] = mp3[..]
        && (a | b | c | d) & 0x80 == 0
    {
        let size = (a as usize) << 21 | (b as usize) << 14 | (c as usize) << 7 | d as usize;
        let footer = if flags & 0x10 != 0 { 10 } else { 0 };
        mp3.drain(..(10 + size + footer).min(mp3.len()));
    }
    if mp3.len() >= 128 && &mp3[mp3.len() - 128..mp3.len() - 125] == b"TAG" {
        mp3.truncate(mp3.len() - 128);
    }
    mp3
}

/// Already what the rabbit plays best, by its first frame: MPEG-1 Layer
/// III, 48 kbit/s, 32 kHz, mono, no tag before it.
fn rabbit_shaped(mp3: &[u8]) -> bool {
    matches!(mp3, [0xFF, b1, b2, b3, ..]
        if b1 & 0xFE == 0xFA && b2 >> 4 == 0b0011 && (b2 >> 2) & 3 == 0b10 && b3 >> 6 == 0b11)
}

/// The person's rabbit `mac`, and its partner: whom a message goes to;
/// with the household the rabbit is of.
async fn partner_through(app: &AppState, me: &Signed, mac: &str) -> Result<(Id, String), ApiError> {
    if !mac_ok(mac) {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "unknown_rabbit"));
    }
    let household = me.rabbit(app, mac).await?.household;
    app.limits
        .take(&format!("message:{}", me.account.id), SEND)
        .map_err(too_many)?;
    let partner = app
        .store
        .read()
        .await?
        .partner_of(mac)
        .await?
        .ok_or_else(|| ApiError::new(StatusCode::CONFLICT, "no_partner"))?
        .partner;
    if !crate::partners::reachable(app, &partner) {
        return Err(ApiError::new(StatusCode::CONFLICT, "rabbit_away"));
    }
    Ok((household, partner))
}

/// Keeps `mp3` in the partner's folder and has it play it.
async fn deliver(
    app: &AppState,
    me: &Signed,
    from: &str,
    partner: &str,
    mp3: Vec<u8>,
) -> Result<StatusCode, ApiError> {
    keep_and_play(app, partner, mp3).await?;
    app.audit(
        Entry::new("message.sent")
            .account(&me.account.id)
            .rabbit(from)
            .ip(me.ip),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

async fn keep_and_play(app: &AppState, partner: &str, mp3: Vec<u8>) -> Result<(), ApiError> {
    let Some(overlay) = app.tree.overlay.clone() else {
        return Err(ApiError::new(StatusCode::CONFLICT, "no_overlay"));
    };
    let dir = inbox(&overlay, partner);
    let name = format!("{}.mp3", Id::new());
    let kept = async {
        tokio::fs::create_dir_all(&dir).await?;
        let tmp = dir.join(format!(".{name}.tmp"));
        tokio::fs::write(&tmp, &mp3).await?;
        tokio::fs::rename(&tmp, dir.join(&name)).await?;
        prune(&dir).await
    }
    .await;
    if kept.is_err() {
        return Err(ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "message_keep_failed",
        ));
    }
    crate::order(app, partner, &format!("play /vl/msg/{name}")).await?;
    Ok(())
}

// ── a voice from the rabbit itself ──

/// The first garenne whose head, held, records a voice (`talk.mtl`).
const TALKS_FROM: [u32; 3] = [0, 20, 0];

/// Whether a garenne of this version knows the `talk` verb.
fn talks(version: &str) -> bool {
    let mut parts = version.split('.').map(|p| p.parse::<u32>().ok());
    match [(); 3].map(|()| parts.next().flatten()) {
        [Some(a), Some(b), Some(c)] => [a, b, c] >= TALKS_FROM,
        _ => false,
    }
}

/// How long the rabbit is given to answer a word on its voice.
const WORD_TIME: Duration = Duration::from_secs(5);

/// Tells the rabbit `mac`, on its keyed line, whether a hold on its head
/// talks (`talk on`: it has a partner, and this burrow can make a voice
/// an MP3) or stays its reboot (`talk off`). `only_on`: said only when
/// it talks (a line that comes up starts off by itself). Nothing waits
/// on it: a rabbit that never hears it keeps its reboot.
pub fn tell_talk(app: &Arc<AppState>, mac: &str, only_on: bool) {
    let (app, mac) = (app.clone(), mac.to_string());
    tokio::spawn(async move {
        let Some(line) = app.line.hub.line(&mac) else {
            return;
        };
        if !line.keyed || !talks(&line.version) {
            return;
        }
        let partner = match app.store.read().await {
            Ok(mut d) => d.partner_of(&mac).await.ok().flatten(),
            Err(_) => None,
        };
        let on = app.messages.ready() && partner.is_some();
        if on || !only_on {
            let verb = if on { "talk on" } else { "talk off" };
            let _ = app.line.hub.order_on(&mac, line.id, verb, WORD_TIME).await;
        }
    });
}

/// The same to a rabbit and to the partner it has now: after a pair is
/// made through a relation between two households.
pub fn tell_pair(app: &Arc<AppState>, mac: &str) {
    tell_talk(app, mac, false);
    let (app, mac) = (app.clone(), mac.to_string());
    tokio::spawn(async move {
        let partner = match app.store.read().await {
            Ok(mut d) => d.partner_of(&mac).await.ok().flatten(),
            Err(_) => None,
        };
        if let Some(p) = partner {
            tell_talk(&app, &p.partner, false);
        }
    });
}

/// A voice the rabbit `mac` recorded, its head held, and sent whole over
/// its keyed line `line` (docs/partners.md, "A voice from the rabbit"):
/// made an MP3 and played by its partner, as one sent from the web app.
/// The rabbit is told what became of it, on that line: `talk sent`,
/// `away` (its partner cannot be reached), `alone` (it has none), `wait`
/// (too many lately) or `failed`.
pub async fn from_rabbit(app: &Arc<AppState>, mac: &str, line: u64, rate: u16, adpcm: Vec<u8>) {
    let word = voice_said(app, mac, rate, &adpcm).await;
    tracing::info!(
        "🐰 {mac}: a voice of {} bytes from its head: {word}",
        adpcm.len()
    );
    let _ = app
        .line
        .hub
        .order_on(mac, line, &format!("talk {word}"), WORD_TIME)
        .await;
}

async fn voice_said(app: &Arc<AppState>, mac: &str, rate: u16, adpcm: &[u8]) -> &'static str {
    let partner = match app.store.read().await {
        Ok(mut d) => match d.partner_of(mac).await {
            Ok(p) => p.map(|p| p.partner),
            Err(_) => return "failed",
        },
        Err(_) => return "failed",
    };
    let Some(partner) = partner else {
        return "alone";
    };
    if app.limits.take(&format!("voice:{mac}"), SEND).is_err() {
        return "wait";
    }
    let Some(overlay) = app.tree.overlay.clone() else {
        return "failed";
    };
    if !app.messages.ready() {
        return "failed";
    }
    if !crate::partners::reachable(app, &partner) {
        return "away";
    }
    // the codec's rates, and whole blocks: anything else is not a voice
    let pcm = match crate::adpcm::decode(adpcm) {
        Some(pcm) if (8000..=16000).contains(&rate) => pcm,
        _ => return "failed",
    };
    let wav = crate::services::voice::write_wav(rate as u32, &pcm);
    let work = inbox(&overlay, &partner);
    if tokio::fs::create_dir_all(&work).await.is_err() {
        return "failed";
    }
    let Ok(mp3) = app.messages.mp3(&wav, &work).await else {
        return "failed";
    };
    match keep_and_play(app, &partner, mp3).await {
        Ok(()) => {
            app.audit(Entry::new("message.sent").rabbit(mac)).await;
            "sent"
        }
        Err(e) if e.code == "rabbit_away" || e.code == "no_reply" => "away",
        Err(_) => "failed",
    }
}

/// Where a rabbit's messages wait: its own folder, which only its
/// fetches reach.
fn inbox(overlay: &FsPath, mac: &str) -> PathBuf {
    overlay.join("rabbits").join(mac).join("vl/msg")
}

/// The last [`KEPT`] messages stay, the rest go (the names are random:
/// their age is the file's).
async fn prune(dir: &std::path::Path) -> std::io::Result<()> {
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    let mut entries = tokio::fs::read_dir(dir).await?;
    while let Some(e) = entries.next_entry().await? {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.ends_with(".mp3") && !name.starts_with('.') {
            let at = e.metadata().await?.modified()?;
            found.push((at, e.path()));
        }
    }
    found.sort();
    let extra = found.len().saturating_sub(KEPT);
    for (_, path) in found.into_iter().take(extra) {
        let _ = tokio::fs::remove_file(path).await;
    }
    Ok(())
}

/// A voice refused before it is read: what is left of it is read and
/// dropped as it comes, kept nowhere, so that the refusal reaches a
/// browser still sending it (a connection closed under an upload reads
/// there as a network failure, not as the reason).
async fn refused(body: axum::body::Body, refusal: ApiError) -> ApiError {
    use http_body_util::BodyExt;
    let mut body = http_body_util::Limited::new(body, WAV_MAX);
    let dropped = async { while let Some(Ok(_)) = body.frame().await {} };
    let _ = tokio::time::timeout(Duration::from_secs(10), dropped).await;
    refusal
}

/// `PUT /api/rabbits/{mac}/message`: a voice (a WAV, as above) to the
/// partner of the person's rabbit `mac`. Read in its household's upload
/// turn, as a sound or an image is (`read_upload`): what is refused is
/// refused before a byte of it is kept, and never many are read at once.
async fn api_voice(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path(mac): Path<String>,
    body: axum::body::Body,
) -> Result<StatusCode, ApiError> {
    let asked = async {
        if !app.messages.ready() {
            return Err(ApiError::new(StatusCode::CONFLICT, "no_encoder"));
        }
        let Some(overlay) = app.tree.overlay.clone() else {
            return Err(ApiError::new(StatusCode::CONFLICT, "no_overlay"));
        };
        let (household, partner) = partner_through(&app, &me, &mac).await?;
        Ok((overlay, household, partner))
    };
    let (overlay, household, partner) = match asked.await {
        Ok(asked) => asked,
        Err(refusal) => return Err(refused(body, refusal).await),
    };
    let (_turn, body) = crate::read_upload(&household, body, WAV_MAX).await?;
    let body =
        body.ok_or_else(|| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "message_length"))?;
    pcm_of_wav(&body).map_err(|c| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, c))?;
    let work = inbox(&overlay, &partner);
    tokio::fs::create_dir_all(&work)
        .await
        .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "message_keep_failed"))?;
    let mp3 = app.messages.mp3(&body, &work).await.map_err(|c| match c {
        "no_encoder" => ApiError::new(StatusCode::CONFLICT, c),
        c => ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, c),
    })?;
    deliver(&app, &me, &mac, &partner, mp3).await
}

#[derive(Deserialize)]
pub struct SoundRequest {
    /// As the library lists it: `/vl/sound/name.mp3`.
    path: String,
    /// The household it is kept by; `None` for the tribe's sounds.
    household: Option<String>,
}

/// `POST /api/rabbits/{mac}/message`: a sound of the person's library to
/// the partner of their rabbit `mac`.
async fn api_sound(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path(mac): Path<String>,
    Json(req): Json<SoundRequest>,
) -> Result<StatusCode, ApiError> {
    let unknown = || ApiError::new(StatusCode::NOT_FOUND, "unknown_sound");
    let Some(overlay) = app.tree.overlay.clone() else {
        return Err(ApiError::new(StatusCode::CONFLICT, "no_overlay"));
    };
    // a path under /vl/, of plain names, an MP3
    let rel = req.path.strip_prefix("/vl/").ok_or_else(unknown)?;
    let plain = |s: &str| {
        !s.is_empty()
            && !s.starts_with('.')
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    };
    if !rel.ends_with(".mp3") || !rel.split('/').all(plain) {
        return Err(unknown());
    }
    let root = match req.household.as_deref() {
        Some(h) => {
            let h = Id::parse(h).ok_or_else(unknown)?;
            me.role_in(&app, &h).await.map_err(|_| unknown())?;
            household_dir(&overlay, &h).join("vl")
        }
        None => overlay.join("common/vl"),
    };
    let file = root.join(rel);
    let meta = tokio::fs::metadata(&file).await.map_err(|_| unknown())?;
    if !meta.is_file() || meta.len() > SOUND_MAX {
        return Err(unknown());
    }
    let (_, partner) = partner_through(&app, &me, &mac).await?;
    let mp3 = tokio::fs::read(&file).await.map_err(|_| unknown())?;
    deliver(&app, &me, &mac, &partner, mp3).await
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn wav(pcm: &[i16], rate: u32, channels: u16) -> Vec<u8> {
        let data: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut w = Vec::new();
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&channels.to_le_bytes());
        w.extend_from_slice(&rate.to_le_bytes());
        w.extend_from_slice(&(rate * 2 * u32::from(channels)).to_le_bytes());
        w.extend_from_slice(&(2 * channels).to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&(data.len() as u32).to_le_bytes());
        w.extend_from_slice(&data);
        w
    }

    fn tone(seconds: f32) -> Vec<i16> {
        (0..(seconds * RATE as f32) as usize)
            .map(|i| {
                ((i as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin() * 8000.0) as i16
            })
            .collect()
    }

    #[test]
    fn a_voice_is_read_from_its_wav_and_nothing_else() {
        let pcm = tone(0.5);
        assert_eq!(pcm_of_wav(&wav(&pcm, RATE, 1)).unwrap(), pcm);
        assert_eq!(pcm_of_wav(&wav(&pcm, 44_100, 1)), Err("message_shape"));
        assert_eq!(pcm_of_wav(&wav(&pcm, RATE, 2)), Err("message_shape"));
        assert_eq!(pcm_of_wav(b"ID3 not a wav"), Err("message_shape"));
        assert_eq!(
            pcm_of_wav(&wav(&tone(21.0), RATE, 1)),
            Err("message_length")
        );
        // a chunk that claims more than there is: refused, not read past
        let mut w = wav(&pcm, RATE, 1);
        w[16] = 0xff;
        w[17] = 0xff;
        assert!(pcm_of_wav(&w).is_err());
    }

    /// With LAME installed: a song as a shop sells it (44.1 kHz, stereo,
    /// 128 kbit/s, tagged) comes back the rabbit's kind, and one already
    /// so comes back untouched.
    #[tokio::test]
    async fn an_uploaded_song_is_made_the_rabbits_kind() {
        let enc = Encoder::detect(Some("lame".into())).await;
        if !enc.ready() {
            eprintln!("no lame here: the encoding itself is not checked");
            return;
        }
        let work = tempfile::tempdir().unwrap();
        let (cd, song) = (work.path().join("cd.wav"), work.path().join("song.mp3"));
        let stereo: Vec<i16> = tone(2.0).into_iter().flat_map(|s| [s, s / 2]).collect();
        std::fs::write(&cd, wav(&stereo, 44_100, 2)).unwrap();
        let made = std::process::Command::new("lame")
            .args(["--quiet", "-b", "128", "--tt", "Galaxy"])
            .arg(&cd)
            .arg(&song)
            .status()
            .unwrap();
        assert!(made.success());
        let song = std::fs::read(&song).unwrap();
        assert!(song.starts_with(b"ID3") && !rabbit_shaped(&song));
        let ours = enc.rabbit_mp3(song.clone(), work.path()).await.unwrap();
        assert!(rabbit_shaped(&ours), "{:02x?}", &ours[..4]);
        assert!(
            ours.len() < song.len() / 2,
            "{} of {}",
            ours.len(),
            song.len()
        );
        assert_eq!(
            enc.rabbit_mp3(ours.clone(), work.path()).await.unwrap(),
            ours
        );
        // nothing of the work is left beside the two files made here
        assert_eq!(std::fs::read_dir(work.path()).unwrap().count(), 2);
    }

    /// With LAME installed (`lame` on the path): every frame MPEG-1 Layer
    /// III, 48 kbit/s, 32 kHz, mono. Without it, said and passed over.
    #[tokio::test]
    async fn lame_makes_it_mono_32_khz_cbr_48() {
        let enc = Encoder::detect(Some("lame".into())).await;
        if !enc.ready() {
            eprintln!("no lame here: the encoding itself is not checked");
            return;
        }
        let work = tempfile::tempdir().unwrap();
        let mp3 = enc
            .mp3(&wav(&tone(2.0), RATE, 1), work.path())
            .await
            .unwrap();
        let mut at = 0;
        let mut frames = 0;
        while at + 4 <= mp3.len() {
            let h = &mp3[at..at + 4];
            assert_eq!((h[0], h[1] & 0xFE), (0xFF, 0xFA), "frame {frames} at {at}");
            assert_eq!(h[2] >> 4, 0b0011, "48 kbit/s");
            assert_eq!((h[2] >> 2) & 3, 0b10, "32 kHz");
            assert_eq!(h[3] >> 6, 0b11, "mono");
            let padding = usize::from((h[2] >> 1) & 1);
            at += 144 * 48_000 / 32_000 + padding;
            frames += 1;
        }
        assert_eq!(at, mp3.len(), "whole frames");
        assert!((55..=62).contains(&frames), "{frames} frames");
        assert_eq!(
            std::fs::read_dir(work.path()).unwrap().count(),
            0,
            "nothing left behind"
        );
    }
}
