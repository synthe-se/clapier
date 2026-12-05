//! Rabbits paired, and the relations between households that pairs
//! across two of them stand on (`docs/partners.md`).
//!
//! - **Within one household**: an owner pairs two of its rabbits.
//! - **Across two**: a household invites another with a code; the other
//!   accepts (or declines, or blocks); then each side offers one of its
//!   rabbits, and when both have, they pair. Nothing is shared before the
//!   invitation is accepted; either side ends the relation at any time,
//!   and every pair on it goes with it.
//! - A rabbit has one partner at most, and is offered in one relation at
//!   most. A rabbit let go, a household deleted: their pairs and offers go
//!   with them (the foreign keys).

use super::{Db, Fail, sql, unix};
use crate::{Id, Unix, now, secret};

/// How long an invitation to a relation waits for its taker.
pub const RELATION_INVITATION_TTL: Unix = 7 * 24 * 3600;

/// A rabbit's partner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Partner {
    pub mac: String,
    pub partner: String,
    /// The relation the pair stands on; `None` within one household.
    pub relation: Option<Id>,
    pub since: Unix,
}

/// Two households, once one invited the other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relation {
    pub id: Id,
    pub proposer: Id,
    /// `None` while the invitation is open.
    pub accepter: Option<Id>,
    pub created: Unix,
    /// The invitation's end, while it is open.
    pub expires: Option<Unix>,
    pub accepted: Option<Unix>,
}

impl Relation {
    /// The other household, seen from `household`.
    pub fn other(&self, household: &Id) -> Option<&Id> {
        if &self.proposer == household {
            self.accepter.as_ref()
        } else if self.accepter.as_ref() == Some(household) {
            Some(&self.proposer)
        } else {
            None
        }
    }
}

struct RelationRow {
    id: String,
    proposer: String,
    accepter: Option<String>,
    created: i64,
    expires: Option<i64>,
    accepted: Option<i64>,
}

impl From<RelationRow> for Relation {
    fn from(r: RelationRow) -> Self {
        Relation {
            id: Id(r.id),
            proposer: Id(r.proposer),
            accepter: r.accepter.map(Id),
            created: unix(r.created),
            expires: r.expires.map(unix),
            accepted: r.accepted.map(unix),
        }
    }
}

/// The alphabet of a code typed by hand: Crockford's base 32, no I, L,
/// O, U to mistake.
const CODE_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// A new invitation code: twelve characters, 60 random bits, shown as
/// `XXXX-XXXX-XXXX`. Guessing is held back by the limits on taking one.
pub fn relation_code() -> String {
    let bytes = secret::random::<12>();
    let chars: Vec<char> = bytes
        .iter()
        .map(|b| CODE_ALPHABET[usize::from(b & 31)] as char)
        .collect();
    let s: String = chars.into_iter().collect();
    format!("{}-{}-{}", &s[0..4], &s[4..8], &s[8..12])
}

/// A code as typed or carried by a link: case, dashes and spaces aside,
/// the letters people mistake for digits read as those digits.
pub fn normalize_relation_code(typed: &str) -> String {
    typed
        .chars()
        .filter(|c| !matches!(c, '-' | ' ' | '\u{a0}'))
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        })
        .collect()
}

fn code_digest(typed: &str) -> String {
    secret::digest(&format!("relation:{}", normalize_relation_code(typed)))
}

impl Db {
    // ── pairs ──

