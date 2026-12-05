//! What clapier serves a rabbit, signed as lapin 0.2 checks it (nabgcc's
//! docs/lapin-natives.md): the trailer `seq ‖ r ‖ s ‖ mark` verified with
//! the public key alone over the exact bytes served; the same bytes at
//! every start; a new build, a new image or a rollback signing the whole
//! set again higher; an older loader still finding its bytecode; only the
//! operator's artifacts signed, and no request writing anything.

use std::net::SocketAddr;
use std::sync::Arc;

use clapier::{AppState, Config};
use ring::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const MAC: &str = "0019db9c2815";

/// A bytecode as mtl_comp writes one: the globals' size (4: none), the
/// code's size and the code, the number of functions and their offsets.
fn bytecode(code: &[u8]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&4u32.to_le_bytes());
    b.extend_from_slice(&(code.len() as u32).to_le_bytes());
    b.extend_from_slice(code);
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b
}

/// `bc.jsp` as the compiler leaves it: amber, the length, the bytecode, Mind.
fn container(bc: &[u8]) -> Vec<u8> {
    [
        &b"amber"[..],
        format!("{:08x}", bc.len()).as_bytes(),
        bc,
        b"Mind",
    ]
    .concat()
}

/// The boot's `getbytecode` (boot.0.0.0.13.mtl): what it hands `bytecode`.
fn boot_takes(file: &[u8]) -> &[u8] {
    assert_eq!(&file[..5], b"amber");
    let len = usize::from_str_radix(std::str::from_utf8(&file[5..13]).unwrap(), 16).unwrap();
    assert_eq!(&file[13 + len..13 + len + 4], b"Mind");
    &file[13..13 + len]
}

/// r3's `loaderSizeBC` (vloader.c), lapin's `loader::size`: how many
/// bytes the bytecode takes, from its own header; the rest is ignored.
fn loader_size(src: &[u8]) -> usize {
    let int = |o: usize| u32::from_le_bytes(src[o..o + 4].try_into().unwrap()) as usize;
    let short = |o: usize| u16::from_le_bytes(src[o..o + 2].try_into().unwrap()) as usize;
    let globals = int(0);
    let total = globals + 4 + int(globals);
    total + 2 + (short(total) << 2)
}

/// lapin 0.2's check of a program or image with the program key alone:
/// the seq, if the trailer verifies.
fn lapin_checks(public: &[u8], signed: &[u8], mark: &[u8; 4]) -> Option<u32> {
    let (body, t) = signed.split_at(signed.len() - 72);
    if &t[68..] != mark {
        return None;
    }
    let message = [body, &t[..4], mark].concat();
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, public)
        .verify(&message, &t[4..68])
        .ok()?;
    Some(u32::from_be_bytes(t[..4].try_into().unwrap()))
}

async fn serve(app: Arc<AppState>) -> SocketAddr {
    let router = clapier::router(app);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    addr
}

