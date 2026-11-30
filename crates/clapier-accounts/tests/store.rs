//! The store: its rules (who sees which rabbit, a household keeps an
//! owner, links and codes serve once), its migrations from an empty file
//! and from each earlier version, a newer database refused, the JSON
//! state of before imported once, accounts never verified forgotten.

use clapier_accounts::store::{Db, MIGRATOR, OpenError, Store};
use clapier_accounts::{Id, Purpose, Role, SessionKind, audit::Entry, legacy, secret};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

async fn two_households(d: &mut Db) -> (Id, Id, Id, Id) {
    let lea = d.create_account("Léa").await.unwrap();
    let tom = d.create_account("Tom").await.unwrap();
    let h1 = d.create_household("Chez Léa", &lea).await.unwrap();
    let h2 = d.create_household("Chez Tom", &tom).await.unwrap();
    (lea, tom, h1, h2)
}

#[tokio::test]
async fn logins_are_unique_whatever_their_case() {
    let store = Store::memory().await;
    let mut d = store.write().await.unwrap();
    let first = d.create_account(" Léa ").await.unwrap();
    assert!(
        d.account(&first).await.unwrap().unwrap().admin,
        "the first account runs the clapier"
    );
    assert_eq!(
        d.create_account("LÉA").await.unwrap_err(),
        "login_taken".into()
    );
    let second = d.create_account("Tom").await.unwrap();
    assert!(!d.account(&second).await.unwrap().unwrap().admin);
    assert_eq!(d.by_login("tom").await.unwrap().unwrap().id, second);
}

#[tokio::test]
async fn a_rabbit_is_seen_by_its_household_only() {
    let store = Store::memory().await;
    let mut d = store.write().await.unwrap();
    let (lea, tom, h1, _) = two_households(&mut d).await;
    d.claim("0019db000001", &h1, Some(&lea)).await.unwrap();
    assert!(d.rabbit_for(&lea, "0019db000001").await.unwrap().is_some());
    assert!(d.rabbit_for(&tom, "0019db000001").await.unwrap().is_none());
    assert!(d.rabbits_of(&tom).await.unwrap().is_empty());
    assert_eq!(
        d.claim("0019db000001", &h1, Some(&lea)).await.unwrap_err(),
        "claim_taken".into()
    );
    let (token, _) = d.invite(Some(&h1), &lea).await.unwrap();
    d.accept(&token, &tom, "Tom").await.unwrap();
    assert!(d.rabbit_for(&tom, "0019db000001").await.unwrap().is_some());
    assert!(
        d.invitation(&token).await.unwrap().is_none(),
        "an invitation is used once"
    );
}

#[tokio::test]
async fn a_rabbit_let_go_loses_its_key() {
    let store = Store::memory().await;
    let mut d = store.write().await.unwrap();
    let (lea, _, h1, h2) = two_households(&mut d).await;
    let key = d.claim("0019db000001", &h1, Some(&lea)).await.unwrap().key;
    assert_eq!(key.secret.len(), 64);
    assert_eq!(
        d.rabbit_by_key(&key.id).await.unwrap().unwrap().mac,
        "0019db000001"
    );
    d.release("0019db000001").await.unwrap();
    assert!(d.rabbit_key("0019db000001").await.unwrap().is_none());
    let again = d.claim("0019db000001", &h2, None).await.unwrap().key;
    assert_ne!(again.secret, key.secret, "a new owner, a new key");
}

#[tokio::test]
async fn a_household_keeps_an_owner() {
    let store = Store::memory().await;
    let mut d = store.write().await.unwrap();
    let (lea, tom, h1, _) = two_households(&mut d).await;
    let (token, _) = d.invite(Some(&h1), &lea).await.unwrap();
    d.accept(&token, &tom, "Tom").await.unwrap();
    assert_eq!(
        d.set_role(&h1, &lea, Role::Member).await.unwrap_err(),
        "last_owner".into()
    );
    assert_eq!(d.leave(&h1, &lea).await.unwrap_err(), "last_owner".into());
    assert_eq!(
        d.delete_account(&lea).await.unwrap_err(),
        "household_has_members".into()
    );
    d.set_role(&h1, &tom, Role::Owner).await.unwrap();
    d.leave(&h1, &lea).await.unwrap();
    assert_eq!(d.role(&tom, &h1).await.unwrap(), Some(Role::Owner));
}

