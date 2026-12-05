//! The burrow's one scheduler: every [`TICK`], each rabbit with services
//! is told what its week, its clock and its weather say, through
//! [`crate::order`]. The settings and when each service last ran are in
//! the database, so a restart picks up where it was; what it already did
//! to the rabbit (asleep, its belly) is in memory and simply said again
//! after a restart. Something due while the burrow was down is done if it
//! is less than [`GRACE`] late, never hours later. Asleep, a rabbit hears
//! nothing from its services.

use std::sync::Arc;
use std::time::Duration;

use clapier_accounts::Id;
use jiff::{Timestamp, tz::TimeZone};

use super::{RabbitClock, Set, sleep, weather::Sky, words};
use crate::{ApiError, AppState};

pub const TICK: Duration = Duration::from_secs(20);
/// How late something due may still be done (the hour said, the weather).
pub const GRACE: Duration = Duration::from_secs(10 * 60);
/// A sleeping rabbit is told again it sleeps this often (it may have
/// restarted meanwhile, lights on).
pub const REASSERT: Duration = Duration::from_secs(30 * 60);
/// A belly is drawn again this often even when the sky did not change.
pub const REDRAW: Duration = Duration::from_secs(30 * 60);
/// How long what was said stays on disk, by last use.
pub const KEEP_HOURS: Duration = Duration::from_secs(40 * 24 * 3600);
pub const KEEP_TYPED: Duration = Duration::from_secs(2 * 24 * 3600);

/// What the scheduler last did to a rabbit.
#[derive(Clone, Debug, Default)]
pub struct Run {
    /// Asleep or awake as last told; `None` since the burrow started.
    pub asleep: Option<bool>,
    pub asserted: Option<Timestamp>,
    /// The sky on its belly, and when it was drawn.
    pub belly: Option<(Sky, Timestamp)>,
}

pub fn run_of(app: &AppState, mac: &str) -> Run {
    app.services
        .runs
        .lock()
        .expect("runs")
        .get(mac)
        .cloned()
        .unwrap_or_default()
}

pub fn keep_run(app: &AppState, mac: &str, run: Run) {
    app.services
        .runs
        .lock()
        .expect("runs")
        .insert(mac.to_string(), run);
}

/// The scheduler, forever (the hourly pruning of what was said with it).
pub async fn run(app: Arc<AppState>) {
    let mut pruned: Option<Timestamp> = None;
    loop {
        let now = Timestamp::now();
        tick(&app, now).await;
        if pruned.is_none_or(|p| now.duration_since(p).as_secs() > 3600) {
            prune(&app).await;
            pruned = Some(now);
        }
        tokio::time::sleep(TICK).await;
    }
}

/// One pass over every rabbit with services, at `now`; each rabbit on its
/// own task, the pass done when all are.
pub async fn tick(app: &Arc<AppState>, now: Timestamp) {
    let read = async {
        let mut d = app.store.read().await?;
        Ok::<_, clapier_accounts::store::Fail>((d.all_services().await?, d.all_clocks().await?))
    };
    let (rows, clocks) = match read.await {
        Ok(read) => read,
        Err(e) => {
            tracing::warn!("services: nothing read ({e:?})");
            return;
        }
    };
    let mut macs: Vec<&str> = rows.iter().map(|r| r.mac.as_str()).collect();
    macs.dedup();
    let mut tasks = tokio::task::JoinSet::new();
    for mac in macs {
        let mine: Vec<_> = rows.iter().filter(|r| r.mac == mac).cloned().collect();
        let set = Set::from_rows(&mine);
        let clock = RabbitClock::of(clocks.iter().find(|c| c.mac == mac));
        let (app, mac) = (app.clone(), mac.to_string());
        tasks.spawn(async move {
            let hand = app.services.hand(&mac);
            let _hand = hand.lock().await;
            act(&app, &mac, &set, &clock, now).await;
        });
    }
    while tasks.join_next().await.is_some() {}
    // the talking clocks' next hour, made ahead
    if app.services.voice.is_some() {
        let mut clocks_on: Vec<(words::Lang, TimeZone)> = Vec::new();
        for row in rows.iter().filter(|r| r.kind == super::CLOCK && r.enabled) {
            let c = RabbitClock::of(clocks.iter().find(|c| c.mac == row.mac));
            if app
                .services
                .voice
                .as_ref()
                .is_some_and(|v| v.speaks(c.lang))
            {
                clocks_on.push((c.lang, c.tz));
            }
        }
        warm(app, &clocks_on, now).await;
    }
}

