//! What a rabbit does by itself (docs/services.md): it sleeps and wakes
//! at its household's hours, shows the weather on its belly, says the
//! hour, says what someone typed. Per rabbit, a list of services and
//! their settings, kept in the accounts' database beside the rabbit (they
//! go with it); behind the same wall as everything else (a rabbit of
//! another household is `unknown_rabbit`); one scheduler for the burrow
//! (`schedule.rs`). Everything a service does to a rabbit goes through
//! [`crate::order`], so it works at home and through the line alike.

pub mod schedule;
pub mod sleep;
pub mod voice;
pub mod weather;
pub mod words;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post, put},
};
use clapier_accounts::{limits::Rule, store::ServiceRow};
use jiff::{Timestamp, tz::TimeZone};
use serde::{Deserialize, Serialize};

use crate::access::Signed;
use crate::{ApiError, AppState, my_rabbit, too_many};
use sleep::{HourMinute, Week};
use weather::{Place, Weather};
use words::Lang;

/// How the burrow's services are set up (`--weather-url`, `--piper`…).
#[derive(Clone, Debug)]
pub struct Config {
    /// Open-Meteo's forecast address; `None` turns the weather off.
    pub forecast: Option<String>,
    pub geocoding: String,
    pub voice: voice::Config,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            forecast: Some(weather::FORECAST.to_string()),
            geocoding: weather::GEOCODING.to_string(),
            voice: voice::Config {
                piper: None,
                voices: None,
                lame: "lame".into(),
            },
        }
    }
}

