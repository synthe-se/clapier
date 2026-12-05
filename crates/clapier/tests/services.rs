//! What a rabbit does by itself, end to end against a stand-in rabbit (its
//! control port keeps every order it hears): its week on a fake clock,
//! the weather from a stand-in Open-Meteo (recorded answers), the voice
//! from a stand-in Piper and LAME (they copy files: what is proven here is
//! the road, not the voice). Léa owns Garen; Tom owns Pompon, next door.

mod common;

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};

use clapier::services::schedule;
use common::{
    Burrow, Person, burrow, control_port, give, household, invited, rabbit_calls, set_up,
};
use jiff::Timestamp;
use serde_json::json;

const GAREN: &str = "0019db000001";
const POMPON: &str = "0019db000002";

/// A stand-in Open-Meteo: the weather code it answers can be changed.
async fn open_meteo(code: Arc<AtomicU16>) -> SocketAddr {
    use axum::{Router, routing::get};
    let app = Router::new()
        .route(
            "/v1/forecast",
            get(move || {
                let code = code.load(Ordering::SeqCst);
                async move {
                    format!(
                        r#"{{"latitude":48.12,"longitude":-1.68,"timezone":"Europe/Paris","current_units":{{"time":"iso8601","interval":"seconds","temperature_2m":"°C","weather_code":"wmo code","is_day":""}},"current":{{"time":"2026-12-05T18:15","interval":900,"temperature_2m":7.4,"weather_code":{code},"is_day":1}}}}"#
                    )
                }
            }),
        )
        .route(
            "/v1/search",
            get(|| async {
                r#"{"results":[{"id":2983990,"name":"Rennes","latitude":48.11198,"longitude":-1.67429,"country":"France","timezone":"Europe/Paris","admin1":"Bretagne"}],"generationtime_ms":0.5}"#
            }),
        );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    addr
}

