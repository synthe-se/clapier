//! The weather on its belly: a place's current conditions from
//! Open-Meteo (no key; free for non-commercial use, data CC BY 4.0,
//! "Weather data by Open-Meteo.com"), shown in one of six patterns and
//! said aloud with the temperature. One cache for the whole burrow, keyed
//! by the place rounded to about a kilometre: rabbits of the same town
//! cost one request per refresh. It keeps [`PLACES`] places at most, the
//! one asked about longest ago going first. A failure is kept and shown, the last
//! good answer used meanwhile; nothing here ever stops the server.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use http_body_util::{BodyExt, Empty, Limited};
use hyper::body::Bytes;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// The model's current conditions move every 15 minutes.
pub const FRESH: Duration = Duration::from_secs(15 * 60);
/// After a failure, the next try waits this long.
pub const RETRY: Duration = Duration::from_secs(5 * 60);
/// A last good answer older than this is no longer shown on a belly.
pub const STALE: Duration = Duration::from_secs(3 * 3600);
/// Places the cache keeps at most, about 100 bytes each: more towns than
/// a clapier's rabbits live in. Beyond, the place asked about longest ago
/// goes (asked again, it is fetched again): whoever tries places by the
/// thousand costs the burrow 400 KiB at most, and slows nobody's belly
/// but by a fetch.
pub const PLACES: usize = 4096;

pub const FORECAST: &str = "https://api.open-meteo.com/v1/forecast";
pub const GEOCODING: &str = "https://geocoding-api.open-meteo.com/v1/search";

/// The six skies a belly shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sky {
    Sun,
    Clouds,
    Fog,
    Rain,
    Snow,
    Storm,
}

impl Sky {
    /// A WMO weather code (as Open-Meteo documents them) in one of six.
    pub fn of_wmo(code: u16) -> Sky {
        match code {
            0 | 1 => Sky::Sun,
            2 | 3 => Sky::Clouds,
            45 | 48 => Sky::Fog,
            51..=57 | 61..=67 | 80..=82 => Sky::Rain,
            71..=77 | 85 | 86 => Sky::Snow,
            95..=99 => Sky::Storm,
            _ => Sky::Clouds,
        }
    }

    /// The three LEDs of its belly (left, middle, right), as `led` verbs.
    pub fn belly(self) -> [&'static str; 3] {
        match self {
            // warm yellow, brighter in the middle
            Sky::Sun => ["ffa000", "ffd23f", "ffa000"],
            // grey around a pale middle
            Sky::Clouds => ["607080", "c8d4e0", "607080"],
            // all three dim, as through a veil
            Sky::Fog => ["282c30", "404850", "282c30"],
            // blues
            Sky::Rain => ["0030c0", "2b7bff", "0030c0"],
            // ice white
            Sky::Snow => ["c0e8ff", "ffffff", "c0e8ff"],
            // violet with a flash of yellow in the middle
            Sky::Storm => ["6000c0", "ffe000", "6000c0"],
        }
    }
}

/// A place the person chose: a name to say, where it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}

impl Place {
    pub fn vet(&self) -> Result<(), &'static str> {
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
            return Err("place_name");
        }
        if !(-90.0..=90.0).contains(&self.lat) || !(-180.0..=180.0).contains(&self.lon) {
            return Err("place_coordinates");
        }
        Ok(())
    }

    /// Where the cache keeps it: a hundredth of a degree, about a kilometre.
    fn key(&self) -> (i32, i32) {
        (
            (self.lat * 100.0).round() as i32,
            (self.lon * 100.0).round() as i32,
        )
    }
}

/// What the sky does there now.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Now {
    pub sky: Sky,
    pub code: u16,
    pub celsius: f64,
    pub day: bool,
    /// When it was fetched.
    #[serde(skip)]
    pub at: Timestamp,
}

/// The cache's answer for a place: the conditions (perhaps from an
/// earlier fetch), and the failure of the last try if it failed.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    pub now: Option<Now>,
    /// Seconds since the conditions were fetched.
    pub age_s: Option<i64>,
    /// The last try failed (said, never thrown).
    pub failed: bool,
}

#[derive(Default)]
struct Entry {
    now: Option<Now>,
    tried: Option<Timestamp>,
    failed: bool,
    /// When it was last asked about, in asks: the least recent goes first.
    asked: u64,
}