    /// A rabbit's partner, if it has one.
    pub async fn partner_of(&mut self, mac: &str) -> Result<Option<Partner>, Fail> {
        let row = sqlx::query!(
            r#"SELECT mac AS "mac!", partner, relation, since FROM partners WHERE mac = ?1"#,
            mac
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        Ok(row.map(|r| Partner {
            mac: r.mac,
            partner: r.partner,
            relation: r.relation.map(Id),
            since: unix(r.since),
        }))
    }

    /// A rabbit paired, or offered in a relation: it takes no other.
    async fn busy(&mut self, mac: &str) -> Result<bool, Fail> {
        let n = sqlx::query_scalar!(
            r#"SELECT (SELECT count(*) FROM partners WHERE mac = ?1)
                    + (SELECT count(*) FROM offers WHERE mac = ?1) AS "n!: i64""#,
            mac
        )
        .fetch_one(&mut *self.tx)
        .await?;
        Ok(n > 0)
    }

    async fn insert_pair(
        &mut self,
        a: &str,
        b: &str,
        relation: Option<&Id>,
        by: Option<&Id>,
    ) -> Result<(), Fail> {
        let (rel, by, at) = (relation.map(Id::as_str), by.map(Id::as_str), sql(now()));
        for (x, y) in [(a, b), (b, a)] {
            sqlx::query!(
                "INSERT INTO partners (mac, partner, relation, by_account, since) VALUES (?1, ?2, ?3, ?4, ?5)",
                x,
                y,
                rel,
                by,
                at
            )
            .execute(&mut *self.tx)
            .await?;
        }
        Ok(())
    }

    /// Two rabbits of one household paired. The caller checked the person
    /// may pair in that household; here, that both are its own and free.
    pub async fn pair_within(
        &mut self,
        household: &Id,
        a: &str,
        b: &str,
        by: &Id,
    ) -> Result<(), Fail> {
        if a == b {
            return Err("pair_self".into());
        }
        for mac in [a, b] {
            match self.ownership(mac).await? {
                Some(o) if &o.household == household => {}
                // another household's, or nobody's: the same as unknown
                _ => return Err("unknown_rabbit".into()),
            }
        }
        if self.busy(a).await? || self.busy(b).await? {
            return Err("rabbit_paired".into());
        }
        self.insert_pair(a, b, None, Some(by)).await
    }

    /// A rabbit unpaired, by its own household: its pair goes, and when
    /// the pair stood on a relation, its household's offer too (so that it
    /// does not form again). The relation itself stays.
    pub async fn unpair(&mut self, household: &Id, mac: &str) -> Result<bool, Fail> {
        let Some(p) = self.partner_of(mac).await? else {
            // offered but not paired yet: the offer is withdrawn
            let hid = household.as_str();
            let r = sqlx::query!(
                "DELETE FROM offers WHERE mac = ?1 AND household = ?2",
                mac,
                hid
            )
            .execute(&mut *self.tx)
            .await?;
            return Ok(r.rows_affected() > 0);
        };
        sqlx::query!(
            "DELETE FROM partners WHERE mac = ?1 OR partner = ?1",
            mac
        )
        .execute(&mut *self.tx)
        .await?;
        if p.relation.is_some() {
            let hid = household.as_str();
            sqlx::query!(
                "DELETE FROM offers WHERE mac = ?1 AND household = ?2",
                mac,
                hid
            )
            .execute(&mut *self.tx)
            .await?;
        }
        Ok(true)
    }

    // ── relations ──

    /// An invitation from `household` to another; returns the code, shown
    /// once (kept as a digest).
    pub async fn propose(&mut self, household: &Id, by: &Id) -> Result<(String, Relation), Fail> {
        let code = relation_code();
        let r = Relation {
            id: Id::new(),
            proposer: household.clone(),
            accepter: None,
            created: now(),
            expires: Some(now() + RELATION_INVITATION_TTL),
            accepted: None,
        };
        let (id, hid, digest, by, created, expires) = (
            r.id.as_str(),
            household.as_str(),
            code_digest(&code),
            by.as_str(),
            sql(r.created),
            r.expires.map(sql),
        );
        sqlx::query!(
            "INSERT INTO relations (id, proposer, digest, by_account, created, expires) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            id,
            hid,
            digest,
            by,
            created,
            expires
        )
        .execute(&mut *self.tx)
        .await?;
        Ok((code, r))
    }

    /// An open invitation by its code: not taken, not expired.
    pub async fn proposal(&mut self, code: &str) -> Result<Option<Relation>, Fail> {
        let (digest, at) = (code_digest(code), sql(now()));
        Ok(sqlx::query_as!(
            RelationRow,
            r#"SELECT id AS "id!", proposer, accepter, created, expires, accepted
               FROM relations WHERE digest = ?1 AND accepter IS NULL AND expires > ?2"#,
            digest,
            at
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .map(Relation::from))
    }

    pub async fn relation(&mut self, id: &Id) -> Result<Option<Relation>, Fail> {
        let id = id.as_str();
        Ok(sqlx::query_as!(
            RelationRow,
            r#"SELECT id AS "id!", proposer, accepter, created, expires, accepted
               FROM relations WHERE id = ?1"#,
            id
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .map(Relation::from))
    }

    /// Whether either household blocked the other.
    pub async fn blocked_between(&mut self, a: &Id, b: &Id) -> Result<bool, Fail> {
        let (a, b) = (a.as_str(), b.as_str());
        let n = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!: i64" FROM blocks
               WHERE (household = ?1 AND blocked = ?2) OR (household = ?2 AND blocked = ?1)"#,
            a,
            b
        )
        .fetch_one(&mut *self.tx)
        .await?;
        Ok(n > 0)
    }

    /// `household` takes an invitation: the relation is made. Its own
    /// invitation, one between households already related, one from or to
    /// a household blocked: refused, a block said as an unknown code to
    /// whoever did not make it.
    pub async fn accept_relation(&mut self, code: &str, household: &Id) -> Result<Relation, Fail> {
        let r = self
            .proposal(code)
            .await?
            .ok_or("relation_invitation_unknown")?;
        if &r.proposer == household {
            return Err("relation_own".into());
        }
        if self.blocked_between(&r.proposer, household).await? {
            let hid = household.as_str();
            let theirs = r.proposer.as_str();
            let mine = sqlx::query_scalar!(
                r#"SELECT count(*) AS "n!: i64" FROM blocks WHERE household = ?1 AND blocked = ?2"#,
                hid,
                theirs
            )
            .fetch_one(&mut *self.tx)
            .await?;
            return Err(if mine > 0 {
                "relation_blocked"
            } else {
                "relation_invitation_unknown"
            }
            .into());
        }
        if self.related(&r.proposer, household).await?.is_some() {
            return Err("relation_exists".into());
        }
        let (id, hid, at) = (r.id.as_str(), household.as_str(), sql(now()));
        sqlx::query!(
            "UPDATE relations SET accepter = ?2, accepted = ?3, digest = NULL, expires = NULL WHERE id = ?1",
            id,
            hid,
            at
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(self.relation(&r.id).await?.expect("just accepted"))
    }

    /// `household` turns an invitation down: it is gone, and its maker
    /// blocked when asked.
    pub async fn decline_relation(
        &mut self,
        code: &str,
        household: &Id,
        block: bool,
    ) -> Result<(), Fail> {
        let r = self
            .proposal(code)
            .await?
            .ok_or("relation_invitation_unknown")?;
        if &r.proposer == household {
            return Err("relation_own".into());
        }
        let id = r.id.as_str();
        sqlx::query!("DELETE FROM relations WHERE id = ?1", id)
            .execute(&mut *self.tx)
            .await?;
        if block {
            self.block(household, &r.proposer).await?;
        }
        Ok(())
    }

    /// The relation between two households, accepted.
    pub async fn related(&mut self, a: &Id, b: &Id) -> Result<Option<Relation>, Fail> {
        let (a, b) = (a.as_str(), b.as_str());
        Ok(sqlx::query_as!(
            RelationRow,
            r#"SELECT id AS "id!", proposer, accepter, created, expires, accepted FROM relations
               WHERE accepter IS NOT NULL
                 AND ((proposer = ?1 AND accepter = ?2) OR (proposer = ?2 AND accepter = ?1))"#,
            a,
            b
        )
        .fetch_optional(&mut *self.tx)
        .await?
        .map(Relation::from))
    }

    /// A household's relations: those accepted, and its own invitations
    /// still open (expired ones are not listed).
    pub async fn relations_of(&mut self, household: &Id) -> Result<Vec<Relation>, Fail> {
        let (hid, at) = (household.as_str(), sql(now()));
        Ok(sqlx::query_as!(
            RelationRow,
            r#"SELECT id AS "id!", proposer, accepter, created, expires, accepted FROM relations
               WHERE (accepter IS NOT NULL AND (proposer = ?1 OR accepter = ?1))
                  OR (accepter IS NULL AND proposer = ?1 AND expires > ?2)
               ORDER BY created, id"#,
            hid,
            at
        )
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .map(Relation::from)
        .collect())
    }

    /// `household` ends a relation it is in, or withdraws an invitation it
    /// made: every pair and offer on it goes with it. The other household
    /// is blocked when asked.
    pub async fn end_relation(
        &mut self,
        id: &Id,
        household: &Id,
        block: bool,
    ) -> Result<Relation, Fail> {
        let r = self
            .relation(id)
            .await?
            .filter(|r| &r.proposer == household || r.accepter.as_ref() == Some(household))
            .ok_or("unknown_relation")?;
        let rid = r.id.as_str();
        sqlx::query!("DELETE FROM relations WHERE id = ?1", rid)
            .execute(&mut *self.tx)
            .await?;
        if block && let Some(other) = r.other(household) {
            let other = other.clone();
            self.block(household, &other).await?;
        }
        Ok(r)
    }

    pub async fn block(&mut self, household: &Id, other: &Id) -> Result<(), Fail> {
        let (hid, oid, at) = (household.as_str(), other.as_str(), sql(now()));
        sqlx::query!(
            "INSERT OR IGNORE INTO blocks (household, blocked, since) VALUES (?1, ?2, ?3)",
            hid,
            oid,
            at
        )
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }

    pub async fn unblock(&mut self, household: &Id, other: &Id) -> Result<(), Fail> {
        let (hid, oid) = (household.as_str(), other.as_str());
        let r = sqlx::query!(
            "DELETE FROM blocks WHERE household = ?1 AND blocked = ?2",
            hid,
            oid
        )
        .execute(&mut *self.tx)
        .await?;
        if r.rows_affected() == 1 {
            Ok(())
        } else {
            Err("unknown_block".into())
        }
    }

    /// The households `household` blocked, and since when.
    pub async fn blocks_of(&mut self, household: &Id) -> Result<Vec<(Id, Unix)>, Fail> {
        let hid = household.as_str();
        Ok(sqlx::query!(
            "SELECT blocked, since FROM blocks WHERE household = ?1 ORDER BY since, blocked",
            hid
        )
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .map(|r| (Id(r.blocked), unix(r.since)))
        .collect())
    }

    /// What each side offered on a relation: (household, rabbit).
    pub async fn offers(&mut self, relation: &Id) -> Result<Vec<(Id, String)>, Fail> {
        let rid = relation.as_str();
        Ok(sqlx::query!(
            "SELECT household, mac FROM offers WHERE relation = ?1 ORDER BY household",
            rid
        )
        .fetch_all(&mut *self.tx)
        .await?
        .into_iter()
        .map(|r| (Id(r.household), r.mac))
        .collect())
    }

    /// `household` offers one of its rabbits on an accepted relation
    /// (`None` withdraws its offer, and the pair it made). When both sides
    /// have offered one, they are paired; returns the pair then.
    pub async fn offer(
        &mut self,
        relation: &Id,
        household: &Id,
        mac: Option<&str>,
        by: &Id,
    ) -> Result<Option<Partner>, Fail> {
        let r = self
            .relation(relation)
            .await?
            .filter(|r| r.accepter.is_some())
            .filter(|r| &r.proposer == household || r.accepter.as_ref() == Some(household))
            .ok_or("unknown_relation")?;
        let (rid, hid) = (r.id.as_str(), household.as_str());
        // the side's earlier offer, and the pair it made, give way
        let before = sqlx::query_scalar!(
            "SELECT mac FROM offers WHERE relation = ?1 AND household = ?2",
            rid,
            hid
        )
        .fetch_optional(&mut *self.tx)
        .await?;
        if let Some(old) = &before {
            if Some(old.as_str()) == mac {
                return self.partner_of(old).await;
            }
            sqlx::query!(
                "DELETE FROM partners WHERE (mac = ?1 OR partner = ?1) AND relation = ?2",
                old,
                rid
            )
            .execute(&mut *self.tx)
            .await?;
            sqlx::query!(
                "DELETE FROM offers WHERE relation = ?1 AND household = ?2",
                rid,
                hid
            )
            .execute(&mut *self.tx)
            .await?;
        }
        let Some(mac) = mac else {
            return Ok(None);
        };
        match self.ownership(mac).await? {
            Some(o) if &o.household == household => {}
            _ => return Err("unknown_rabbit".into()),
        }
        if self.busy(mac).await? {
            return Err("rabbit_paired".into());
        }
        sqlx::query!(
            "INSERT INTO offers (relation, household, mac) VALUES (?1, ?2, ?3)",
            rid,
            hid,
            mac
        )
        .execute(&mut *self.tx)
        .await?;
        let theirs = self
            .offers(&r.id)
            .await?
            .into_iter()
            .find(|(h, _)| h != household)
            .map(|(_, m)| m);
        match theirs {
            Some(other) => {
                self.insert_pair(mac, &other, Some(&r.id), Some(by)).await?;
                self.partner_of(mac).await
            }
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_typed_back_as_they_are_read() {
        let code = relation_code();
        assert_eq!(code.len(), 14);
        assert_eq!(code.matches('-').count(), 2);
        let typed = code.to_lowercase().replace('-', " ");
        assert_eq!(code_digest(&typed), code_digest(&code));
        assert_eq!(normalize_relation_code("o1l-i"), "0111");
        assert_ne!(code_digest(&relation_code()), code_digest(&code));
    }
}