/// A stand-in Piper (writes a short WAV wherever `-f` says) and LAME
/// (copies its input to its output), with one French voice.
fn stand_in_voice(dir: &std::path::Path) -> clapier::services::voice::Config {
    use std::os::unix::fs::PermissionsExt;
    let wav = dir.join("said.wav");
    std::fs::write(
        &wav,
        clapier::services::voice::write_wav(22050, &vec![1000i16; 2205]),
    )
    .unwrap();
    let piper = dir.join("piper");
    std::fs::write(
        &piper,
        format!(
            "#!/bin/sh\nwhile [ $# -gt 0 ]; do case \"$1\" in -f) out=\"$2\"; shift;; esac; shift; done\ncat > \"{0}.text\"\ncp \"{0}\" \"$out\"\n",
            wav.display()
        ),
    )
    .unwrap();
    let lame = dir.join("lame");
    std::fs::write(
        &lame,
        "#!/bin/sh\n[ \"$1\" = --version ] && exit 0\nfor a; do in=\"$out\"; out=\"$a\"; done\n{ printf 'ID3'; cat \"$in\"; } > \"$out\"\n",
    )
    .unwrap();
    for p in [&piper, &lame] {
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let voices = dir.join("voices");
    std::fs::create_dir_all(&voices).unwrap();
    std::fs::write(voices.join("fr_FR-siwis-medium.onnx"), b"").unwrap();
    std::fs::write(voices.join("fr_FR-siwis-medium.onnx.json"), b"{}").unwrap();
    clapier::services::voice::Config {
        piper: Some(piper),
        voices: Some(voices),
        lame,
    }
}

struct Home {
    b: Burrow,
    lea: Person,
    tom: Person,
    heard: Arc<Mutex<Vec<String>>>,
    code: Arc<AtomicU16>,
    _tools: tempfile::TempDir,
}

async fn home() -> Home {
    let port = control_port();
    let code = Arc::new(AtomicU16::new(61));
    let meteo = open_meteo(code.clone()).await;
    let tools = tempfile::tempdir().unwrap();
    let voice = stand_in_voice(tools.path());
    let b = burrow(|c| {
        c.ctl_port = port.port;
        c.services = clapier::services::Config {
            forecast: Some(format!("http://{meteo}/v1/forecast")),
            geocoding: format!("http://{meteo}/v1/search"),
            voice,
        };
    })
    .await;
    let lea = set_up(&b, "Léa").await;
    let tom = invited(&b, &lea, "Tom").await;
    rabbit_calls(&b, GAREN).await;
    rabbit_calls(&b, POMPON).await;
    give(&b, GAREN, &household(&b, &lea).await).await;
    give(&b, POMPON, &household(&b, &tom).await).await;
    Home {
        b,
        lea,
        tom,
        heard: port.heard,
        code,
        _tools: tools,
    }
}

impl Home {
    /// What the rabbit heard since last asked.
    fn heard(&self) -> Vec<String> {
        std::mem::take(&mut *self.heard.lock().unwrap())
    }

    async fn put(&self, path: &str, body: serde_json::Value) {
        let a = self.lea.call(&self.b, "PUT", path, body).await;
        assert_eq!(a.status, 204, "PUT {path}: {}", a.text());
    }

    /// Garen's services as the burrow walks them, at a time of our choosing.
    async fn tick(&self, local: &str) {
        let now = format!("{local}[Europe/Paris]")
            .parse::<jiff::ZonedDateTime>()
            .unwrap()
            .timestamp();
        schedule::tick(&self.b.app, now).await;
    }
}

const SLEEP_ORDERS: [&str; 6] = [
    "stop",
    "color 000000",
    "led 1 000000",
    "led 2 000000",
    "led 3 000000",
    "ears 8 8",
];

/// Garen in Paris, French, up at 7:00 and to bed at 22:00 every day.
async fn week(h: &Home) {
    h.put(
        &format!("/api/rabbits/{GAREN}/clock"),
        json!({ "tz": "Europe/Paris", "lang": "fr" }),
    )
    .await;
    h.put(
        &format!("/api/rabbits/{GAREN}/services/sleep"),
        json!({ "enabled": true, "settings": { "days": vec![json!({ "wake": "07:00", "sleep": "22:00" }); 7] } }),
    )
    .await;
    // what the PUT did at the real hour of the test is not this test's
    h.b.app.services.forget(GAREN);
    h.heard();
}

#[tokio::test]
async fn it_sleeps_and_wakes_at_its_hours() {
    let h = home().await;
    week(&h).await;
    h.tick("2026-12-07T21:59:40").await;
    assert!(h.heard().is_empty(), "awake, and nothing to say");
    h.tick("2026-12-07T22:00:00").await;
    assert_eq!(h.heard(), SLEEP_ORDERS);
    h.tick("2026-12-07T22:10:00").await;
    assert!(h.heard().is_empty(), "told once");
    // a while later it is told again (it may have restarted, lights on)
    h.tick("2026-12-07T22:31:00").await;
    assert_eq!(h.heard(), SLEEP_ORDERS);
    h.tick("2026-12-08T07:00:10").await;
    assert_eq!(
        h.heard(),
        [
            "ears 0 0",
            "color 7c5cff",
            "led 1 ffa000",
            "led 2 ffd23f",
            "led 3 ffa000",
            "led 1 000000",
            "led 2 000000",
            "led 3 000000",
        ]
    );
    // the burrow restarted in the middle of the night: it says it again
    h.b.app.services.forget(GAREN);
    h.tick("2026-12-09T03:00:00").await;
    assert_eq!(h.heard(), SLEEP_ORDERS);
    // and at a restart by day, no greeting
    h.b.app.services.forget(GAREN);
    h.tick("2026-12-09T12:00:00").await;
    assert!(h.heard().is_empty());
}

#[tokio::test]
async fn its_ears_go_down_from_where_its_household_says_up_is() {
    let h = home().await;
    week(&h).await;
    let a = h
        .lea
        .call(
            &h.b,
            "POST",
            "/api/ears",
            json!({ "mac": GAREN, "up": [3, 14] }),
        )
        .await;
    assert_eq!(a.status, 204);
    h.tick("2026-12-07T23:00:00").await;
    assert_eq!(h.heard().last().unwrap(), "ears 11 5");
}

#[tokio::test]
async fn services_stay_quiet_while_it_sleeps() {
    let h = home().await;
    week(&h).await;
    h.put(
        &format!("/api/rabbits/{GAREN}/services/clock"),
        json!({ "enabled": true }),
    )
    .await;
    h.put(
        &format!("/api/rabbits/{GAREN}/services/weather"),
        json!({ "enabled": true, "settings": { "place": { "name": "Rennes", "lat": 48.11, "lon": -1.67 } } }),
    )
    .await;
    h.b.app.services.forget(GAREN);
    h.heard();
    // 23:00: asleep; no hour said, no belly
    h.tick("2026-12-07T23:00:02").await;
    assert_eq!(h.heard(), SLEEP_ORDERS);
    // 8:00: awake, the hour said (its chime first), the rain on its belly
    h.tick("2026-12-08T08:00:03").await;
    let heard = h.heard();
    let play = heard
        .iter()
        .find(|o| o.starts_with("play "))
        .expect("the hour said");
    assert!(
        play.starts_with("play /vl/.voice/") && play.ends_with(".mp3"),
        "{play}"
    );
    assert!(
        heard.ends_with(&[
            "led 1 0030c0".into(),
            "led 2 2b7bff".into(),
            "led 3 0030c0".into()
        ]),
        "{heard:?}"
    );
    let said = std::fs::read_to_string(h._tools.path().join("said.wav.text")).unwrap();
    assert_eq!(said.trim(), "Il est huit heures.");
    // the rabbit can fetch it (the burrow's folder: the hour is everyone's)
    let path = play.trim_start_matches("play ");
    let a = common::send(h.b.addr, "GET", &format!("{path}?m={GAREN}"), &[], b"").await;
    assert_eq!(a.status, 200);
    assert!(a.body.starts_with(b"ID3"));
    // not twice in the hour; the belly kept while the sky holds
    h.tick("2026-12-08T08:05:00").await;
    assert!(h.heard().is_empty());
    // the sky changes (and the cache is fresh for 15 minutes)
    h.code.store(95, Ordering::SeqCst);
    h.tick("2026-12-08T08:16:00").await;
    assert_eq!(h.heard(), ["led 1 6000c0", "led 2 ffe000", "led 3 6000c0"]);
    // the weather turned off: the belly cleared
    h.put(
        &format!("/api/rabbits/{GAREN}/services/weather"),
        json!({ "enabled": false, "settings": { "place": { "name": "Rennes", "lat": 48.11, "lon": -1.67 } } }),
    )
    .await;
    // (a change of settings is applied at the real hour: run by night, it also puts Garen to
    // sleep, the belly's three among those orders)
    let heard = h.heard();
    assert!(
        heard
            .windows(3)
            .any(|w| w == ["led 1 000000", "led 2 000000", "led 3 000000"]),
        "{heard:?}"
    );
}

#[tokio::test]
async fn a_hand_on_it_sleep_now_wake_now() {
    let h = home().await;
    week(&h).await;
    let a = h
        .lea
        .call(
            &h.b,
            "POST",
            &format!("/api/rabbits/{GAREN}/sleep"),
            json!({ "asleep": true }),
        )
        .await;
    assert_eq!(a.status, 204, "{}", a.text());
    assert_eq!(h.heard(), SLEEP_ORDERS);
    let v = h
        .lea
        .get(&h.b, &format!("/api/rabbits/{GAREN}/services"))
        .await
        .json();
    assert_eq!(v["asleep"], true, "{v}");
    assert_eq!(v["hold"]["asleep"], true);
    assert_eq!(v["voice"], json!(["fr"]));
    assert_eq!(v["credits"][0]["voice"], "fr_FR-siwis-medium");
    assert_eq!(v["credits"][0]["licence"], "CC BY 4.0");
    // asleep, it says nothing typed
    let a = h
        .lea
        .call(
            &h.b,
            "POST",
            &format!("/api/rabbits/{GAREN}/say"),
            json!({ "text": "Coucou" }),
        )
        .await;
    assert_eq!((a.status, a.code().as_str()), (409, "asleep"));
    let a = h
        .lea
        .call(
            &h.b,
            "POST",
            &format!("/api/rabbits/{GAREN}/sleep"),
            json!({ "asleep": false }),
        )
        .await;
    assert_eq!(a.status, 204, "{}", a.text());
    assert_eq!(h.heard()[..2], ["ears 0 0", "color 7c5cff"]);
}

#[tokio::test]
async fn what_is_typed_is_said_and_kept_for_its_household() {
    let h = home().await;
    h.put(
        &format!("/api/rabbits/{GAREN}/clock"),
        json!({ "tz": "Europe/Paris", "lang": "fr" }),
    )
    .await;
    h.heard();
    let a = h
        .lea
        .call(
            &h.b,
            "POST",
            &format!("/api/rabbits/{GAREN}/say"),
            json!({ "text": "  Bonne nuit,\n Garen " }),
        )
        .await;
    assert_eq!(a.status, 200, "{}", a.text());
    let path = a.json()["said"].as_str().unwrap().to_string();
    assert_eq!(h.heard(), [format!("play {path}")]);
    let said = std::fs::read_to_string(h._tools.path().join("said.wav.text")).unwrap();
    assert_eq!(said.trim(), "Bonne nuit, Garen");
    // Garen fetches it; Pompon, of another household, does not
    let a = common::send(h.b.addr, "GET", &format!("{path}?m={GAREN}"), &[], b"").await;
    assert_eq!(a.status, 200);
    let a = common::send(h.b.addr, "GET", &format!("{path}?m={POMPON}"), &[], b"").await;
    assert_eq!(a.status, 404);
    // the export carries its clock and services, Léa's only
    let tar =
        String::from_utf8_lossy(&h.lea.get(&h.b, "/api/account/export").await.body).into_owned();
    assert!(
        tar.contains("Europe/Paris") && tar.contains(GAREN),
        "Léa's export has Garen's clock"
    );
    let tar =
        String::from_utf8_lossy(&h.tom.get(&h.b, "/api/account/export").await.body).into_owned();
    assert!(
        !tar.contains(GAREN) && !tar.contains("Europe/Paris"),
        "Tom's export has nothing of Garen"
    );
    // and it is not among the household's sounds
    let sounds = h.lea.get(&h.b, "/api/status").await.json()["sounds"].to_string();
    assert!(!sounds.contains(".voice"), "{sounds}");
    // too long, empty
    for (text, code) in [
        ("x".repeat(201), "say_length"),
        ("  ".to_string(), "say_empty"),
    ] {
        let a = h
            .lea
            .call(
                &h.b,
                "POST",
                &format!("/api/rabbits/{GAREN}/say"),
                json!({ "text": text }),
            )
            .await;
        assert_eq!(a.code(), code);
    }
}

#[tokio::test]
async fn the_weather_tried_found_and_failing() {
    let h = home().await;
    // a place by name
    let a = h.lea.get(&h.b, "/api/places?q=Rennes&lang=fr").await;
    assert_eq!(a.status, 200, "{}", a.text());
    assert_eq!(a.json()[0]["region"], "Bretagne, France");
    // tried before it is kept: the belly drawn, the weather said
    h.code.store(0, Ordering::SeqCst);
    let a = h
        .lea
        .call(
            &h.b,
            "POST",
            &format!("/api/rabbits/{GAREN}/try/weather"),
            json!({ "settings": { "place": { "name": "Rennes", "lat": 48.11, "lon": -1.67 } } }),
        )
        .await;
    assert_eq!(a.status, 200, "{}", a.text());
    assert_eq!(a.json()["sky"], "sun");
    let heard = h.heard();
    assert_eq!(heard[..3], ["led 1 ffa000", "led 2 ffd23f", "led 3 ffa000"]);
    assert!(heard[3].starts_with("play /vl/.voice/"));
    let said = std::fs::read_to_string(h._tools.path().join("said.wav.text")).unwrap();
    assert_eq!(
        said.trim(),
        "À Rennes, il fait 7 degrés, et le soleil brille."
    );
    // nothing kept by trying
    let v = h
        .lea
        .get(&h.b, &format!("/api/rabbits/{GAREN}/services"))
        .await
        .json();
    assert_eq!(v["weather"]["enabled"], false);
    // a place the burrow cannot reach: said, not thrown
    let a = h
        .lea
        .call(
            &h.b,
            "POST",
            &format!("/api/rabbits/{GAREN}/try/weather"),
            json!({ "settings": { "place": { "name": "Nowhere", "lat": 95.0, "lon": 0.0 } } }),
        )
        .await;
    assert_eq!(a.code(), "place_coordinates");
}

#[tokio::test]
async fn tom_drives_his_own_rabbit_only() {
    let h = home().await;
    let a = h
        .tom
        .call(
            &h.b,
            "POST",
            &format!("/api/rabbits/{POMPON}/sleep"),
            json!({ "asleep": true }),
        )
        .await;
    assert_eq!(a.status, 204, "{}", a.text());
    assert_eq!(h.heard(), SLEEP_ORDERS);
    // the scheduler walks both, each on its own settings
    let mut d = h.b.app.store.read().await.unwrap();
    assert!(d.services_of(GAREN).await.unwrap().is_empty());
    assert_eq!(d.services_of(POMPON).await.unwrap().len(), 1);
    drop(d);
    schedule::tick(&h.b.app, Timestamp::now()).await;
}

/// The real voice, when one is at hand (not in CI): `CLAPIER_TEST_PIPER`
/// (piper-tts), `CLAPIER_TEST_VOICES` (fr*.onnx, en*.onnx) and `lame` on
/// the PATH. What comes out is what the rabbit's decoder likes: MPEG-1
/// Layer III, 32 kHz, mono, 48 kbit/s in every frame.
#[tokio::test]
#[ignore = "needs Piper, its voices and LAME"]
async fn a_real_voice_makes_what_the_rabbit_plays() {
    use clapier::services::{voice, words::Lang};
    let config = voice::Config {
        piper: std::env::var_os("CLAPIER_TEST_PIPER").map(Into::into),
        voices: std::env::var_os("CLAPIER_TEST_VOICES").map(Into::into),
        lame: "lame".into(),
    };
    let v = voice::Voice::detect(&config).await.expect("a voice");
    let dir = tempfile::tempdir().unwrap();
    for (lang, text, chime) in [
        (Lang::Fr, clapier::services::words::hour(Lang::Fr, 18), true),
        (Lang::En, clapier::services::words::hour(Lang::En, 7), true),
        (
            Lang::Fr,
            "Coucou Garen ! Ce soir on mange des crêpes chez mamie, n'oublie pas de rappeler à tout le monde de prendre un pull, il va faire froid. Et bonne nuit à toi aussi, petit lapin.".to_string(),
            false,
        ),
    ] {
        if !v.speaks(lang) {
            continue;
        }
        let started = std::time::Instant::now();
        let name = v.say(dir.path(), lang, &text, chime).await.expect("said");
        let made = started.elapsed();
        let mp3 = std::fs::read(dir.path().join(&name)).unwrap();
        let frames = mp3_frames(&mp3);
        assert!(frames > 10, "{name}: {frames} frames");
        // made once: the second time is the cache
        let again = std::time::Instant::now();
        assert_eq!(v.say(dir.path(), lang, &text, chime).await.unwrap(), name);
        println!(
            "{lang:?} {} chars{}: made in {:.2} s, {} bytes, {frames} frames ({:.1} s of sound); again in {} ms",
            text.chars().count(),
            if chime { " with its chime" } else { "" },
            made.as_secs_f32(),
            mp3.len(),
            frames as f32 * 1152.0 / 32000.0,
            again.elapsed().as_millis()
        );
    }
}

/// Every frame of an MP3 checked: MPEG-1 Layer III, 48 kbit/s, 32 kHz,
/// mono, no tag. Answers how many.
fn mp3_frames(mp3: &[u8]) -> usize {
    assert!(!mp3.starts_with(b"ID3"), "no ID3 tag");
    let (mut at, mut n) = (0, 0);
    while at + 4 <= mp3.len() {
        let h = &mp3[at..at + 4];
        assert_eq!(h[0], 0xFF, "sync at {at}");
        assert_eq!(h[1] & 0xFE, 0xFA, "MPEG-1 Layer III at {at}");
        assert_eq!(h[2] >> 4, 0b0011, "48 kbit/s at {at}");
        assert_eq!((h[2] >> 2) & 3, 0b10, "32 kHz at {at}");
        assert_eq!(h[3] >> 6, 0b11, "mono at {at}");
        let padding = ((h[2] >> 1) & 1) as usize;
        at += 144 * 48_000 / 32_000 + padding;
        n += 1;
    }
    n
}

/// With its Piper, a voice and LAME, a clapier says so to the landing,
/// which then shows the voice as there, not as coming.
#[tokio::test]
async fn a_clapier_with_a_voice_says_so() {
    let h = home().await;
    let s = common::send(h.b.addr, "GET", "/api/session", &[], b"").await;
    assert_eq!(
        s.json()["clapier"]["features"],
        serde_json::json!(["sleep", "weather", "voice", "pairing"])
    );
}