async fn get(addr: SocketAddr, path: &str) -> (String, Vec<u8>) {
    let mut sock = TcpStream::connect(addr).await.unwrap();
    sock.write_all(format!("GET {path} HTTP/1.0\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut out = Vec::new();
    sock.read_to_end(&mut out).await.unwrap();
    let at = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    (
        String::from_utf8_lossy(&out[..at]).to_string(),
        out[at + 4..].to_vec(),
    )
}

fn program_key(app: &AppState) -> Vec<u8> {
    clapier_line::auth::unhex(&clapier::line::trust(app).bytecode_key).unwrap()
}

/// A rabbit as lapin 0.2 keeps its keys: the highest seq it took.
struct Lapin {
    key: Vec<u8>,
    highest: u32,
    writes: u32,
}

impl Lapin {
    fn takes(&mut self, signed: &[u8], mark: &[u8; 4]) -> bool {
        let Some(seq) = lapin_checks(&self.key, signed, mark) else {
            return false;
        };
        if seq < self.highest {
            return false;
        }
        if seq > self.highest {
            self.highest = seq;
            self.writes += 1;
        }
        true
    }
}

fn image(tag: u8) -> Vec<u8> {
    let mut image = vec![0u8; 0x2000];
    for i in 0..5 {
        image[4 * i..4 * i + 4].copy_from_slice(&[0x18, 0xF0, 0x9F, 0xE5]);
    }
    image[100] = tag;
    image
}

#[tokio::test]
async fn the_bytecode_carries_its_trailer_inside_the_container() {
    let dir = tempfile::tempdir().unwrap();
    let release = dir.path().join("garenne.bin");
    let v1 = bytecode(b"garenne one");
    std::fs::write(&release, container(&v1)).unwrap();
    let app = AppState::new(
        None,
        Some(dir.path().to_path_buf()),
        None,
        Some(release.clone()),
    )
    .await;
    let addr = serve(app.clone()).await;
    let key = program_key(&app);
    let path = format!("/vl/bc.jsp?m={MAC}");

    let (head, file) = get(addr, &path).await;
    assert!(
        !head.to_lowercase().contains("x-garenne-signature"),
        "no header: the rabbit never reads it"
    );
    let inside = boot_takes(&file);
    assert_eq!(
        inside.len(),
        v1.len() + 72,
        "the container's length covers the trailer"
    );
    let seq1 = lapin_checks(&key, inside, b"LPRG").expect("verifies with the public key alone");
    assert_eq!(
        lapin_checks(&key, inside, b"LFWR"),
        None,
        "not an image's signature"
    );
    // r3 and lapin 0.1: the loader takes the bytecode's own length
    assert_eq!(loader_size(inside), v1.len());
    assert_eq!(&inside[..loader_size(inside)], v1.as_slice());

    // served again: the very same bytes, so the rabbit writes nothing
    let (_, again) = get(addr, &path).await;
    assert_eq!(again, file, "same body, same seq, same signature");

    // a new garenne: a higher seq
    let v2 = bytecode(b"garenne two");
    std::fs::write(&release, container(&v2)).unwrap();
    let (_, file2) = get(addr, &path).await;
    let seq2 = lapin_checks(&key, boot_takes(&file2), b"LPRG").unwrap();
    assert!(seq2 > seq1);

    // rolled back to the first: signed again, above what the rabbit took
    std::fs::write(&release, container(&v1)).unwrap();
    let (_, back) = get(addr, &path).await;
    let inside = boot_takes(&back);
    let seq3 = lapin_checks(&key, inside, b"LPRG").unwrap();
    assert!(
        seq3 > seq2,
        "a rollback the rabbit would take: {seq3} > {seq2}"
    );
    assert_eq!(&inside[..loader_size(inside)], v1.as_slice());
    // and kept from then on
    let (_, back_again) = get(addr, &path).await;
    assert_eq!(back_again, back);
}

#[tokio::test]
async fn the_signed_set_moves_together() {
    let dir = tempfile::tempdir().unwrap();
    let overlay = dir.path().join("overlay");
    let fw = overlay.join("common/vl/fw");
    std::fs::create_dir_all(&fw).unwrap();
    let release = dir.path().join("garenne.bin");
    let v1 = bytecode(b"garenne");
    std::fs::write(&release, container(&v1)).unwrap();
    let app = AppState::new(None, Some(overlay.clone()), None, Some(release)).await;
    let addr = serve(app.clone()).await;
    let key = program_key(&app);
    let brain = format!("/vl/bc.jsp?m={MAC}");

    // garenne signed at N
    let (_, g1) = get(addr, &brain).await;
    let n = lapin_checks(&key, boot_takes(&g1), b"LPRG").unwrap();
    // the operator adds a lapin image: the whole set at N+1
    std::fs::write(fw.join("lapin-0.2.bin"), image(1)).unwrap();
    let (_, img) = get(addr, "/vl/fw/lapin-0.2.bin").await;
    let i = lapin_checks(&key, &img, b"LFWR").expect("the tribe's image, signed");
    assert!(i > n);
    let (_, g2) = get(addr, &brain).await;
    let g = lapin_checks(&key, boot_takes(&g2), b"LPRG").unwrap();
    assert!(g >= i, "garenne at {g}, as high as the image at {i}");
    assert_eq!(
        &boot_takes(&g2)[..v1.len()],
        v1.as_slice(),
        "the same garenne"
    );

    // a rabbit that keeps the highest seq takes both, in either order
    for order in [[0, 1], [1, 0]] {
        let mut rabbit = Lapin {
            key: key.clone(),
            highest: n,
            writes: 0,
        };
        for which in order {
            let ok = if which == 0 {
                rabbit.takes(boot_takes(&g2), b"LPRG")
            } else {
                rabbit.takes(&img, b"LFWR")
            };
            assert!(ok, "taken in the order {order:?}");
        }
        // and at every start after: garenne again, nothing written
        let writes = rabbit.writes;
        for _ in 0..3 {
            let (_, again) = get(addr, &brain).await;
            assert!(rabbit.takes(boot_takes(&again), b"LPRG"));
        }
        assert_eq!(
            rabbit.writes, writes,
            "no flash written at a start that changes nothing"
        );
    }
}

#[tokio::test]
async fn only_the_operators_images_are_signed() {
    let dir = tempfile::tempdir().unwrap();
    let overlay = dir.path().to_path_buf();
    // the tribe's image, there when clapier starts
    let tribe = overlay.join("common/vl/fw");
    std::fs::create_dir_all(&tribe).unwrap();
    std::fs::write(tribe.join("nab.bin"), image(9)).unwrap();
    let app = AppState::new(None, Some(overlay.clone()), None, None).await;
    // a rabbit of a household, which keeps an image of its own
    let household = {
        let mut d = app.store.write().await.unwrap();
        let lea = d.create_account("Léa").await.unwrap();
        let h = d.create_household("Chez Léa", &lea).await.unwrap();
        d.claim(MAC, &h, Some(&lea)).await.unwrap();
        d.commit().await.unwrap();
        h
    };
    let theirs = overlay
        .join("households")
        .join(household.as_str())
        .join("vl/fw");
    std::fs::create_dir_all(&theirs).unwrap();
    std::fs::write(theirs.join("mine.bin"), image(7)).unwrap();
    // the same name as one of the tribe's: the household's is what its rabbit gets
    std::fs::write(theirs.join("nab.bin"), image(8)).unwrap();
    let addr = serve(app.clone()).await;
    let key = program_key(&app);

    for (name, want) in [("mine.bin", image(7)), ("nab.bin", image(8))] {
        let (_, got) = get(addr, &format!("/vl/fw/{name}?m={MAC}")).await;
        assert_eq!(got, want, "{name}: the household's, as it is, never signed");
        assert_eq!(lapin_checks(&key, &got, b"LFWR"), None);
    }
    // the tribe's, to a rabbit of no household: signed
    let (_, got) = get(addr, "/vl/fw/nab.bin").await;
    assert_eq!(&got[..0x2000], image(9).as_slice());
    assert!(lapin_checks(&key, &got, b"LFWR").is_some());
    // and nothing of the household's ever entered the signed set
    let mut d = app.store.read().await.unwrap();
    let set = d
        .signed_set(&clapier::line::trust(&app).bytecode_key)
        .await
        .unwrap();
    assert_eq!(set.len(), 1, "the tribe's image alone: {set:?}");
    drop(d);
    let theirs_digest =
        clapier_line::auth::hex(ring::digest::digest(&ring::digest::SHA256, &image(7)).as_ref());
    assert!(set.iter().all(|(_, body)| *body != theirs_digest));
    // nor is it signed when asked for directly
    assert_eq!(
        clapier::signing::signed(&app, clapier::keys::FIRMWARE, &image(7))
            .await
            .unwrap(),
        None
    );
}

/// A few requests at once, as the pool's connections all open.
async fn futures_join(addr: SocketAddr) -> bool {
    let mut tasks = Vec::new();
    for i in 0..16u32 {
        tasks.push(tokio::spawn(async move {
            get(addr, &format!("/vl/bc.jsp?m=0019dc{i:06x}")).await
        }));
    }
    for t in tasks {
        t.await.unwrap();
    }
    true
}

#[tokio::test]
async fn a_thousand_new_rabbits_write_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let overlay = dir.path().join("overlay");
    let state = dir.path().join("state");
    let release = dir.path().join("garenne.bin");
    std::fs::write(&release, container(&bytecode(b"garenne"))).unwrap();
    let app = AppState::start(Config {
        overlay: Some(overlay),
        garenne: Some(release),
        state: Some(state.clone()),
        ..Config::default()
    })
    .await
    .unwrap();
    let addr = serve(app.clone()).await;
    let key = program_key(&app);
    let (_, first) = get(addr, "/vl/bc.jsp?m=0019db000000").await;
    let seq = lapin_checks(&key, boot_takes(&first), b"LPRG").unwrap();
    let written = |name: &str| {
        std::fs::metadata(state.join(name))
            .map(|m| m.len())
            .unwrap_or(0)
    };
    // the pool's connections opened (a new connection sets its pragmas,
    // which may touch the file once), and whatever starting wrote, settled
    let pool_warm = futures_join(addr).await;
    assert!(pool_warm);
    let mut before = (written("clapier.db"), written("clapier.db-wal"));
    for _ in 0..20 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let now = (written("clapier.db"), written("clapier.db-wal"));
        if now == before {
            break;
        }
        before = now;
    }
    for i in 1..=1000u32 {
        let (_, got) = get(addr, &format!("/vl/bc.jsp?m=0019db{i:06x}")).await;
        assert_eq!(got, first, "every rabbit, the same signed bytes");
    }
    assert_eq!(
        (written("clapier.db"), written("clapier.db-wal")),
        before,
        "no database write for a request"
    );
    assert_eq!(lapin_checks(&key, boot_takes(&first), b"LPRG"), Some(seq));
}