#[tokio::test]
async fn deleting_an_account_takes_what_only_it_held() {
    let store = Store::memory().await;
    let mut d = store.write().await.unwrap();
    let (lea, tom, h1, h2) = two_households(&mut d).await;
    d.claim("0019db000001", &h1, Some(&lea)).await.unwrap();
    d.claim("0019db000002", &h2, Some(&tom)).await.unwrap();
    d.open_session(&lea, SessionKind::Full, None, None)
        .await
        .unwrap();
    d.issue_token(&lea, Purpose::Recover).await.unwrap();
    d.audit(&Entry::new("signin.ok").account(&lea).ip("192.0.2.1"))
        .await
        .unwrap();
    let removed = d.delete_account(&lea).await.unwrap();
    assert_eq!(removed.households, vec![h1]);
    assert_eq!(removed.rabbits, vec!["0019db000001".to_string()]);
    assert!(d.account(&lea).await.unwrap().is_none());
    assert_eq!(d.live_sessions(&lea).await.unwrap(), 0);
    assert!(
        d.ownership("0019db000002").await.unwrap().is_some(),
        "Tom's rabbit stays his"
    );
    let trail = d.audit_entries(None).await.unwrap();
    assert_eq!(
        (trail[0].account.clone(), trail[0].ip.clone()),
        (None, None),
        "the line stays, not who"
    );
}

#[tokio::test]
async fn a_change_refused_leaves_nothing() {
    let store = Store::memory().await;
    {
        let mut d = store.write().await.unwrap();
        d.create_account("Léa").await.unwrap();
        d.commit().await.unwrap();
    }
    {
        let mut d = store.write().await.unwrap();
        d.create_account("Tom").await.unwrap();
        assert!(d.create_account("léa").await.is_err());
        // dropped without commit: Tom goes with the refusal
    }
    let mut d = store.read().await.unwrap();
    assert!(d.by_login("Tom").await.unwrap().is_none());
}

