//! A voice, on the server itself: Piper (`piper1-gpl`, GPL-3.0-or-later,
//! run as a separate program, never linked) reads a sentence into a WAV;
//! LAME (LGPL, also a separate program) makes it the MP3 the rabbit's
//! 2006 decoder likes best: mono, 32 kHz, constant 48 kbit/s, no tag.
//! Optional: without `--piper`, a voice per language and `lame`, the
//! burrow has no voice and the web app offers nothing that needs one.
//!
//! What it says is kept, named by a digest of the voice and the words, in
//! a `.voice` folder of the overlay the rabbit fetches from: the burrow's
//! (`common/vl/.voice`, the hours and the weather, the same for everyone)
//! or a household's (what someone typed, served to its rabbits only).
//! A few kilobytes a sentence; pruned by age.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, SystemTime};

use tokio::io::AsyncWriteExt;

use super::words::Lang;

/// The longest sentence typed for the rabbit to say.
pub const SAY_MAX: usize = 200;
/// Sentences waiting for the voice at most; one more is refused.
pub const QUEUE_MAX: usize = 8;
/// Piper's longest allowed run for one sentence.
pub const TIMEOUT: Duration = Duration::from_secs(45);

/// A program run at the lowest CPU priority (`nice -n 19` where there is
/// one): the burrow's voice never takes the CPU from what shares the
/// machine.
fn low_priority(program: &Path) -> tokio::process::Command {
    if cfg!(unix) && Path::new("/usr/bin/nice").is_file() {
        let mut c = tokio::process::Command::new("/usr/bin/nice");
        c.args(["-n", "19"]).arg(program);
        c
    } else {
        tokio::process::Command::new(program)
    }
}

/// How to find a voice: the programs and the voices' folder.
#[derive(Clone, Debug, Default)]
pub struct Config {
    /// Piper's command (`piper-tts`, `piper`, or a built `piper_exe`).
    pub piper: Option<PathBuf>,
    /// Holds one `.onnx` voice per language, its `.onnx.json` beside it:
    /// the first `fr*.onnx` and the first `en*.onnx`, by name.
    pub voices: Option<PathBuf>,
    /// LAME's command.
    pub lame: PathBuf,
}

pub struct Voice {
    piper: PathBuf,
    lame: PathBuf,
    fr: Option<PathBuf>,
    en: Option<PathBuf>,
    /// One sentence at a time: the server's CPU is modest.
    turn: tokio::sync::Mutex<()>,
    /// Sentences waiting for their turn; past [`QUEUE_MAX`], refused.
    waiting: std::sync::atomic::AtomicUsize,
}

/// Whom a voice is owed to: shown where its words are offered (its
/// dataset's licence asks for it).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Credit {
    pub lang: Lang,
    /// The voice's file name, without `.onnx`.
    pub voice: String,
    /// What it was made from, and by whom; `None` for a voice this
    /// burrow does not know (its MODEL_CARD says).
    pub from: Option<&'static str>,
    pub link: Option<&'static str>,
    pub licence: Option<&'static str>,
}

/// The voices docs/services.md recommends, credited as their MODEL_CARD
/// and dataset pages say (read 2026-12-05).
fn known(voice: &str) -> Option<(&'static str, &'static str, &'static str)> {
    match voice {
        "fr_FR-siwis-medium" => Some((
            "The SIWIS French Speech Synthesis Database, J. Yamagishi, P.-E. Honnet, P. Garner, A. Lazaridis (University of Edinburgh, CSTR)",
            "https://datashare.ed.ac.uk/handle/10283/2353",
            "CC BY 4.0",
        )),
        "en_GB-cori-medium" => Some((
            "Hi-Fi Multi-Speaker English TTS Dataset (NVIDIA), read by Cori Samuel for LibriVox",
            "https://www.openslr.org/109/",
            "CC BY 4.0",
        )),
        _ => None,
    }
}

/// Why nothing was said.
#[derive(Debug, PartialEq, Eq)]
pub enum Mute {
    NoVoice,
    /// Already [`QUEUE_MAX`] sentences waiting.
    Busy,
    Failed(String),
}

