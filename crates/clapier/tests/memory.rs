//! What one signed-in person can make clapier hold in memory, bounded:
//! uploads are read four at a time (a fifth waits), one per household
//! (whoever sends slowly holds one turn, never all), each 4 MiB at most; an export is
//! sent as it is written, a chunk at a time, whatever the households'
//! files weigh. (A binary of its own: the uploads' turns are the
//! process's, and a test that takes them all must be alone.)

mod common;

use std::io::Write;
use std::time::Duration;

use common::{Person, burrow, household, invited, send, set_up};

const SOUND_MAX: usize = 4 * 1024 * 1024;

/// An upload that sends its head and three bytes, then nothing: it holds
/// its turn while its connection stays open.
fn stalled(addr: std::net::SocketAddr, p: &Person, path: &str) -> std::net::TcpStream {
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    write!(
        s,
        "PUT {path} HTTP/1.1\r\nhost: {addr}\r\ncookie: clapier={}\r\nx-clapier-csrf: {}\r\n\
         content-type: application/octet-stream\r\ncontent-length: 1000000\r\n\r\nID3",
        p.cookie.as_deref().unwrap(),
        p.csrf.as_deref().unwrap()
    )
    .unwrap();
    s
}

fn sound(len: usize) -> Vec<u8> {
    let mut s = b"ID3".to_vec();
    s.resize(len, 0);
    s
}

/// An upload sent whole, in the background: to see whether it waits.
fn upload(
    b: &common::Burrow,
    p: &Person,
    path: String,
    len: usize,
) -> tokio::task::JoinHandle<common::Answer> {
    let (addr, p) = (b.addr, p.clone());
    tokio::spawn(async move {
        let h = [
            ("cookie", format!("clapier={}", p.cookie.unwrap())),
            ("x-clapier-csrf", p.csrf.unwrap()),
            ("content-type", "application/octet-stream".into()),
        ];
        send(addr, "PUT", &path, &h, &sound(len)).await
    })
}

async fn done(t: tokio::task::JoinHandle<common::Answer>) -> common::Answer {
    tokio::time::timeout(Duration::from_secs(5), t)
        .await
        .expect("its turn came")
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn uploads_are_read_four_at_a_time_one_per_household_four_mib_at_most() {
    let b = burrow(|_| {}).await;
    let lea = set_up(&b, "Léa").await;
    let mut people = vec![lea.clone()];
    for login in ["Tom", "Zoé", "Max", "Ana"] {
        people.push(invited(&b, &lea, login).await);
    }
    let mut paths = Vec::new();
    for p in &people {
        let h = household(&b, p).await;
        paths.push(move |name: &str| format!("/api/sound/{name}?household={h}"));
    }
    let wait = || tokio::time::sleep(Duration::from_millis(500));
    // Léa sends slowly: her next upload waits, Tom's does not
    let lea_slow = stalled(b.addr, &lea, &paths[0]("slow.mp3"));
    wait().await;
    let lea_next = upload(&b, &lea, paths[0]("next.mp3"), 100);
    let a = done(upload(&b, &people[1], paths[1]("quick.mp3"), 100)).await;
    assert_eq!(a.status, 200, "{}", a.text());
    assert!(!lea_next.is_finished(), "a household reads one at a time");
    // four households send slowly: the four turns are taken, a fifth waits
    let mut slow: Vec<_> = (1..4)
        .map(|i| stalled(b.addr, &people[i], &paths[i]("slow.mp3")))
        .collect();
    wait().await;
    let ana = upload(&b, &people[4], paths[4]("ana.mp3"), 100);
    wait().await;
    assert!(!ana.is_finished(), "four at a time");
    // one gives up: its turn goes to the fifth; Léa's next still waits
    drop(slow.remove(0));
    assert_eq!(done(ana).await.status, 200);
    assert!(!lea_next.is_finished());
    drop(lea_slow);
    assert_eq!(done(lea_next).await.status, 200);
    // a sound of 4 MiB is kept, one byte more is not read further
    let ana = &people[4];
    let a = ana.put(&b, &paths[4]("full.mp3"), &sound(SOUND_MAX)).await;
    assert_eq!(a.status, 200, "{}", a.text());
    let a = ana
        .put(&b, &paths[4]("over.mp3"), &sound(SOUND_MAX + 1))
        .await;
    assert_eq!((a.status, a.code().as_str()), (422, "sound_size"));
    drop(slow);
}

/// The entries of a ustar archive: name and bytes.
fn untar(mut tar: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    while tar.len() >= 512 && tar[..512].iter().any(|&b| b != 0) {
        let name = String::from_utf8_lossy(&tar[..100])
            .trim_end_matches('\0')
            .to_string();
        let size = std::str::from_utf8(&tar[124..135]).unwrap();
        let size = usize::from_str_radix(size, 8).unwrap();
        out.push((name, tar[512..512 + size].to_vec()));
        tar = &tar[512 + size.div_ceil(512) * 512..];
    }
    assert_eq!(tar, &[0u8; 1024][..], "two empty blocks end it");
    out
}

#[tokio::test]
async fn an_export_is_sent_as_it_is_written() {
    let b = burrow(|_| {}).await;
    let lea = set_up(&b, "Léa").await;
    let h = household(&b, &lea).await;
    let dir = b.overlay().join("households").join(&h).join("vl/sound");
    std::fs::create_dir_all(&dir).unwrap();
    // around the chunk a file is read by: none, one, one and a byte, more
    let chunk = clapier::leave::CHUNK;
    let sizes = [0, chunk, chunk + 1, 2 * chunk + 100];
    for (i, len) in sizes.iter().enumerate() {
        let bytes: Vec<u8> = (0..*len).map(|n| (n * 7 + i) as u8).collect();
        std::fs::write(dir.join(format!("s{i}.mp3")), bytes).unwrap();
    }
    let a = send(
        b.addr,
        "GET",
        "/api/account/export",
        &[("cookie", format!("clapier={}", lea.cookie.clone().unwrap()))],
        b"",
    )
    .await;
    assert_eq!(a.status, 200);
    // no length announced: the archive is not made whole before it leaves
    assert!(
        !a.head.to_ascii_lowercase().contains("content-length"),
        "{}",
        a.head
    );
    let entries = untar(&a.body);
    for (i, len) in sizes.iter().enumerate() {
        let name = format!("clapier-export/households/{h}/sounds/s{i}.mp3");
        let (_, bytes) = entries
            .iter()
            .find(|(n, _)| *n == name)
            .unwrap_or_else(|| panic!("{name} in the archive"));
        let want: Vec<u8> = (0..*len).map(|n| (n * 7 + i) as u8).collect();
        assert_eq!(bytes, &want, "{name}");
    }
    assert!(
        entries
            .iter()
            .any(|(n, _)| n == "clapier-export/account.json")
    );
}