#[tokio::test]
async fn sessions_links_and_codes() {
    let store = Store::memory().await;
    let mut d = store.write().await.unwrap();
    let (lea, _, _, _) = two_households(&mut d).await;
    let (token, s) = d
        .open_session(&lea, SessionKind::Full, None, None)
        .await
        .unwrap();
    assert_eq!(d.session(&token).await.unwrap().unwrap().account, lea);
    assert!(d.session("not a token").await.unwrap().is_none());
    let (other, _) = d
        .open_session(&lea, SessionKind::Full, None, None)
        .await
        .unwrap();
    d.close_sessions(&lea, Some(&s.id)).await.unwrap();
    assert!(d.session(&token).await.unwrap().is_some());
    assert!(d.session(&other).await.unwrap().is_none());

    let first = d.issue_token(&lea, Purpose::Recover).await.unwrap();
    let second = d.issue_token(&lea, Purpose::Recover).await.unwrap();
    assert!(
        d.take_token(&first).await.unwrap().is_none(),
        "the newest link only"
    );
    assert_eq!(d.take_token(&second).await.unwrap().unwrap().account, lea);
    assert!(d.take_token(&second).await.unwrap().is_none(), "used once");

    let (shown, kept) = secret::recovery_codes();
    d.set_recovery(&lea, &kept).await.unwrap();
    assert!(d.take_recovery_code(&lea, &shown[0]).await.unwrap());
    assert!(
        !d.take_recovery_code(&lea, &shown[0]).await.unwrap(),
        "a code serves once"
    );
    assert!(
        d.take_recovery_code(&lea, &shown[1].to_uppercase())
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn a_verified_address_opens_one_account() {
    let store = Store::memory().await;
    let mut d = store.write().await.unwrap();
    let (lea, tom, _, _) = two_households(&mut d).await;
    d.set_email(&lea, Some("lea@example.org")).await.unwrap();
    assert!(
        d.by_email("lea@example.org").await.unwrap().is_none(),
        "not before it is verified"
    );
    d.verify_email(&lea, "lea@example.org").await.unwrap();
    assert_eq!(
        d.by_email("LEA@example.org").await.unwrap().unwrap().id,
        lea
    );
    d.set_email(&tom, Some("Lea@Example.org")).await.unwrap();
    assert_eq!(
        d.verify_email(&tom, "Lea@Example.org").await.unwrap_err(),
        "email_taken".into()
    );
}

#[tokio::test]
async fn an_address_never_verified_is_forgotten_after_two_days() {
    let store = Store::memory().await;
    let mut d = store.write().await.unwrap();
    let admin = d.create_account("Admin").await.unwrap();
    let late = d.create_account("Late").await.unwrap();
    let fresh = d.create_account("Fresh").await.unwrap();
    let good = d.create_account("Good").await.unwrap();
    for id in [&admin, &late, &fresh, &good] {
        d.set_email(id, Some(&format!("{id}@example.org")))
            .await
            .unwrap();
    }
    d.verify_email(&good, &format!("{good}@example.org"))
        .await
        .unwrap();
    d.create_household("Late", &late).await.unwrap();
    d.commit().await.unwrap();
    // three days ago
    let old = clapier_accounts::now() as i64 - 3 * 24 * 3600;
    for id in [&admin, &late, &good] {
        let id = id.to_string();
        let mut d = store.write().await.unwrap();
        d.backdate(&id, old).await;
        d.commit().await.unwrap();
    }
    let mut d = store.write().await.unwrap();
    let removed = d.purge_unverified().await.unwrap();
    assert_eq!(removed.households.len(), 1, "its household went with it");
    assert!(d.account(&late).await.unwrap().is_none());
    assert!(
        d.account(&fresh).await.unwrap().is_some(),
        "two days to verify"
    );
    assert!(d.account(&good).await.unwrap().is_some());
    assert!(
        d.account(&admin).await.unwrap().is_some(),
        "the first account is never purged"
    );
}

/// A pool on a file, without the store's migrations.
async fn raw(path: &std::path::Path) -> sqlx::SqlitePool {
    SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true),
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn from_an_empty_file_and_from_each_earlier_version() {
    let versions: Vec<i64> = MIGRATOR.iter().map(|m| m.version).collect();
    assert_eq!(versions, [1, 2], "a new migration gets its test here");
    // from nothing at all
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).await.unwrap();
    {
        let mut d = store.write().await.unwrap();
        d.create_account("Léa").await.unwrap();
        d.audit(&Entry::new("account.setup")).await.unwrap();
        d.commit().await.unwrap();
    }
    store.close().await;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(dir.path()), 0o700);
        assert_eq!(mode(&dir.path().join("clapier.db")), 0o600);
    }
    // from version 1: the accounts, without the audit table
    let dir = tempfile::tempdir().unwrap();
    let pool = raw(&dir.path().join("clapier.db")).await;
    MIGRATOR.run_to(1, &pool).await.unwrap();
    sqlx::query("INSERT INTO accounts (id, login, login_key, created, handle) VALUES ('0123456789abcdef', 'Léa', 'léa', 1, 'h')")
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        sqlx::query("SELECT 1 FROM audit")
            .execute(&pool)
            .await
            .is_err()
    );
    pool.close().await;
    let store = Store::open(dir.path()).await.unwrap();
    let mut d = store.write().await.unwrap();
    assert_eq!(
        d.by_login("léa").await.unwrap().unwrap().login,
        "Léa",
        "kept across the migration"
    );
    d.audit(&Entry::new("after")).await.unwrap();
    assert_eq!(
        d.audit_entries(None).await.unwrap().len(),
        1,
        "the audit table is there"
    );
}