impl Voice {
    /// The voice the configuration describes, if it is all there.
    pub async fn detect(config: &Config) -> Option<Voice> {
        let (piper, dir) = (config.piper.as_ref()?, config.voices.as_ref()?);
        let mut onnx: Vec<PathBuf> = std::fs::read_dir(dir)
            .ok()?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.extension().is_some_and(|x| x == "onnx")
                    && p.with_extension("onnx.json").is_file()
            })
            .collect();
        onnx.sort();
        let first = |prefix: &str| {
            onnx.iter()
                .find(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with(prefix))
                })
                .cloned()
        };
        let (fr, en) = (first("fr"), first("en"));
        if fr.is_none() && en.is_none() {
            tracing::warn!("no voice: no fr*.onnx nor en*.onnx in {}", dir.display());
            return None;
        }
        let lame_ok = tokio::process::Command::new(&config.lame)
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .is_ok_and(|s| s.success());
        if !lame_ok {
            tracing::warn!("no voice: {} does not run", config.lame.display());
            return None;
        }
        if !piper.is_file() {
            tracing::warn!("no voice: {} is not there", piper.display());
            return None;
        }
        Some(Voice {
            piper: piper.clone(),
            lame: config.lame.clone(),
            fr,
            en,
            turn: tokio::sync::Mutex::new(()),
            waiting: std::sync::atomic::AtomicUsize::new(0),
        })
    }

    /// Each voice and whom it is owed to.
    pub fn credits(&self) -> Vec<Credit> {
        [(Lang::Fr, &self.fr), (Lang::En, &self.en)]
            .into_iter()
            .filter_map(|(lang, model)| {
                let voice = model.as_ref()?.file_stem()?.to_str()?.to_string();
                let k = known(&voice);
                Some(Credit {
                    lang,
                    from: k.map(|k| k.0),
                    link: k.map(|k| k.1),
                    licence: k.map(|k| k.2),
                    voice,
                })
            })
            .collect()
    }

    pub fn speaks(&self, lang: Lang) -> bool {
        self.model(lang).is_some()
    }

    fn model(&self, lang: Lang) -> Option<&Path> {
        match lang {
            Lang::Fr => self.fr.as_deref(),
            Lang::En => self.en.as_deref(),
        }
    }

    /// The MP3 of `text` in `dir` (a `.voice` folder), made if it is not
    /// there yet: its file name. `chime` rings the burrow's two notes first.
    pub async fn say(
        &self,
        dir: &Path,
        lang: Lang,
        text: &str,
        chime: bool,
    ) -> Result<String, Mute> {
        let model = self.model(lang).ok_or(Mute::NoVoice)?;
        let name = format!("{}.mp3", digest(model, text, chime));
        let path = dir.join(&name);
        let kept = |path: &Path| {
            // used again: kept longer
            path.is_file()
                && std::fs::File::options()
                    .append(true)
                    .open(path)
                    .and_then(|f| f.set_modified(SystemTime::now()))
                    .is_ok()
        };
        if kept(&path) {
            return Ok(name);
        }
        // one at a time, a few waiting at most
        use std::sync::atomic::Ordering::SeqCst;
        if self.waiting.fetch_add(1, SeqCst) >= QUEUE_MAX {
            self.waiting.fetch_sub(1, SeqCst);
            return Err(Mute::Busy);
        }
        let _turn = self.turn.lock().await;
        self.waiting.fetch_sub(1, SeqCst);
        // made meanwhile by the one before (a hundred rabbits at :00, one sentence)
        if kept(&path) {
            return Ok(name);
        }
        let failed = |what: &str| Mute::Failed(what.to_string());
        tokio::fs::create_dir_all(dir)
            .await
            .map_err(|_| failed("no folder"))?;
        let work = Work(dir.join(format!(
            ".say-{}",
            clapier_accounts::secret::hex(&clapier_accounts::secret::random::<6>())
        )));
        tokio::fs::create_dir(&work.0)
            .await
            .map_err(|_| failed("no room"))?;
        let (spoken, mixed, mp3) = (
            work.0.join("spoken.wav"),
            work.0.join("mixed.wav"),
            work.0.join("out.mp3"),
        );
        // piper: the sentence on its input, one line
        let line: String = text
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let mut child = low_priority(&self.piper)
            .arg("-m")
            .arg(model)
            .arg("-f")
            .arg(&spoken)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| failed(&format!("piper: {e}")))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(format!("{line}\n").as_bytes()).await;
        }
        let status = tokio::time::timeout(TIMEOUT, child.wait())
            .await
            .map_err(|_| failed("piper took too long"))?
            .map_err(|e| failed(&format!("piper: {e}")))?;
        if !status.success() {
            return Err(failed("piper failed"));
        }
        let wav = tokio::fs::read(&spoken)
            .await
            .map_err(|_| failed("piper wrote nothing"))?;
        let (rate, mut samples) = read_wav(&wav).ok_or_else(|| failed("piper's WAV unreadable"))?;
        if chime {
            let mut ring = chime_at(rate);
            ring.append(&mut samples);
            samples = ring;
        }
        tokio::fs::write(&mixed, write_wav(rate, &samples))
            .await
            .map_err(|_| failed("no room"))?;
        let status = tokio::time::timeout(
            TIMEOUT,
            low_priority(&self.lame)
                .args([
                    "--quiet",
                    "-t",
                    "-m",
                    "m",
                    "--resample",
                    "32",
                    "--cbr",
                    "-b",
                    "48",
                ])
                .arg(&mixed)
                .arg(&mp3)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .status(),
        )
        .await
        .map_err(|_| failed("lame took too long"))?
        .map_err(|e| failed(&format!("lame: {e}")))?;
        if !status.success() {
            return Err(failed("lame failed"));
        }
        tokio::fs::rename(&mp3, &path)
            .await
            .map_err(|_| failed("not kept"))?;
        Ok(name)
    }
}