/// After a person changed a rabbit's services: the rabbit follows now.
pub async fn now_for(app: &Arc<AppState>, mac: &str) {
    let read = async {
        let mut d = app.store.read().await?;
        Ok::<_, clapier_accounts::store::Fail>((d.services_of(mac).await?, d.clock_of(mac).await?))
    };
    let Ok((rows, clock)) = read.await else {
        return;
    };
    let set = Set::from_rows(&rows);
    let clock = RabbitClock::of(clock.as_ref());
    let hand = app.services.hand(mac);
    let _hand = hand.lock().await;
    act(app, mac, &set, &clock, Timestamp::now()).await;
}

/// The latest `at` (local) not after `now`, if it is less than [`GRACE`]
/// old and nothing ran since: what is due now.
pub fn due(
    now: Timestamp,
    tz: &TimeZone,
    at: sleep::HourMinute,
    last_run: Option<u64>,
) -> Option<Timestamp> {
    let today = now.to_zoned_datetime(tz.clone()).date();
    let slot = [Some(today), today.yesterday().ok()]
        .into_iter()
        .flatten()
        .filter_map(|d| at.on(d, tz))
        .find(|t| *t <= now)?;
    let late = now.duration_since(slot).as_secs();
    let ran_since = last_run.is_some_and(|l| l as i64 >= slot.as_second());
    (late <= GRACE.as_secs() as i64 && !ran_since).then_some(slot)
}

/// The full hour to say at `now`, if one is due (and when it struck).
pub fn hour_due(now: Timestamp, tz: &TimeZone, last_run: Option<u64>) -> Option<(u8, Timestamp)> {
    let h = now.to_zoned_datetime(tz.clone()).hour() as u8;
    due(now, tz, sleep::HourMinute::new(h, 0), last_run).map(|slot| (h, slot))
}

/// What a rabbit's services say at `now`, done.
pub async fn act(app: &Arc<AppState>, mac: &str, set: &Set, clock: &RabbitClock, now: Timestamp) {
    let mut run = run_of(app, mac);
    let (on, week) = set.week();
    let asleep = sleep::asleep(&week, on, now, &clock.tz);
    let since = |t: Option<Timestamp>| t.map(|t| now.duration_since(t).as_secs());
    match (run.asleep, asleep) {
        (Some(true), true) => {
            if since(run.asserted).is_none_or(|s| s >= REASSERT.as_secs() as i64)
                && put_to_sleep(app, mac).await.is_ok()
            {
                run.asserted = Some(now);
            }
        }
        (_, true) => {
            if put_to_sleep(app, mac).await.is_ok() {
                run = Run {
                    asleep: Some(true),
                    asserted: Some(now),
                    belly: None,
                };
            }
        }
        (Some(true), false) => {
            if wake_up(app, mac).await.is_ok() {
                run = Run {
                    asleep: Some(false),
                    asserted: Some(now),
                    belly: None,
                };
            }
        }
        // awake, and the burrow just started or it already was: no greeting
        (_, false) => run.asleep = Some(false),
    }
    if asleep {
        keep_run(app, mac, run);
        return;
    }
    let mut spoke = false;
    // the talking clock
    if let Some((true, last)) = set.clock
        && app
            .services
            .voice
            .as_ref()
            .is_some_and(|v| v.speaks(clock.lang))
        && let Some((h, slot)) = hour_due(now, &clock.tz, last)
    {
        ran(app, mac, super::CLOCK, slot).await;
        spoke = speak(
            app,
            mac,
            None,
            clock.lang,
            &words::hour(clock.lang, h),
            true,
        )
        .await
        .is_ok();
    }
    // the weather: on its belly, and said once a day if asked
    match (&set.weather, &app.services.weather) {
        (Some((true, settings, last)), Some(weather)) => {
            let report = weather.report(&settings.place, now).await;
            if let Some(n) = &report.now {
                let stale = run.belly.is_none_or(|(sky, at)| {
                    sky != n.sky || now.duration_since(at).as_secs() >= REDRAW.as_secs() as i64
                });
                if stale && draw_belly(app, mac, n.sky).await.is_ok() {
                    run.belly = Some((n.sky, now));
                }
                if let Some(at) = settings.speak_at
                    && !spoke
                    && app
                        .services
                        .voice
                        .as_ref()
                        .is_some_and(|v| v.speaks(clock.lang))
                    && let Some(slot) = due(now, &clock.tz, at, *last)
                {
                    ran(app, mac, super::WEATHER, slot).await;
                    let text =
                        words::weather(clock.lang, &settings.place.name, n.celsius, n.sky, n.day);
                    let owner = household(app, mac).await;
                    let _ = speak(app, mac, owner, clock.lang, &text, false).await;
                }
            }
        }
        _ => {
            // the weather off: its belly cleared, once
            if run.belly.is_some() && clear_belly(app, mac).await.is_ok() {
                run.belly = None;
            }
        }
    }
    keep_run(app, mac, run);
}