/// The services' share of the burrow's state.
pub struct Services {
    pub weather: Option<Weather>,
    pub voice: Option<voice::Voice>,
    /// What the scheduler last did to each rabbit (`schedule::Run`).
    runs: Mutex<HashMap<String, schedule::Run>>,
    /// One hand on a rabbit at a time: the scheduler or a gesture.
    hands: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl Services {
    pub async fn new(config: &Config) -> Self {
        let voice = voice::Voice::detect(&config.voice).await;
        if let Some(v) = &voice {
            tracing::info!(
                "a voice: {}",
                [Lang::Fr, Lang::En]
                    .into_iter()
                    .filter(|l| v.speaks(*l))
                    .map(Lang::code)
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        Self {
            weather: config
                .forecast
                .as_deref()
                .map(|f| Weather::new(f, &config.geocoding)),
            voice,
            runs: Mutex::new(HashMap::new()),
            hands: Mutex::new(HashMap::new()),
        }
    }

    fn hand(&self, mac: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.hands
            .lock()
            .expect("hands")
            .entry(mac.to_string())
            .or_default()
            .clone()
    }

    /// Forgets what the scheduler did to a rabbit (let go).
    pub fn forget(&self, mac: &str) {
        self.runs.lock().expect("runs").remove(mac);
    }
}

/// Typed sentences a household's rabbits say in an hour, at most.
pub const SAY_PER_HOUR: usize = 20;

/// The kinds of service, as kept.
pub const SLEEP: &str = "sleep";
pub const WEATHER: &str = "weather";
pub const CLOCK: &str = "clock";

/// The weather service's settings: where, and when to say it (once a day).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeatherSettings {
    pub place: Place,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speak_at: Option<HourMinute>,
}

/// The talking clock has nothing to set: it says the hour, every hour it
/// is awake.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ClockSettings {}

/// A rabbit's services as read from the store, settings parsed (a row
/// that no longer parses counts as absent: never a crash).
#[derive(Clone, Debug, Default)]
pub struct Set {
    pub sleep: Option<(bool, Week)>,
    pub weather: Option<(bool, WeatherSettings, Option<u64>)>,
    pub clock: Option<(bool, Option<u64>)>,
}

impl Set {
    pub fn from_rows(rows: &[ServiceRow]) -> Self {
        let mut set = Set::default();
        for r in rows {
            match r.kind.as_str() {
                SLEEP => {
                    set.sleep = serde_json::from_str(&r.settings)
                        .ok()
                        .map(|w| (r.enabled, w))
                }
                WEATHER => {
                    set.weather = serde_json::from_str(&r.settings)
                        .ok()
                        .map(|w| (r.enabled, w, r.last_run))
                }
                CLOCK => set.clock = Some((r.enabled, r.last_run)),
                _ => {}
            }
        }
        set
    }

    /// The week, and whether it is on (a week never set is the default, off).
    pub fn week(&self) -> (bool, Week) {
        self.sleep.clone().unwrap_or((false, Week::default()))
    }
}

/// The burrow's own time zone: where a rabbit's hours are counted until
/// its household says otherwise.
pub fn home_tz() -> TimeZone {
    TimeZone::system()
}

/// A rabbit's clock: its zone and its language (the burrow's zone and
/// French until told).
#[derive(Clone, Debug)]
pub struct RabbitClock {
    pub tz: TimeZone,
    pub tz_name: String,
    pub lang: Lang,
    pub set: bool,
}

impl RabbitClock {
    pub fn of(row: Option<&clapier_accounts::store::Clock>) -> Self {
        let home = home_tz();
        match row {
            Some(c) => match TimeZone::get(&c.tz) {
                Ok(tz) => Self {
                    tz,
                    tz_name: c.tz.clone(),
                    lang: Lang::parse(&c.lang).unwrap_or(Lang::Fr),
                    set: true,
                },
                Err(_) => Self {
                    tz_name: home.iana_name().unwrap_or("UTC").to_string(),
                    tz: home,
                    lang: Lang::parse(&c.lang).unwrap_or(Lang::Fr),
                    set: true,
                },
            },
            None => Self {
                tz_name: home.iana_name().unwrap_or("UTC").to_string(),
                tz: home,
                lang: Lang::Fr,
                set: false,
            },
        }
    }
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/api/rabbits/{mac}/services", get(api_services))
        .route("/api/rabbits/{mac}/clock", put(api_clock))
        .route("/api/rabbits/{mac}/services/{kind}", put(api_set))
        .route("/api/rabbits/{mac}/sleep", post(api_sleep))
        .route("/api/rabbits/{mac}/try/{kind}", post(api_try))
        .route("/api/rabbits/{mac}/say", post(api_say))
        .route("/api/places", get(api_places))
}

/// Everything the "Services" section shows for one rabbit.
#[derive(Serialize)]
pub struct View {
    tz: String,
    lang: Lang,
    /// The household never said where and how the rabbit speaks: the web
    /// app proposes the browser's zone and the person's language.
    clock_set: bool,
    /// The languages the burrow's voice speaks (none: no voice here).
    voice: Vec<Lang>,
    /// Whom each voice is owed to.
    credits: Vec<voice::Credit>,
    /// The burrow fetches the weather.
    weather_ready: bool,
    asleep: bool,
    /// A hand on it ("sleep now", "wake now") and until when.
    hold: Option<sleep::Hold>,
    /// The week's next change, seconds since the epoch.
    next: Option<Next>,
    sleep: Toggle<Week>,
    weather: Toggle<Option<WeatherSettings>>,
    clock: Toggle<ClockSettings>,
    /// The weather at its place, as the burrow has it.
    report: Option<weather::Report>,
}

#[derive(Serialize)]
struct Next {
    at: i64,
    asleep: bool,
}

#[derive(Serialize)]
struct Toggle<T> {
    enabled: bool,
    settings: T,
}

async fn read_set(app: &AppState, mac: &str) -> Result<(Set, RabbitClock), ApiError> {
    let mut d = app.store.read().await?;
    let rows = d.services_of(mac).await?;
    let clock = d.clock_of(mac).await?;
    Ok((Set::from_rows(&rows), RabbitClock::of(clock.as_ref())))
}

async fn api_services(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path(mac): Path<String>,
) -> Result<Json<View>, ApiError> {
    my_rabbit(&app, &me, &mac).await?;
    let (set, clock) = read_set(&app, &mac).await?;
    let now = Timestamp::now();
    let (on, week) = set.week();
    let report = match (&app.services.weather, &set.weather) {
        (Some(w), Some((true, s, _))) => Some(w.report(&s.place, now).await),
        _ => None,
    };
    Ok(Json(View {
        tz: clock.tz_name.clone(),
        lang: clock.lang,
        clock_set: clock.set,
        voice: app
            .services
            .voice
            .as_ref()
            .map(|v| {
                [Lang::Fr, Lang::En]
                    .into_iter()
                    .filter(|l| v.speaks(*l))
                    .collect()
            })
            .unwrap_or_default(),
        credits: app
            .services
            .voice
            .as_ref()
            .map(voice::Voice::credits)
            .unwrap_or_default(),
        weather_ready: app.services.weather.is_some(),
        asleep: sleep::asleep(&week, on, now, &clock.tz),
        hold: week.live_hold(now),
        next: on
            .then(|| week.next_change(now, &clock.tz))
            .flatten()
            .map(|c| Next {
                at: c.at.as_second(),
                asleep: c.asleep,
            }),
        sleep: Toggle {
            enabled: on,
            settings: Week { hold: None, ..week },
        },
        weather: Toggle {
            enabled: set.weather.as_ref().is_some_and(|w| w.0),
            settings: set.weather.map(|w| w.1),
        },
        clock: Toggle {
            enabled: set.clock.is_some_and(|c| c.0),
            settings: ClockSettings {},
        },
        report,
    }))
}

#[derive(Deserialize)]
pub struct ClockRequest {
    tz: String,
    lang: String,
}

async fn api_clock(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path(mac): Path<String>,
    Json(req): Json<ClockRequest>,
) -> Result<StatusCode, ApiError> {
    my_rabbit(&app, &me, &mac).await?;
    if req.tz.len() > 64 || TimeZone::get(&req.tz).is_err() {
        return Err("tz_unknown".into());
    }
    let lang = Lang::parse(&req.lang).ok_or("lang_unknown")?;
    let mut d = app.store.write().await?;
    d.set_clock(&mac, &req.tz, lang.code()).await?;
    d.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct SetRequest {
    enabled: bool,
    #[serde(default)]
    settings: serde_json::Value,
}

/// A service's settings as typed, checked: the JSON kept.
fn vet_settings(kind: &str, raw: serde_json::Value) -> Result<String, ApiError> {
    let unprocessable = |code| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, code);
    match kind {
        SLEEP => {
            let week: Week =
                serde_json::from_value(raw).map_err(|_| unprocessable("hour_shape"))?;
            // settings saved: a hand on it is lifted
            Ok(serde_json::to_string(&Week { hold: None, ..week }).expect("a week"))
        }
        WEATHER => {
            let w: WeatherSettings =
                serde_json::from_value(raw).map_err(|_| unprocessable("place_needed"))?;
            w.place.vet().map_err(unprocessable)?;
            let w = WeatherSettings {
                place: Place {
                    name: w.place.name.trim().to_string(),
                    ..w.place
                },
                ..w
            };
            Ok(serde_json::to_string(&w).expect("settings"))
        }
        CLOCK => Ok("{}".to_string()),
        _ => Err(ApiError::new(StatusCode::NOT_FOUND, "unknown_service")),
    }
}

async fn api_set(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path((mac, kind)): Path<(String, String)>,
    Json(req): Json<SetRequest>,
) -> Result<StatusCode, ApiError> {
    my_rabbit(&app, &me, &mac).await?;
    let settings = vet_settings(&kind, req.settings)?;
    {
        let mut d = app.store.write().await?;
        d.set_service(&mac, &kind, req.enabled, &settings).await?;
        d.commit().await?;
    }
    // the rabbit follows at once (asleep now, the belly drawn or cleared)
    schedule::now_for(&app, &mac).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct SleepRequest {
    asleep: bool,
}

/// "Sleep now", "wake now": a hand on it until the week agrees.
async fn api_sleep(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path(mac): Path<String>,
    Json(req): Json<SleepRequest>,
) -> Result<StatusCode, ApiError> {
    my_rabbit(&app, &me, &mac).await?;
    let hand = app.services.hand(&mac);
    let _hand = hand.lock().await;
    let (set, clock) = read_set(&app, &mac).await?;
    let (on, week) = set.week();
    let now = Timestamp::now();
    let hold = sleep::hold(&week, on, req.asleep, now, &clock.tz);
    let week = Week {
        hold: Some(hold),
        ..week
    };
    {
        let mut d = app.store.write().await?;
        d.set_service(
            &mac,
            SLEEP,
            on,
            &serde_json::to_string(&week).expect("a week"),
        )
        .await?;
        d.commit().await?;
    }
    // said to the rabbit right away, the greeting included
    let mut run = schedule::run_of(&app, &mac);
    let done = if req.asleep {
        schedule::put_to_sleep(&app, &mac).await
    } else {
        schedule::wake_up(&app, &mac).await
    };
    match done {
        Ok(()) => {
            run.asleep = Some(req.asleep);
            run.asserted = Some(now);
            run.belly = None;
            schedule::keep_run(&app, &mac, run);
            Ok(StatusCode::NO_CONTENT)
        }
        // kept: the scheduler will tell it when it is back
        Err(e) => Err(e),
    }
}

#[derive(Deserialize, Default)]
pub struct TryRequest {
    /// Settings to try before keeping them; the kept ones otherwise.
    #[serde(default)]
    settings: Option<serde_json::Value>,
}

#[derive(Serialize)]
pub struct Tried {
    /// What the rabbit was asked to say, if anything.
    said: Option<String>,
    /// The belly it shows now.
    sky: Option<weather::Sky>,
    celsius: Option<f64>,
}

/// A person's gesture to a service, or a typed sentence: not while it
/// sleeps (wake it first), and a few a minute.
async fn gesture_gate(
    app: &AppState,
    me: &Signed,
    mac: &str,
) -> Result<(Set, RabbitClock), ApiError> {
    my_rabbit(app, me, mac).await?;
    app.limits
        .take(
            &format!("services:{}", me.account.id.as_str()),
            Rule::per_minutes(12, 1),
        )
        .map_err(too_many)?;
    let (set, clock) = read_set(app, mac).await?;
    let (on, week) = set.week();
    if sleep::asleep(&week, on, Timestamp::now(), &clock.tz) {
        return Err(ApiError::new(StatusCode::CONFLICT, "asleep"));
    }
    Ok((set, clock))
}

async fn api_try(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path((mac, kind)): Path<(String, String)>,
    body: Option<Json<TryRequest>>,
) -> Result<Json<Tried>, ApiError> {
    let (set, clock) = gesture_gate(&app, &me, &mac).await?;
    let req = body.map(|Json(b)| b).unwrap_or_default();
    let hand = app.services.hand(&mac);
    let _hand = hand.lock().await;
    match kind.as_str() {
        CLOCK => {
            let h = Timestamp::now().to_zoned_datetime(clock.tz.clone()).hour() as u8;
            let said = schedule::speak(
                &app,
                &mac,
                None,
                clock.lang,
                &words::hour(clock.lang, h),
                true,
            )
            .await?;
            Ok(Json(Tried {
                said: Some(said),
                sky: None,
                celsius: None,
            }))
        }
        WEATHER => {
            let settings = match req.settings {
                Some(raw) => serde_json::from_str::<WeatherSettings>(&vet_settings(WEATHER, raw)?)
                    .expect("vetted"),
                None => set.weather.map(|w| w.1).ok_or_else(|| {
                    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "place_needed")
                })?,
            };
            let weather = app
                .services
                .weather
                .as_ref()
                .ok_or_else(|| ApiError::new(StatusCode::CONFLICT, "weather_off"))?;
            let report = weather.report(&settings.place, Timestamp::now()).await;
            let now = report
                .now
                .ok_or_else(|| ApiError::new(StatusCode::BAD_GATEWAY, "weather_failed"))?;
            schedule::draw_belly(&app, &mac, now.sky).await?;
            let mut run = schedule::run_of(&app, &mac);
            run.belly = Some((now.sky, Timestamp::now()));
            schedule::keep_run(&app, &mac, run);
            let said = match &app.services.voice {
                Some(v) if v.speaks(clock.lang) => {
                    let text = words::weather(
                        clock.lang,
                        &settings.place.name,
                        now.celsius,
                        now.sky,
                        now.day,
                    );
                    let owner = schedule::household(&app, &mac).await;
                    Some(schedule::speak(&app, &mac, owner, clock.lang, &text, false).await?)
                }
                _ => None,
            };
            Ok(Json(Tried {
                said,
                sky: Some(now.sky),
                celsius: Some(now.celsius),
            }))
        }
        _ => Err(ApiError::new(StatusCode::NOT_FOUND, "unknown_service")),
    }
}

#[derive(Deserialize)]
pub struct SayRequest {
    text: String,
}

/// "Type a phrase, it says it": in the rabbit's language, kept in its
/// household's folder (served to its rabbits only).
async fn api_say(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Path(mac): Path<String>,
    Json(req): Json<SayRequest>,
) -> Result<Json<Tried>, ApiError> {
    let text = voice::vet_text(&req.text)?;
    let (_, clock) = gesture_gate(&app, &me, &mac).await?;
    let owner = schedule::household(&app, &mac).await;
    // a household's rabbits say twenty typed sentences an hour at most
    if let Some(h) = &owner {
        app.limits
            .take(
                &format!("say:{}", h.as_str()),
                Rule::per_minutes(SAY_PER_HOUR, 60),
            )
            .map_err(too_many)?;
    }
    let hand = app.services.hand(&mac);
    let _hand = hand.lock().await;
    let said = schedule::speak(&app, &mac, owner, clock.lang, &text, false).await?;
    app.audit(
        clapier_accounts::audit::Entry::new("rabbit.said")
            .account(&me.account.id)
            .rabbit(&mac),
    )
    .await;
    Ok(Json(Tried {
        said: Some(said),
        sky: None,
        celsius: None,
    }))
}

#[derive(Deserialize)]
pub struct PlacesQuery {
    q: String,
    #[serde(default)]
    lang: Option<String>,
}

/// Places by name, for the weather's settings (Open-Meteo's geocoding,
/// GeoNames data, CC BY 4.0).
async fn api_places(
    State(app): State<Arc<AppState>>,
    me: Signed,
    Query(q): Query<PlacesQuery>,
) -> Result<Json<Vec<weather::Found>>, ApiError> {
    let name = q.q.trim();
    if name.chars().count() < 2 || name.chars().count() > 80 {
        return Err("place_name".into());
    }
    app.limits
        .take(
            &format!("places:{}", me.account.id.as_str()),
            Rule::per_minutes(20, 1),
        )
        .map_err(too_many)?;
    let weather = app
        .services
        .weather
        .as_ref()
        .ok_or_else(|| ApiError::new(StatusCode::CONFLICT, "weather_off"))?;
    let lang = q.lang.as_deref().and_then(Lang::parse).unwrap_or(Lang::Fr);
    weather
        .find(name, lang.code())
        .await
        .map(Json)
        .map_err(|_| ApiError::new(StatusCode::BAD_GATEWAY, "weather_failed"))
}