/// A sentence's workbench, cleared whatever happens.
struct Work(PathBuf);

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A sentence's file name: its voice, its words, its chime.
fn digest(model: &Path, text: &str, chime: bool) -> String {
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    ctx.update(b"clapier voice 1\0");
    ctx.update(model.file_name().unwrap_or_default().as_encoded_bytes());
    ctx.update(b"\0");
    ctx.update(text.as_bytes());
    ctx.update(if chime { b"\0chime" } else { b"\0" });
    ctx.finish().as_ref()[..12]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A typed sentence as the voice may read it, or why not.
pub fn vet_text(raw: &str) -> Result<String, &'static str> {
    let text: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return Err("say_empty");
    }
    if text.chars().count() > SAY_MAX {
        return Err("say_length");
    }
    if text.chars().any(char::is_control) {
        return Err("say_chars");
    }
    Ok(text)
}

/// Removes what was said longer ago than `age` (by last use).
pub fn prune(dir: &Path, age: Duration) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|d| d > age);
        if old {
            let path = e.path();
            let _ = if path.is_dir() {
                std::fs::remove_dir_all(path)
            } else {
                std::fs::remove_file(path)
            };
        }
    }
}

/// The samples of a 16-bit PCM WAV, mono (a second channel dropped).
pub fn read_wav(bytes: &[u8]) -> Option<(u32, Vec<i16>)> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut at = 12;
    let (mut rate, mut channels, mut bits) = (0u32, 0u16, 0u16);
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let len = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().ok()?) as usize;
        let body = bytes.get(at + 8..(at + 8 + len).min(bytes.len()))?;
        if id == b"fmt " && body.len() >= 16 {
            channels = u16::from_le_bytes([body[2], body[3]]);
            rate = u32::from_le_bytes(body[4..8].try_into().ok()?);
            bits = u16::from_le_bytes([body[14], body[15]]);
        } else if id == b"data" {
            if bits != 16 || channels == 0 || rate == 0 {
                return None;
            }
            let step = 2 * channels as usize;
            let samples = body
                .chunks_exact(step)
                .map(|c| i16::from_le_bytes([c[0], c[1]]))
                .collect();
            return Some((rate, samples));
        }
        at += 8 + len + (len & 1);
    }
    None
}

pub fn write_wav(rate: u32, samples: &[i16]) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// The burrow's own chime, before the hour: two bell notes, a fifth
/// apart (A5 then D5), each fading, then a breath of silence. Made here,
/// note by note: no recording, nobody's sound.
pub fn chime_at(rate: u32) -> Vec<i16> {
    let r = rate as f32;
    let mut out = Vec::new();
    for (freq, secs) in [(880.0f32, 0.45f32), (587.33, 0.8)] {
        let n = (r * secs) as usize;
        for i in 0..n {
            let t = i as f32 / r;
            let fade = (-t * 4.5).exp();
            // a quick attack, no click
            let attack = (t / 0.005).min(1.0);
            let tone = (std::f32::consts::TAU * freq * t).sin()
                + 0.3 * (std::f32::consts::TAU * 2.0 * freq * t).sin()
                + 0.1 * (std::f32::consts::TAU * 3.0 * freq * t).sin();
            out.push((tone / 1.4 * fade * attack * 0.5 * i16::MAX as f32) as i16);
        }
    }
    out.extend(std::iter::repeat_n(0, (r * 0.25) as usize));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_sentences_are_bounded() {
        assert_eq!(
            vet_text("  Bonjour\n  Garen ! "),
            Ok("Bonjour Garen !".to_string())
        );
        assert_eq!(vet_text("   "), Err("say_empty"));
        assert_eq!(vet_text(&"a".repeat(201)), Err("say_length"));
        assert!(vet_text(&"é".repeat(200)).is_ok());
    }

    #[test]
    fn wav_round_trip_and_chime() {
        let chime = chime_at(22050);
        // about 1.5 s, and it never clips
        assert!((30000..36000).contains(&chime.len()), "{}", chime.len());
        assert!(chime.iter().all(|s| s.unsigned_abs() < 30000));
        let wav = write_wav(22050, &chime);
        assert_eq!(read_wav(&wav), Some((22050, chime)));
        assert_eq!(read_wav(b"RIFF\0\0\0\0WAVE"), None);
        assert_eq!(read_wav(b"not a wav"), None);
    }

    #[test]
    fn names_follow_voice_words_and_chime() {
        let a = digest(
            Path::new("/v/fr_FR-siwis-medium.onnx"),
            "Il est midi.",
            true,
        );
        assert_eq!(a.len(), 24);
        assert_ne!(
            a,
            digest(
                Path::new("/v/fr_FR-siwis-medium.onnx"),
                "Il est midi.",
                false
            )
        );
        assert_ne!(
            a,
            digest(Path::new("/v/fr_FR-upmc-medium.onnx"), "Il est midi.", true)
        );
        assert_eq!(
            a,
            digest(
                Path::new("/elsewhere/fr_FR-siwis-medium.onnx"),
                "Il est midi.",
                true
            )
        );
    }
}
