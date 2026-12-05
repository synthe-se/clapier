//! A rabbit's services and its clock, as the store keeps them. The rules
//! (which kinds, what settings) are clapier's (`crates/clapier/src/
//! services`); here they are rows. Every query names the rabbit: the
//! routes reach these only after the wall let the person through to it.

use super::{Db, Fail, sql, unix};
use crate::Unix;

/// One service of one rabbit, as kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceRow {
    pub mac: String,
    pub kind: String,
    pub enabled: bool,
    /// JSON, as clapier checked it.
    pub settings: String,
    /// When the scheduler last acted on it.
    pub last_run: Option<Unix>,
}

/// A rabbit's clock: its time zone (IANA name) and its language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clock {
    pub mac: String,
    pub tz: String,
    pub lang: String,
}

struct Row {
    mac: String,
    kind: String,
    enabled: bool,
    settings: String,
    last_run: Option<i64>,
}

impl From<Row> for ServiceRow {
    fn from(r: Row) -> Self {
        ServiceRow {
            mac: r.mac,
            kind: r.kind,
            enabled: r.enabled,
            settings: r.settings,
            last_run: r.last_run.map(unix),
        }
    }
}

impl Db {
    /// The services of one rabbit, by kind.
    pub async fn services_of(&mut self, mac: &str) -> Result<Vec<ServiceRow>, Fail> {
        Ok(sqlx::query_as!(
            Row,
            r#"SELECT mac AS "mac!", kind AS "kind!", enabled AS "enabled: bool", settings, last_run
               FROM services WHERE mac = ?1 ORDER BY kind"#,
            mac
        )
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .map(ServiceRow::from)
        .collect())
    }

    /// Every service of every rabbit somebody owns: what the scheduler
    /// walks through.
    pub async fn all_services(&mut self) -> Result<Vec<ServiceRow>, Fail> {
        Ok(sqlx::query_as!(
            Row,
            r#"SELECT s.mac AS "mac!", s.kind AS "kind!", s.enabled AS "enabled: bool", s.settings, s.last_run
               FROM services s JOIN rabbits r ON r.mac = s.mac ORDER BY s.mac, s.kind"#
        )
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .map(ServiceRow::from)
        .collect())
    }

    /// Turns a service on or off with its settings; when it ran is kept.
    pub async fn set_service(
        &mut self,
        mac: &str,
        kind: &str,
        enabled: bool,
        settings: &str,
    ) -> Result<(), Fail> {
        if self.ownership(mac).await?.is_none() {
            return Err("unknown_rabbit".into());
        }
        let at = sql(crate::now());
        sqlx::query!(
            "INSERT INTO services (mac, kind, enabled, settings, updated) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (mac, kind) DO UPDATE SET enabled = ?3, settings = ?4, updated = ?5",
            mac,
            kind,
            enabled,
            settings,
            at
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    /// The scheduler acted on a service at `at`.
    pub async fn service_ran(&mut self, mac: &str, kind: &str, at: Unix) -> Result<(), Fail> {
        let at = sql(at);
        sqlx::query!(
            "UPDATE services SET last_run = ?3 WHERE mac = ?1 AND kind = ?2",
            mac,
            kind,
            at
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn clock_of(&mut self, mac: &str) -> Result<Option<Clock>, Fail> {
        Ok(sqlx::query_as!(
            Clock,
            r#"SELECT mac AS "mac!", tz, lang FROM rabbit_clock WHERE mac = ?1"#,
            mac
        )
        .fetch_optional(&mut *self.tx)
        .await?)
    }

    pub async fn all_clocks(&mut self) -> Result<Vec<Clock>, Fail> {
        Ok(sqlx::query_as!(
            Clock,
            r#"SELECT mac AS "mac!", tz, lang FROM rabbit_clock ORDER BY mac"#
        )
        .fetch_all(&mut *self.tx)
        .await?)
    }

    /// The time zone and language a rabbit's services keep (checked by
    /// clapier: a zone it knows, `fr` or `en`).
    pub async fn set_clock(&mut self, mac: &str, tz: &str, lang: &str) -> Result<(), Fail> {
        if self.ownership(mac).await?.is_none() {
            return Err("unknown_rabbit".into());
        }
        sqlx::query!(
            "INSERT INTO rabbit_clock (mac, tz, lang) VALUES (?1, ?2, ?3)
             ON CONFLICT (mac) DO UPDATE SET tz = ?2, lang = ?3",
            mac,
            tz,
            lang
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }
}