type Client = hyper_util::client::legacy::Client<
    hyper_rustls::HttpsConnector<hyper_util::client::legacy::connect::HttpConnector>,
    Empty<Bytes>,
>;

pub struct Weather {
    forecast: String,
    geocoding: String,
    client: Option<Client>,
    cache: Mutex<HashMap<(i32, i32), Entry>>,
    /// Asks so far: the cache's clock.
    asks: AtomicU64,
    /// One fetch at a time: a burrow is a polite guest.
    turn: tokio::sync::Mutex<()>,
}

/// A place found by name.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Found {
    pub name: String,
    /// Region and country, to tell two Saint-Malo apart.
    pub region: String,
    pub lat: f64,
    pub lon: f64,
    pub tz: Option<String>,
}

impl Weather {
    /// Open-Meteo, or the given forecast and geocoding addresses (tests,
    /// a self-hosted Open-Meteo).
    pub fn new(forecast: &str, geocoding: &str) -> Self {
        let client = match hyper_rustls::HttpsConnectorBuilder::new().with_native_roots() {
            Ok(b) => Some(
                hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new())
                    .build(b.https_or_http().enable_http1().build()),
            ),
            Err(e) => {
                tracing::warn!("weather off: no trust roots for TLS ({e})");
                None
            }
        };
        Self {
            forecast: forecast.trim_end_matches('/').to_string(),
            geocoding: geocoding.trim_end_matches('/').to_string(),
            client,
            cache: Mutex::new(HashMap::new()),
            asks: AtomicU64::new(0),
            turn: tokio::sync::Mutex::new(()),
        }
    }

    async fn get(&self, url: &str) -> Result<Bytes, String> {
        let client = self.client.as_ref().ok_or("no TLS")?;
        let req = hyper::Request::get(url)
            .header(
                hyper::header::USER_AGENT,
                concat!("clapier/", env!("CARGO_PKG_VERSION")),
            )
            .body(Empty::new())
            .map_err(|e| e.to_string())?;
        let exchange = async {
            let resp = client.request(req).await.map_err(|e| e.to_string())?;
            let status = resp.status();
            let body = Limited::new(resp.into_body(), 256 * 1024)
                .collect()
                .await
                .map_err(|e| e.to_string())?
                .to_bytes();
            if !status.is_success() {
                return Err(format!("HTTP {status}"));
            }
            Ok(body)
        };
        tokio::time::timeout(Duration::from_secs(15), exchange)
            .await
            .map_err(|_| "timed out".to_string())?
    }

    /// The place's conditions as the cache has them, fetched first when
    /// they are older than [`FRESH`] (and the last failure older than
    /// [`RETRY`]).
    pub async fn report(&self, place: &Place, now: Timestamp) -> Report {
        let key = place.key();
        let asked = self.asks.fetch_add(1, Ordering::Relaxed);
        let due = || {
            let cache = self.cache.lock().expect("weather cache");
            match cache.get(&key) {
                None => true,
                Some(e) => {
                    let since = |t: Option<Timestamp>| {
                        t.map(|t| now.duration_since(t).as_secs())
                            .unwrap_or(i64::MAX)
                    };
                    let wait = if e.failed { RETRY } else { FRESH };
                    since(e.tried) >= wait.as_secs() as i64
                }
            }
        };
        // asked again once its turn came: a rabbit of the same town may
        // have fetched it meanwhile
        let turn = if due() {
            Some(self.turn.lock().await)
        } else {
            None
        };
        if turn.is_some() && due() {
            let url = format!(
                "{}?latitude={:.2}&longitude={:.2}&current=temperature_2m,weather_code,is_day&timezone=auto",
                self.forecast,
                key.0 as f64 / 100.0,
                key.1 as f64 / 100.0
            );
            let fetched = match self.get(&url).await {
                Ok(body) => parse_current(&body, now),
                Err(e) => Err(e),
            };
            let mut cache = self.cache.lock().expect("weather cache");
            if cache.len() >= PLACES && !cache.contains_key(&key) {
                let oldest = cache.iter().min_by_key(|(_, e)| e.asked).map(|(k, _)| *k);
                if let Some(oldest) = oldest {
                    cache.remove(&oldest);
                }
            }
            let entry = cache.entry(key).or_default();
            entry.tried = Some(now);
            match fetched {
                Ok(n) => {
                    entry.now = Some(n);
                    entry.failed = false;
                }
                Err(e) => {
                    tracing::warn!("weather for {}: {e}", place.name);
                    entry.failed = true;
                }
            }
        }
        let mut cache = self.cache.lock().expect("weather cache");
        let entry = cache.get_mut(&key).map(|e| {
            e.asked = asked;
            &*e
        });
        let now_ok = entry
            .and_then(|e| e.now.clone())
            .filter(|n| now.duration_since(n.at).as_secs() < STALE.as_secs() as i64);
        Report {
            age_s: now_ok.as_ref().map(|n| now.duration_since(n.at).as_secs()),
            now: now_ok,
            failed: entry.is_some_and(|e| e.failed),
        }
    }

    /// Places by name, in the person's language: a few, the likeliest first.
    pub async fn find(&self, name: &str, lang: &str) -> Result<Vec<Found>, String> {
        let name = name.trim();
        let q = percent_encoding::utf8_percent_encode(name, percent_encoding::NON_ALPHANUMERIC);
        let url = format!(
            "{}?name={q}&count=6&language={lang}&format=json",
            self.geocoding
        );
        let body = self.get(&url).await?;
        parse_found(&body)
    }
}

