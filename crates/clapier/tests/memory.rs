//! What one signed-in person can make clapier hold in memory, bounded:
//! uploads are read four at a time (a fifth waits), each 4 MiB at most; an export is
//! sent as it is written, a chunk at a time, whatever the households'
//! files weigh. (A binary of its own: the uploads' turns are the
//! process's, and a test that takes them all must be alone.)

mod common;

use std::io::Write;
use std::time::Duration;

use common::{Person, burrow, household, send, set_up};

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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn uploads_are_read_four_at_a_time_and_four_mib_at_most() {
    let b = burrow(|_| {}).await;
    let lea = set_up(&b, "Léa").await;
    let h = household(&b, &lea).await;
    let path = |name: &str| format!("/api/sound/{name}?household={h}");
    let mut held: Vec<_> = (0..4)
        .map(|i| stalled(b.addr, &lea, &path(&format!("slow{i}.mp3"))))
        .collect();
    // the four are read (slowly); a fifth waits for a turn, its bytes
    // unread
    tokio::time::sleep(Duration::from_millis(300)).await;
    let fifth = {
        let (b, lea, path) = (b.addr, lea.clone(), path("fifth.mp3"));
        tokio::spawn(async move {
            let mut h = vec![
                ("cookie", format!("clapier={}", lea.cookie.unwrap())),
                ("x-clapier-csrf", lea.csrf.unwrap()),
            ];
            h.push(("content-type", "application/octet-stream".into()));
            send(b, "PUT", &path, &h, &sound(100)).await
        })
    };
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!fifth.is_finished(), "the fifth waits");
    // one of the four gives up: its turn goes to the fifth
    drop(held.pop());
    let a = tokio::time::timeout(Duration::from_secs(5), fifth)
        .await
        .expect("the fifth had its turn")
        .unwrap();
    assert_eq!(a.status, 200, "{}", a.text());
    // a sound of 4 MiB is kept, one byte more is not read further
    let a = lea.put(&b, &path("full.mp3"), &sound(SOUND_MAX)).await;
    assert_eq!(a.status, 200, "{}", a.text());
    let a = lea.put(&b, &path("over.mp3"), &sound(SOUND_MAX + 1)).await;
    assert_eq!((a.status, a.code().as_str()), (422, "sound_size"));
    drop(held);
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