async fn ran(app: &AppState, mac: &str, kind: &str, slot: Timestamp) {
    let done = async {
        let mut d = app.store.write().await?;
        d.service_ran(mac, kind, slot.as_second().max(0) as u64)
            .await?;
        d.commit().await
    };
    if let Err(e) = done.await {
        tracing::warn!("services: {kind} of {mac} not marked ({e:?})");
    }
}

/// The household a rabbit belongs to.
pub async fn household(app: &AppState, mac: &str) -> Option<Id> {
    app.store
        .read()
        .await
        .ok()?
        .household_of(mac)
        .await
        .ok()
        .flatten()
}

/// Its ears' "up", as its household calibrated them.
fn ears_up(app: &AppState, mac: &str) -> [u8; 2] {
    app.tree
        .overlay
        .as_deref()
        .and_then(|o| crate::read_ears_up(o, mac))
        .unwrap_or([0, 0])
}

/// A pose counted from up (0 up, 8 down), in the rabbit's own positions.
fn ears_at(app: &AppState, mac: &str, pose: u8) -> String {
    let up = ears_up(app, mac);
    format!("ears {} {}", (pose + up[0]) % 17, (pose + up[1]) % 17)
}

async fn orders(app: &AppState, mac: &str, verbs: &[String]) -> Result<(), ApiError> {
    for verb in verbs {
        crate::order(app, mac, verb).await?;
    }
    Ok(())
}

/// Asleep: silent, lights off, ears down.
pub async fn put_to_sleep(app: &AppState, mac: &str) -> Result<(), ApiError> {
    orders(
        app,
        mac,
        &[
            "stop".to_string(),
            "color 000000".to_string(),
            "led 1 000000".to_string(),
            "led 2 000000".to_string(),
            "led 3 000000".to_string(),
            ears_at(app, mac, 8),
        ],
    )
    .await
}

/// Awake: ears up, its colour back, a warm glow on its belly a moment.
pub async fn wake_up(app: &AppState, mac: &str) -> Result<(), ApiError> {
    orders(
        app,
        mac,
        &[
            ears_at(app, mac, 0),
            "color 7c5cff".to_string(),
            "led 1 ffa000".to_string(),
            "led 2 ffd23f".to_string(),
            "led 3 ffa000".to_string(),
        ],
    )
    .await?;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    clear_belly(app, mac).await
}

pub async fn draw_belly(app: &AppState, mac: &str, sky: Sky) -> Result<(), ApiError> {
    let [l, m, r] = sky.belly();
    orders(
        app,
        mac,
        &[
            format!("led 1 {l}"),
            format!("led 2 {m}"),
            format!("led 3 {r}"),
        ],
    )
    .await
}

pub async fn clear_belly(app: &AppState, mac: &str) -> Result<(), ApiError> {
    orders(
        app,
        mac,
        &[
            "led 1 000000".to_string(),
            "led 2 000000".to_string(),
            "led 3 000000".to_string(),
        ],
    )
    .await
}

/// Where what is said is kept: the burrow's `.voice` (`household` none:
/// the hours, the same for every rabbit) or a household's.
fn voice_dir(app: &AppState, household: Option<&Id>) -> Option<std::path::PathBuf> {
    let overlay = app.tree.overlay.as_deref()?;
    Some(match household {
        Some(h) => crate::household_dir(overlay, h).join("vl/.voice"),
        None => overlay.join("common/vl/.voice"),
    })
}

/// `text` said by the rabbit: made (or found) in its folder, then played.
/// Answers the path the rabbit was asked to stream.
pub async fn speak(
    app: &AppState,
    mac: &str,
    household: Option<Id>,
    lang: words::Lang,
    text: &str,
    chime: bool,
) -> Result<String, ApiError> {
    let path = make(app, household, lang, text, chime).await?;
    crate::order(app, mac, &format!("play {path}")).await?;
    Ok(path)
}

/// `text` made (or found) in the voice's cache: the path a rabbit streams.
pub async fn make(
    app: &AppState,
    household: Option<Id>,
    lang: words::Lang,
    text: &str,
    chime: bool,
) -> Result<String, ApiError> {
    let voice = app
        .services
        .voice
        .as_ref()
        .filter(|v| v.speaks(lang))
        .ok_or_else(|| ApiError::new(axum::http::StatusCode::CONFLICT, "no_voice"))?;
    let dir = voice_dir(app, household.as_ref())
        .ok_or_else(|| ApiError::new(axum::http::StatusCode::CONFLICT, "no_overlay"))?;
    let name = voice
        .say(&dir, lang, text, chime)
        .await
        .map_err(|why| match why {
            super::voice::Mute::Busy => {
                ApiError::new(axum::http::StatusCode::SERVICE_UNAVAILABLE, "voice_busy")
            }
            why => {
                tracing::warn!("the voice failed: {why:?}");
                ApiError::new(
                    axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                    "voice_failed",
                )
            }
        })?;
    Ok(format!("/vl/.voice/{name}"))
}