#[tokio::test]
async fn a_newer_database_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    Store::open(dir.path()).await.unwrap().close().await;
    let pool = raw(&dir.path().join("clapier.db")).await;
    sqlx::query(
        "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time) VALUES (99, 'from the future', 1, x'00', 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool.close().await;
    match Store::open(dir.path()).await {
        Err(e @ OpenError::Migrate(_)) => assert!(e.to_string().contains("newer clapier"), "{e}"),
        Err(e) => panic!("refused for another reason: {e}"),
        Ok(_) => panic!("a newer database was opened"),
    }
}

#[tokio::test]
async fn a_damaged_database_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("clapier.db"),
        b"this is not a database, but long enough to look like a file",
    )
    .unwrap();
    assert!(Store::open(dir.path()).await.is_err());
}

#[tokio::test]
async fn the_json_state_of_before_is_imported_once() {
    // a state as the JSON store wrote it, with one of each thing
    let d0 = Store::memory().await;
    let mut d = d0.write().await.unwrap();
    let (lea, tom, h1, _) = two_households(&mut d).await;
    d.claim("0019db000001", &h1, Some(&lea)).await.unwrap();
    let lea_a = d.account(&lea).await.unwrap().unwrap();
    let tom_a = d.account(&tom).await.unwrap().unwrap();
    let h1_h = d.household(&h1).await.unwrap().unwrap();
    let rabbit = d.ownership("0019db000001").await.unwrap().unwrap();
    drop(d);
    let (codes, kept) = secret::recovery_codes();
    let (session, session_hash) = secret::token();
    let mut lea_a = lea_a;
    lea_a.recovery = kept;
    lea_a.password = Some("$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaA".into());
    let json = serde_json::json!({
        "version": 1,
        "accounts": [lea_a, tom_a],
        "households": [h1_h],
        "rabbits": [rabbit],
        "sessions": [{ "id": Id::new(), "hash": session_hash, "account": lea, "kind": "full",
                       "created": clapier_accounts::now(), "seen": clapier_accounts::now() }],
    });
    let data = legacy::Data::read(json.to_string().as_bytes()).unwrap();
    assert_eq!(data.accounts.len(), 2);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("clapier.json"), json.to_string()).unwrap();
    std::fs::write(
        dir.path().join("audit.jsonl"),
        format!(
            "{}\n",
            serde_json::to_string(&Entry::new("account.setup").account(&lea)).unwrap()
        ),
    )
    .unwrap();

    let store = Store::open(dir.path()).await.unwrap();
    {
        let mut d = store.read().await.unwrap();
        let a = d.by_login("léa").await.unwrap().unwrap();
        assert_eq!(a.id, lea);
        assert!(a.password.is_some());
        assert_eq!(
            d.rabbit_for(&lea, "0019db000001")
                .await
                .unwrap()
                .unwrap()
                .key
                .secret,
            rabbit.key.secret,
            "the rabbit's key comes along"
        );
        assert_eq!(
            d.session(&session).await.unwrap().unwrap().account,
            lea,
            "still signed in"
        );
        assert_eq!(d.audit_entries(Some(&lea)).await.unwrap().len(), 1);
    }
    {
        let mut d = store.write().await.unwrap();
        assert!(
            d.take_recovery_code(&lea, &codes[0]).await.unwrap(),
            "the codes still work"
        );
    }
    assert!(!dir.path().join("clapier.json").exists());
    assert!(
        dir.path().join("clapier.json.imported").exists(),
        "kept aside, not deleted"
    );
    assert!(dir.path().join("audit.jsonl.imported").exists());
    store.close().await;
    // opened again: nothing imported twice
    let store = Store::open(dir.path()).await.unwrap();
    let mut d = store.read().await.unwrap();
    assert_eq!(d.audit_entries(None).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_backup_is_a_database_that_opens() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).await.unwrap();
    let mut d = store.write().await.unwrap();
    d.create_account("Léa").await.unwrap();
    d.commit().await.unwrap();
    let copy = tempfile::tempdir().unwrap();
    store.backup(&copy.path().join("clapier.db")).await.unwrap();
    let restored = Store::open(copy.path()).await.unwrap();
    let mut d = restored.read().await.unwrap();
    assert!(d.by_login("Léa").await.unwrap().is_some());
}
