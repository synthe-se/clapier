//! What clapier writes down about the rabbits, held to docs/privacy.md:
//! the ticket a rabbit's key gives it opens its household's files, so it
//! is never logged nor shown; the log keeps a request's path, not the
//! MAC its query names.

mod common;

use std::sync::{Arc, Mutex};

use common::{burrow, give, household, send, set_up};

const GAREN: &str = "0019db000001";

/// Whatever the log is given, kept.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Log {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Log {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

#[tokio::test]
async fn a_ticket_is_never_logged_nor_shown() {
    let log = Log::default();
    let writer = log.clone();
    // the test's runtime runs on this thread, the server's tasks with it
    let _log = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::DEBUG)
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish(),
    );
    let b = burrow(|_| {}).await;
    let lea = set_up(&b, "Léa").await;
    give(&b, GAREN, &household(&b, &lea).await).await;
    let key = b.app.store.rabbit_key(GAREN).expect("a key");
    let ticket = clapier_line::Key::from_hex(&key.secret)
        .expect("a key")
        .ticket();
    let fetched = send(
        b.addr,
        "GET",
        &format!("/vl/sound/x.mp3?m={GAREN}&t={ticket}"),
        &[],
        b"",
    )
    .await;
    assert_eq!(fetched.status, 404);
    // the log has the request, by its path, without its query
    let logged = log.text();
    let line = logged
        .lines()
        .find(|l| l.contains("GET /vl/sound/x.mp3"))
        .unwrap_or_else(|| panic!("the request is logged: {logged}"));
    assert!(!logged.contains(&ticket), "{logged}");
    assert!(!line.contains(GAREN), "{line}");
    // the journal shows it to its household, its MAC but not its ticket
    let status = lea.get(&b, "/api/status").await.json();
    let uris: Vec<&str> = status["journal"]
        .as_array()
        .expect("a journal")
        .iter()
        .filter_map(|h| h["uri"].as_str())
        .collect();
    assert_eq!(uris, [format!("/vl/sound/x.mp3?m={GAREN}")], "{status}");
}
