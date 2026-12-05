//! What clapier serves a rabbit, signed as lapin 0.2 checks it (nabgcc's
//! docs/lapin-natives.md): the trailer `seq ‖ r ‖ s ‖ mark` verified with
//! the public key alone over the exact bytes served; the seq kept for a
//! body, raised for a new one and for a rollback; an older loader still
//! finding its bytecode.

use std::net::SocketAddr;
use std::sync::Arc;

use clapier::AppState;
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
async fn images_are_signed_as_served_and_as_announced() {
    let dir = tempfile::tempdir().unwrap();
    let overlay = dir.path().to_path_buf();
    let fw = overlay.join("common/vl/fw");
    std::fs::create_dir_all(&fw).unwrap();
    let mut image = vec![0u8; 0x2000];
    for i in 0..5 {
        image[4 * i..4 * i + 4].copy_from_slice(&[0x18, 0xF0, 0x9F, 0xE5]);
    }
    image[100] = 42;
    std::fs::write(fw.join("nab.bin"), &image).unwrap();
    let app = AppState::new(None, Some(overlay), None, None).await;
    let addr = serve(app.clone()).await;
    let key = program_key(&app);

    let (_, served) = get(addr, "/vl/fw/nab.bin").await;
    assert_eq!(served.len(), image.len() + 72);
    assert_eq!(&served[..image.len()], image.as_slice());
    let seq = lapin_checks(&key, &served, b"LFWR").expect("an image's signature");
    assert_eq!(
        lapin_checks(&key, &served, b"LPRG"),
        None,
        "not a program's"
    );
    // what the fw verb announces is what is fetched
    let (_, again) = get(addr, "/vl/fw/nab.bin").await;
    assert_eq!(again, served);
    let args = clapier::firmware::verb_args("nab.bin", &again);
    assert_eq!(
        args,
        format!(
            "/vl/fw/nab.bin {} {:08x}",
            image.len() + 72,
            clapier::firmware::adler32(&served)
        )
    );
    assert!(seq >= 1);
}

#[tokio::test]
async fn one_sequence_for_programs_and_images_kept_in_the_database() {
    let dir = tempfile::tempdir().unwrap();
    let app = AppState::new(None, Some(dir.path().to_path_buf()), None, None).await;
    let key = program_key(&app);
    let p = clapier::signing::signed(&app, clapier::keys::PROGRAM, b"program", Some(MAC))
        .await
        .unwrap();
    let i = clapier::signing::signed(&app, clapier::keys::FIRMWARE, b"image", Some(MAC))
        .await
        .unwrap();
    let sp = lapin_checks(&key, &p, b"LPRG").unwrap();
    let si = lapin_checks(&key, &i, b"LFWR").unwrap();
    assert!(si > sp, "programs and images share the sequence");
    // the rabbit took the image's seq: the same program is signed above it
    let p2 = clapier::signing::signed(&app, clapier::keys::PROGRAM, b"program", Some(MAC))
        .await
        .unwrap();
    assert!(lapin_checks(&key, &p2, b"LPRG").unwrap() > si);
    // another rabbit gets that same signature: no new seq for it
    let p3 = clapier::signing::signed(
        &app,
        clapier::keys::PROGRAM,
        b"program",
        Some("0019db000001"),
    )
    .await
    .unwrap();
    assert_eq!(p3, p2);
    // a body handed already signed is signed from what precedes the trailer
    let p4 = clapier::signing::signed(&app, clapier::keys::PROGRAM, &p2, Some(MAC))
        .await
        .unwrap();
    assert_eq!(p4, p2);
}
