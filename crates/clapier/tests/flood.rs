//! B2: anyone, signed in or not, may ask for a bytecode in any MAC's
//! name. Each new MAC used to leave a folder on the disk and an entry in
//! a register scanned whole at every request: twenty thousand of them
//! took the disk's inodes and made every request, quadratically, slower.

mod common;

use std::time::{Duration, Instant};

use common::{burrow, set_up};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const OWNED: &str = "0019db9c2815";

/// `n` boot fetches in as many new MACs' names, 32 at a time.
async fn flood(addr: std::net::SocketAddr, n: u32, xff: Option<&'static str>) {
    let workers: Vec<_> = (0..32u32)
        .map(|w| {
            tokio::spawn(async move {
                let xff = xff
                    .map(|ip| format!("x-forwarded-for: {ip}\r\n"))
                    .unwrap_or_default();
                for i in (w..n).step_by(32) {
                    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
                    let req =
                        format!("GET /vl/bc.jsp?v=0.0.0.13&m=00aa{i:08x} HTTP/1.0\r\n{xff}\r\n");
                    s.write_all(req.as_bytes()).await.unwrap();
                    let mut buf = Vec::new();
                    let _ = s.read_to_end(&mut buf).await;
                }
            })
        })
        .collect();
    for w in workers {
        w.await.unwrap();
    }
}

fn garenne(dir: &std::path::Path) -> std::path::PathBuf {
    let bin = dir.join("garenne.bin");
    std::fs::write(&bin, b"brain").unwrap();
    bin
}

fn folders(b: &common::Burrow) -> usize {
    std::fs::read_dir(b.overlay().join("rabbits"))
        .map(|d| d.count())
        .unwrap_or(0)
}

#[tokio::test]
async fn at_home_a_flood_of_macs_is_bounded() {
    let tmp = tempfile::tempdir().unwrap();
    let bin = garenne(tmp.path());
    let b = burrow(|c| c.garenne = Some(bin)).await;
    let lea = set_up(&b, "Léa").await;
    common::give(&b, OWNED, &common::household(&b, &lea).await).await;
    common::rabbit_calls(&b, OWNED).await;
    flood(b.addr, 20_000, None).await;
    assert_eq!(folders(&b), 0, "no folder for anyone's MAC");
    assert!(
        b.app.fleet.len() <= clapier_fleet::CAP,
        "{} entries",
        b.app.fleet.len()
    );
    assert!(b.app.fleet.get(OWNED).is_some(), "an owned rabbit stays");
    let t = Instant::now();
    let s = lea.get(&b, "/api/status").await;
    assert_eq!(s.status, 200);
    assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
    assert_eq!(s.json()["rabbits"][0]["mac"], OWNED);
}

#[tokio::test]
async fn hosted_a_flood_of_macs_leaves_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let bin = garenne(tmp.path());
    let b = burrow(|c| {
        c.hosted = true;
        c.garenne = Some(bin);
    })
    .await;
    flood(b.addr, 20_000, Some("203.0.113.9")).await;
    assert_eq!(folders(&b), 0, "no folder for anyone's MAC");
    assert_eq!(
        b.app.fleet.len(),
        0,
        "nobody's MACs, asked by plain fetches, are not kept hosted"
    );
}