/// From ten to the hour, the next hour's sentence made ahead, once per
/// language and zone in use: at the hour, every rabbit is served the same
/// file, and the voice has nothing left to do.
async fn warm(app: &AppState, clocks: &[(words::Lang, TimeZone)], now: Timestamp) {
    let mut ahead: Vec<(words::Lang, u8)> = Vec::new();
    for (lang, tz) in clocks {
        let z = now.to_zoned_datetime(tz.clone());
        if z.minute() < 50 {
            continue;
        }
        let next = ((z.hour() + 1) % 24) as u8;
        if !ahead.contains(&(*lang, next)) {
            ahead.push((*lang, next));
        }
    }
    for (lang, h) in ahead {
        if let Err(e) = make(app, None, lang, &words::hour(lang, h), true).await {
            tracing::warn!("the next hour not made ahead: {}", e.code);
        }
    }
}

/// What was said and not used again for a while, removed.
async fn prune(app: &AppState) {
    let Some(overlay) = app.tree.overlay.clone() else {
        return;
    };
    let _ = tokio::task::spawn_blocking(move || {
        super::voice::prune(&overlay.join("common/vl/.voice"), KEEP_HOURS);
        if let Ok(households) = std::fs::read_dir(overlay.join("households")) {
            for h in households.flatten() {
                super::voice::prune(&h.path().join("vl/.voice"), KEEP_TYPED);
            }
        }
    })
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use sleep::HourMinute;

    fn paris() -> TimeZone {
        TimeZone::get("Europe/Paris").unwrap()
    }

    fn at(s: &str) -> Timestamp {
        format!("{s}[Europe/Paris]")
            .parse::<jiff::ZonedDateTime>()
            .unwrap()
            .timestamp()
    }

    #[test]
    fn the_hour_is_said_once_and_never_late() {
        let tz = paris();
        // on the hour, and a few minutes after (the burrow was busy)
        assert_eq!(
            hour_due(at("2026-12-07T18:00:05"), &tz, None).map(|d| d.0),
            Some(18)
        );
        assert_eq!(
            hour_due(at("2026-12-07T18:09:00"), &tz, None).map(|d| d.0),
            Some(18)
        );
        // not twice
        let slot = at("2026-12-07T18:00").as_second() as u64;
        assert_eq!(hour_due(at("2026-12-07T18:00:30"), &tz, Some(slot)), None);
        // the burrow was down: a quarter past is too late, wait for the next
        assert_eq!(hour_due(at("2026-12-07T18:15:00"), &tz, None), None);
        assert_eq!(hour_due(at("2026-12-07T23:59:00"), &tz, Some(slot)), None);
        assert_eq!(
            hour_due(at("2026-12-08T00:00:00"), &tz, Some(slot)).map(|d| d.0),
            Some(0)
        );
    }

    #[test]
    fn a_daily_moment_survives_a_restart_but_not_hours_late() {
        let tz = paris();
        let seven = HourMinute::new(7, 30);
        // due at 7:30, still at 7:38 after a restart, never at 11:00
        assert!(due(at("2026-12-07T07:30:00"), &tz, seven, None).is_some());
        assert!(due(at("2026-12-07T07:38:00"), &tz, seven, None).is_some());
        assert!(due(at("2026-12-07T11:00:00"), &tz, seven, None).is_none());
        // ran yesterday: due again today
        let yesterday = at("2026-12-06T07:30").as_second() as u64;
        assert!(due(at("2026-12-07T07:31:00"), &tz, seven, Some(yesterday)).is_some());
        // ran today: not again
        let today = at("2026-12-07T07:30").as_second() as u64;
        assert!(due(at("2026-12-07T07:31:00"), &tz, seven, Some(today)).is_none());
        // a moment just before midnight, checked just after
        let late = HourMinute::new(23, 58);
        assert!(due(at("2026-12-08T00:03:00"), &tz, late, None).is_some());
    }

    #[test]
    fn hours_are_counted_in_the_rabbits_zone() {
        // 18:00 in Paris is 17:00 in Dublin and 12:00 in New York
        let now = at("2026-12-07T18:00:10");
        let dublin = TimeZone::get("Europe/Dublin").unwrap();
        let ny = TimeZone::get("America/New_York").unwrap();
        assert_eq!(hour_due(now, &dublin, None).map(|d| d.0), Some(17));
        assert_eq!(hour_due(now, &ny, None).map(|d| d.0), Some(12));
    }
}