fn parse_current(body: &[u8], at: Timestamp) -> Result<Now, String> {
    #[derive(Deserialize)]
    struct Current {
        temperature_2m: f64,
        weather_code: u16,
        #[serde(default)]
        is_day: Option<u8>,
    }
    #[derive(Deserialize)]
    struct Answer {
        current: Current,
    }
    let a: Answer = serde_json::from_slice(body).map_err(|e| format!("unexpected answer: {e}"))?;
    Ok(Now {
        sky: Sky::of_wmo(a.current.weather_code),
        code: a.current.weather_code,
        celsius: a.current.temperature_2m,
        day: a.current.is_day != Some(0),
        at,
    })
}

fn parse_found(body: &[u8]) -> Result<Vec<Found>, String> {
    #[derive(Deserialize)]
    struct Result_ {
        name: String,
        latitude: f64,
        longitude: f64,
        #[serde(default)]
        country: Option<String>,
        #[serde(default)]
        admin1: Option<String>,
        #[serde(default)]
        timezone: Option<String>,
    }
    #[derive(Deserialize)]
    struct Answer {
        #[serde(default)]
        results: Vec<Result_>,
    }
    let a: Answer = serde_json::from_slice(body).map_err(|e| format!("unexpected answer: {e}"))?;
    Ok(a.results
        .into_iter()
        .map(|r| Found {
            region: [r.admin1, r.country]
                .into_iter()
                .flatten()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(", "),
            name: r.name,
            lat: r.latitude,
            lon: r.longitude,
            tz: r.timezone,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As Open-Meteo answered on 2026-12-05 for Paris (recorded).
    pub const PARIS: &str = r#"{"latitude":48.86,"longitude":2.3399997,"generationtime_ms":0.05,"utc_offset_seconds":3600,"timezone":"Europe/Paris","timezone_abbreviation":"GMT+1","elevation":43.0,"current_units":{"time":"iso8601","interval":"seconds","temperature_2m":"°C","weather_code":"wmo code","is_day":""},"current":{"time":"2026-12-05T18:15","interval":900,"temperature_2m":5.3,"weather_code":3,"is_day":0}}"#;

    /// As the geocoding API answers (recorded shape, trimmed).
    const RENNES: &str = r#"{"results":[{"id":2983990,"name":"Rennes","latitude":48.11198,"longitude":-1.67429,"elevation":40.0,"feature_code":"PPLA","country_code":"FR","country":"France","timezone":"Europe/Paris","population":209375,"admin1":"Bretagne","admin2":"Ille-et-Vilaine"},{"id":1,"name":"Rennes-les-Bains","latitude":42.91,"longitude":2.32,"country":"France","timezone":"Europe/Paris"}],"generationtime_ms":0.5}"#;

    #[test]
    fn every_wmo_code_has_a_sky() {
        let table: &[(u16, Sky)] = &[
            (0, Sky::Sun),
            (1, Sky::Sun),
            (2, Sky::Clouds),
            (3, Sky::Clouds),
            (45, Sky::Fog),
            (48, Sky::Fog),
            (51, Sky::Rain),
            (53, Sky::Rain),
            (55, Sky::Rain),
            (56, Sky::Rain),
            (57, Sky::Rain),
            (61, Sky::Rain),
            (63, Sky::Rain),
            (65, Sky::Rain),
            (66, Sky::Rain),
            (67, Sky::Rain),
            (71, Sky::Snow),
            (73, Sky::Snow),
            (75, Sky::Snow),
            (77, Sky::Snow),
            (80, Sky::Rain),
            (81, Sky::Rain),
            (82, Sky::Rain),
            (85, Sky::Snow),
            (86, Sky::Snow),
            (95, Sky::Storm),
            (96, Sky::Storm),
            (97, Sky::Storm),
            (99, Sky::Storm),
        ];
        for &(code, sky) in table {
            assert_eq!(Sky::of_wmo(code), sky, "code {code}");
        }
        // a code the table does not know is a cloudy sky, never a crash
        assert_eq!(Sky::of_wmo(42), Sky::Clouds);
    }

    #[test]
    fn six_bellies_six_looks() {
        let all = [
            Sky::Sun,
            Sky::Clouds,
            Sky::Fog,
            Sky::Rain,
            Sky::Snow,
            Sky::Storm,
        ];
        for (i, a) in all.iter().enumerate() {
            for c in a.belly() {
                assert!(crate::vet_ctl(&format!("led 2 {c}")).is_ok());
            }
            for b in &all[i + 1..] {
                assert_ne!(a.belly(), b.belly(), "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn the_answers_are_read() {
        let at = Timestamp::UNIX_EPOCH;
        let n = parse_current(PARIS.as_bytes(), at).unwrap();
        assert_eq!(
            (n.sky, n.code, n.celsius, n.day),
            (Sky::Clouds, 3, 5.3, false)
        );
        assert!(parse_current(b"{\"error\":true,\"reason\":\"x\"}", at).is_err());
        let f = parse_found(RENNES.as_bytes()).unwrap();
        assert_eq!(f[0].name, "Rennes");
        assert_eq!(f[0].region, "Bretagne, France");
        assert_eq!(f[0].tz.as_deref(), Some("Europe/Paris"));
        assert_eq!(f.len(), 2);
        assert!(
            parse_found(br#"{"generationtime_ms":0.1}"#)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn places_are_checked() {
        let p = |name: &str, lat, lon| Place {
            name: name.into(),
            lat,
            lon,
        };
        assert!(p("Rennes", 48.1, -1.7).vet().is_ok());
        assert_eq!(p("", 48.1, -1.7).vet(), Err("place_name"));
        assert_eq!(p("Nowhere", 91.0, 0.0).vet(), Err("place_coordinates"));
        // two rabbits a few hundred metres apart share one entry
        assert_eq!(
            p("a", 48.1119, -1.6743).key(),
            p("b", 48.1101, -1.6738).key()
        );
    }

    /// The cache holds [`PLACES`] places at most: one more pushes out the
    /// place asked about longest ago, not one asked about since.
    #[tokio::test]
    async fn the_cache_keeps_the_places_asked_about_last() {
        // no client: every fetch fails at once, and is kept as a failure
        let w = Weather {
            client: None,
            ..Weather::new("http://127.0.0.1:9/f", "http://127.0.0.1:9/s")
        };
        let place = |i: usize| Place {
            name: format!("p{i}"),
            lat: (i / 1000) as f64 / 100.0,
            lon: (i % 1000) as f64 / 100.0,
        };
        let at = Timestamp::now();
        for i in 0..PLACES {
            w.report(&place(i), at).await;
        }
        assert_eq!(w.cache.lock().unwrap().len(), PLACES);
        // the first is asked about again (its failure is recent: no fetch)
        w.report(&place(0), at).await;
        w.report(&place(PLACES), at).await;
        let cache = w.cache.lock().unwrap();
        assert_eq!(cache.len(), PLACES);
        assert!(cache.contains_key(&place(0).key()), "asked about again");
        assert!(
            !cache.contains_key(&place(1).key()),
            "asked about longest ago"
        );
        assert!(cache.contains_key(&place(PLACES).key()));
    }

    #[tokio::test]
    async fn a_failure_is_said_and_never_thrown() {
        // nothing listens there
        let w = Weather::new(
            "http://127.0.0.1:9/v1/forecast",
            "http://127.0.0.1:9/v1/search",
        );
        let place = Place {
            name: "Rennes".into(),
            lat: 48.11,
            lon: -1.67,
        };
        let r = w.report(&place, Timestamp::now()).await;
        assert!(r.failed && r.now.is_none());
        assert!(w.find("Rennes", "fr").await.is_err());
    }
}
