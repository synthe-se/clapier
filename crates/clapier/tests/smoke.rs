//! The rabbit's protocol, played against a real socket: HTTP/1.0, query
//! string on bc.jsp, and reading until the server closes the connection.

use std::io::{Read, Write};
use std::net::SocketAddr;

use clapier::AppState;

mod common;

async fn spawn_server(root: std::path::PathBuf) -> SocketAddr {
    spawn_server_with_overlay(Some(root), None).await
}

async fn spawn_server_with_overlay(
    root: Option<std::path::PathBuf>,
    overlay: Option<std::path::PathBuf>,
) -> SocketAddr {
    spawn_server_full(root, overlay, None).await
}

async fn spawn_server_full(
    root: Option<std::path::PathBuf>,
    overlay: Option<std::path::PathBuf>,
    garenne: Option<std::path::PathBuf>,
) -> SocketAddr {
    let app = AppState::new(root, overlay, None, garenne).await;
    let router = clapier::router(app);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .expect("serve");
    });
    addr
}

fn raw_request(addr: SocketAddr, request: &[u8]) -> Vec<u8> {
    let mut sock = std::net::TcpStream::connect(addr).expect("connect");
    sock.write_all(request).expect("send");
    let mut buf = Vec::new();
    // Only returns once the server closes the connection - which is the
    // point: the rabbit reads exactly like this.
    sock.read_to_end(&mut buf).expect("read");
    buf
}

#[tokio::test]
async fn rabbit_fetches_bytecode_over_http10() {
    let dir = tempfile::tempdir().expect("tempdir");
    let vl = dir.path().join("vl");
    std::fs::create_dir(&vl).expect("mkdir vl");
    let bytecode: Vec<u8> = (0..=255u8).cycle().take(4096).collect();
    std::fs::write(vl.join("bc.jsp"), &bytecode).expect("write bc.jsp");

    let addr = spawn_server(dir.path().to_path_buf()).await;
    let response = tokio::task::spawn_blocking(move || {
        raw_request(addr, b"GET /vl/bc.jsp?sn=0013&v=13 HTTP/1.0\r\n\r\n")
    })
    .await
    .expect("join");

    let header_end = response
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("end of headers")
        + 4;
    let head = String::from_utf8_lossy(&response[..header_end]).to_ascii_lowercase();
    assert!(
        head.starts_with("http/1.0 200") || head.starts_with("http/1.1 200"),
        "unexpected status: {head}"
    );
    assert!(head.contains("connection: close"), "headers: {head}");
    assert!(
        head.contains(&format!("content-length: {}", bytecode.len())),
        "headers: {head}"
    );
    assert_eq!(
        &response[header_end..],
        &bytecode[..],
        "bytecode must arrive intact"
    );
}

/// The tribe overlay: a request carrying the boot's `m` param gets its
/// rabbit's file, an unknown or absent identity gets the common overlay,
/// a file absent from the overlay falls back to the base tree, and a
/// hostile `m` is ignored rather than reaching the filesystem.
#[tokio::test]
async fn overlay_routes_the_tribe() {
    let dir = tempfile::tempdir().expect("tempdir");
    let base = dir.path().join("base");
    let overlay = dir.path().join("overlay");
    for sub in [
        "base/vl",
        "overlay/common/vl",
        "overlay/rabbits/0019db9c2815/vl",
    ] {
        std::fs::create_dir_all(dir.path().join(sub)).expect("mkdir");
    }
    std::fs::write(base.join("vl/bc.jsp"), b"BASE").expect("write");
    std::fs::write(base.join("vl/crontab.forth"), b"FORTH").expect("write");
    std::fs::write(overlay.join("common/vl/bc.jsp"), b"COMMON").expect("write");
    std::fs::write(overlay.join("rabbits/0019db9c2815/vl/bc.jsp"), b"CANARY").expect("write");
    // a canary is pinned (what deploy-garenne.sh --rabbit writes)
    std::fs::write(overlay.join("rabbits/0019db9c2815/garenne.pin"), b"pinned").expect("write");

    let addr = spawn_server_with_overlay(Some(base), Some(overlay)).await;
    let cases: &[(&'static [u8], &'static [u8])] = &[
        // The canary rabbit, exactly as the boot asks (double slash included).
        (
            b"GET /vl//bc.jsp?v=0.0.0.13&m=00:19:db:9c:28:15&h=4 HTTP/1.0\r\n\r\n",
            b"CANARY",
        ),
        // Another rabbit: no dedicated tree, gets the common overlay.
        (
            b"GET /vl/bc.jsp?m=aa:bb:cc:dd:ee:ff HTTP/1.0\r\n\r\n",
            b"COMMON",
        ),
        // No identity at all: common overlay still wins over base.
        (b"GET /vl/bc.jsp HTTP/1.0\r\n\r\n", b"COMMON"),
        // Not in the overlay: base tree serves it.
        (
            b"GET /vl/crontab.forth?m=00:19:db:9c:28:15 HTTP/1.0\r\n\r\n",
            b"FORTH",
        ),
        // Hostile identity: ignored, treated as absent.
        (b"GET /vl/bc.jsp?m=../../etc HTTP/1.0\r\n\r\n", b"COMMON"),
    ];
    for (request, expected) in cases {
        let response = tokio::task::spawn_blocking(move || raw_request(addr, request))
            .await
            .expect("join");
        let header_end = response
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("end of headers")
            + 4;
        assert_eq!(
            &response[header_end..],
            *expected,
            "request: {}",
            String::from_utf8_lossy(request)
        );
    }
}

/// A boot fetch carrying `m=` must land the rabbit in the fleet table
/// (and, before the first account, become that account's).
#[tokio::test]
async fn fleet_remembers_the_boot_fetch() {
    let b = common::burrow(|_| {}).await;
    common::send(
        b.addr,
        "GET",
        "/vl/bc.jsp?v=0.0.0.13&m=00:19:db:9c:28:15&h=4",
        &[],
        b"",
    )
    .await;
    let lea = common::set_up(&b, "Léa").await;
    let json = lea.get(&b, "/api/status").await.text();
    assert!(json.contains("\"mac\":\"0019db9c2815\""), "status: {json}");
    assert!(json.contains("\"boot_s\":0"), "status: {json}");
}

/// Overlay with no base tree at all: the overlay serves, everything
/// else is a plain 404. This is the burrow's normal shape once the
/// legacy content tree retires.
#[tokio::test]
async fn overlay_alone_serves_and_404s_the_rest() {
    let dir = tempfile::tempdir().expect("tempdir");
    let overlay = dir.path().join("overlay");
    std::fs::create_dir_all(overlay.join("common/vl")).expect("mkdir");
    std::fs::write(overlay.join("common/vl/bc.jsp"), b"COMMON").expect("write");

    let addr = spawn_server_with_overlay(None, Some(overlay)).await;
    let response = tokio::task::spawn_blocking(move || {
        raw_request(
            addr,
            b"GET /vl//bc.jsp?m=00:19:db:9c:28:15 HTTP/1.0\r\n\r\n",
        )
    })
    .await
    .expect("join");
    let header_end = response
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("end of headers")
        + 4;
    assert_eq!(&response[header_end..], b"COMMON");

    let missing = tokio::task::spawn_blocking(move || {
        raw_request(addr, b"GET /vl/nothing.forth HTTP/1.0\r\n\r\n")
    })
    .await
    .expect("join");
    let head = String::from_utf8_lossy(&missing).to_ascii_lowercase();
    assert!(head.contains(" 404 "), "response: {head}");
}

/// The web app's shell answers at every address it lives at, under its
/// security policy, and the control endpoint refuses an IP the fleet
/// never heard of with a code the app can word.
#[tokio::test]
async fn the_web_app_stands_and_the_pilot_guards() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir(dir.path().join("vl")).expect("mkdir vl");

    let addr = spawn_server(dir.path().to_path_buf()).await;
    let page = tokio::task::spawn_blocking(move || raw_request(addr, b"GET / HTTP/1.0\r\n\r\n"))
        .await
        .expect("join");
    let text = String::from_utf8_lossy(&page).to_ascii_lowercase();
    assert!(text.starts_with("http/1.0 200"), "{text}");
    assert!(text.contains("content-security-policy:"), "{text}");
    assert!(text.contains("<!doctype html>"), "{text}");
    for path in [
        "/_clapier",
        "/_clapier/",
        "/_clapier/pilot",
        "/_clapier/api/status",
    ] {
        let request = format!("GET {path} HTTP/1.0\r\n\r\n");
        let moved = tokio::task::spawn_blocking(move || raw_request(addr, request.as_bytes()))
            .await
            .expect("join");
        let text = String::from_utf8_lossy(&moved).to_ascii_lowercase();
        assert!(text.starts_with("http/1.0 308"), "{path}: {text}");
        assert!(text.contains("location: /\r\n"), "{path}: {text}");
    }

    let missing = tokio::task::spawn_blocking(move || {
        raw_request(addr, b"GET /assets/nothing.js HTTP/1.0\r\n\r\n")
    })
    .await
    .expect("join");
    assert!(missing.starts_with(b"HTTP/1.0 404"));

    let body = r#"{"mac":"0019db9c2815","cmd":"reboot"}"#;
    let request = format!(
        "POST /api/ctl HTTP/1.0\r\ncontent-type: application/json\r\n\
content-length: {}\r\n\r\n{body}",
        body.len()
    );
    let refused = tokio::task::spawn_blocking(move || raw_request(addr, request.as_bytes()))
        .await
        .expect("join");
    let text = String::from_utf8_lossy(&refused);
    assert!(text.starts_with("HTTP/1.0 401"), "response: {text}");
    assert!(
        text.contains(r#"{"code":"signed_out"}"#),
        "response: {text}"
    );
}

/// A rabbit named from the web app keeps its name in its burrow, and
/// the status says it.
#[tokio::test]
async fn a_rabbit_keeps_its_name() {
    let b = common::burrow(|_| {}).await;
    common::rabbit_calls(&b, "00:19:db:9c:28:15").await;
    let lea = common::set_up(&b, "Léa").await;
    let named = lea
        .call(
            &b,
            "POST",
            "/api/name",
            serde_json::json!({ "mac": "0019db9c2815", "name": " Garen " }),
        )
        .await;
    assert_eq!(named.status, 204, "{}", named.text());
    assert_eq!(
        std::fs::read_to_string(b.overlay().join("rabbits/0019db9c2815/name")).expect("name"),
        "Garen\n"
    );
    let json = lea.get(&b, "/api/status").await.text();
    assert!(json.contains(r#""name":"Garen""#), "status: {json}");
}

#[tokio::test]
async fn missing_file_gives_404() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir(dir.path().join("vl")).expect("mkdir vl");

    let addr = spawn_server(dir.path().to_path_buf()).await;
    let response = tokio::task::spawn_blocking(move || {
        raw_request(addr, b"GET /vl/missing.jsp HTTP/1.0\r\n\r\n")
    })
    .await
    .expect("join");

    let head = String::from_utf8_lossy(&response).to_ascii_lowercase();
    assert!(head.contains(" 404 "), "response: {head}");
}

fn brain_of(addr: SocketAddr, mac: &str) -> Vec<u8> {
    let request = format!("GET /vl//bc.jsp?v=0.0.0.13&m={mac}&h=4 HTTP/1.0\r\n\r\n");
    let response = raw_request(addr, request.as_bytes());
    assert!(
        response.starts_with(b"HTTP/1.0 200"),
        "{}",
        String::from_utf8_lossy(&response)
    );
    let end = response.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
    response[end..].to_vec()
}

#[tokio::test]
async fn adoption_installs_garenne_on_first_boot_fetch() {
    let dir = tempfile::tempdir().expect("tempdir");
    let overlay = dir.path().join("overlay");
    std::fs::create_dir(&overlay).expect("mkdir overlay");
    let bin = dir.path().join("garenne.bin");
    let bytecode: Vec<u8> = (0..=255u8).cycle().take(2048).collect();
    std::fs::write(&bin, &bytecode).expect("write garenne.bin");

    let addr = spawn_server_full(None, Some(overlay.clone()), Some(bin)).await;
    let got = tokio::task::spawn_blocking(move || brain_of(addr, "00:11:22:aa:bb:cc"))
        .await
        .expect("join");
    assert_eq!(got, bytecode, "the new rabbit gets clapier's garenne");
    // nothing is made on the disk for it: anyone may ask in any MAC's
    // name; its folder appears when its household first keeps something
    // there (its name, its sounds), and its brain is never copied, so
    // that the next garenne reaches it without anyone deploying
    assert!(!overlay.join("rabbits/001122aabbcc").exists());
}

/// A new garenne reaches every rabbit that is not pinned at its next
/// start, an adopted copy from an older clapier included; a pinned
/// rabbit keeps its build; putting the old garenne back rolls back; and
/// nothing a household keeps is ever served as a rabbit's brain.
#[tokio::test]
async fn a_new_garenne_reaches_rabbits_that_are_not_pinned() {
    let dir = tempfile::tempdir().expect("tempdir");
    let overlay = dir.path().join("overlay");
    let bin = dir.path().join("garenne.bin");
    std::fs::write(&bin, b"amber v1").unwrap();
    // an adoption copy older clapiers left, with nothing beside it
    std::fs::create_dir_all(overlay.join("rabbits/0019db000001/vl")).unwrap();
    std::fs::write(
        overlay.join("rabbits/0019db000001/vl/bc.jsp"),
        b"amber v0 adopted",
    )
    .unwrap();
    // a canary, pinned
    std::fs::create_dir_all(overlay.join("rabbits/0019db000002/vl")).unwrap();
    std::fs::write(
        overlay.join("rabbits/0019db000002/vl/bc.jsp"),
        b"amber canary",
    )
    .unwrap();
    std::fs::write(overlay.join("rabbits/0019db000002/garenne.pin"), b"pinned").unwrap();
    // a household's folder holding a bc.jsp (no route writes one; if a
    // file got there anyway, it is never served as code)
    std::fs::create_dir_all(overlay.join("households/h1/vl")).unwrap();
    std::fs::write(overlay.join("households/h1/vl/bc.jsp"), b"amber household").unwrap();

    let addr = spawn_server_full(None, Some(overlay.clone()), Some(bin.clone())).await;
    let get = |mac: &'static str| tokio::task::spawn_blocking(move || brain_of(addr, mac));
    assert_eq!(
        get("0019db000001").await.unwrap(),
        b"amber v1",
        "the old copy is passed over"
    );
    assert_eq!(
        get("0019db000002").await.unwrap(),
        b"amber canary",
        "the pin holds"
    );
    assert_eq!(get("0019db000003").await.unwrap(), b"amber v1");

    // a new clapier, a new garenne: the next start takes it
    std::fs::write(&bin, b"amber v2").unwrap();
    assert_eq!(get("0019db000001").await.unwrap(), b"amber v2");
    assert_eq!(get("0019db000002").await.unwrap(), b"amber canary");
    // rolled back: the previous garenne.bin put back
    std::fs::write(&bin, b"amber v1").unwrap();
    assert_eq!(get("0019db000003").await.unwrap(), b"amber v1");
    // unpinned: the canary follows clapier again
    std::fs::remove_file(overlay.join("rabbits/0019db000002/garenne.pin")).unwrap();
    assert_eq!(get("0019db000002").await.unwrap(), b"amber v1");
}

#[tokio::test]
async fn adoption_stays_off_without_garenne_or_mac() {
    let dir = tempfile::tempdir().expect("tempdir");
    let overlay = dir.path().join("overlay");
    std::fs::create_dir(&overlay).expect("mkdir overlay");
    let bin = dir.path().join("garenne.bin");
    std::fs::write(&bin, b"brain").expect("write garenne.bin");

    // No garenne configured: a boot fetch stays a 404.
    let addr = spawn_server_with_overlay(None, Some(overlay.clone())).await;
    let response = tokio::task::spawn_blocking(move || {
        raw_request(
            addr,
            b"GET /vl/bc.jsp?sn=0013&v=13&m=00:11:22:aa:bb:cc HTTP/1.0\r\n\r\n",
        )
    })
    .await
    .expect("join");
    assert!(response.starts_with(b"HTTP/1.0 404"));

    // Garenne configured but no MAC in the query: nothing to adopt.
    let addr = spawn_server_full(None, Some(overlay.clone()), Some(bin)).await;
    let response = tokio::task::spawn_blocking(move || {
        raw_request(addr, b"GET /vl/bc.jsp?sn=0013 HTTP/1.0\r\n\r\n")
    })
    .await
    .expect("join");
    assert!(response.starts_with(b"HTTP/1.0 404"));
    assert!(!overlay.join("rabbits").exists(), "no burrow should appear");
}

/// The "Wake a rabbit" page has its own address, may reach a rabbit in
/// setup mode and nothing else, and carries lapin and the address the
/// rabbit will find this clapier at - to someone signed in.
#[tokio::test]
async fn the_wake_page_carries_lapin_and_the_address() {
    let b = common::burrow(|_| {}).await;
    let overlay = b.overlay();
    let page = common::send(b.addr, "GET", "/wake", &[], b"").await;
    assert_eq!(page.status, 200);
    assert!(page.text().to_ascii_lowercase().contains("<!doctype html>"));
    let head = page.head.to_ascii_lowercase();
    let csp = head
        .lines()
        .find_map(|l| l.strip_prefix("content-security-policy: "))
        .expect("a policy");
    assert!(
        csp.contains("connect-src 'self' http://192.168.0.1;"),
        "{csp}"
    );
    assert!(
        csp.contains("form-action 'self' http://192.168.0.1;"),
        "{csp}"
    );
    // that address and nothing broader
    assert_eq!(csp.matches("http").count(), 2, "{csp}");

    // signed out, nothing
    assert_eq!(
        common::send(b.addr, "GET", "/api/wake", &[], b"")
            .await
            .status,
        401
    );
    let lea = common::set_up(&b, "Léa").await;
    let with_host = |host: &str| {
        vec![
            ("cookie", format!("clapier={}", lea.cookie.clone().unwrap())),
            ("host", host.to_string()),
        ]
    };
    // no lapin yet: said, and the address the browser used is the one
    let json = common::send(
        b.addr,
        "GET",
        "/api/wake",
        &with_host("192.168.1.10:8080"),
        b"",
    )
    .await
    .text();
    assert!(json.contains(r#""lapin":null"#), "{json}");
    assert!(
        json.contains(r#""server":"192.168.1.10:8080/vl""#),
        "{json}"
    );
    assert!(json.contains(r#""server_from":"host""#), "{json}");
    assert!(json.contains(r#""overlay":true"#), "{json}");
    assert!(json.contains(r#""adoption":false"#), "{json}");
    let none = lea.get(&b, "/api/wake/lapin.sim").await;
    assert_eq!(none.status, 404);
    assert_eq!(none.code(), "no_lapin");

    // a lapin among the images: named, and handed over as a .sim
    let mut bin = vec![0u8; clapier::firmware::LAPIN_CORE_LEN + 0x2000];
    for i in 0..5 {
        bin[4 * i..4 * i + 4].copy_from_slice(&[0x18, 0xF0, 0x9F, 0xE5]);
    }
    let core = clapier::firmware::LAPIN_CORE_LEN;
    bin[core..core + 4].copy_from_slice(b"LAPA");
    bin[core + 64..core + 72].copy_from_slice(b"lapin0.1");
    let fw = overlay.join("common/vl/fw");
    std::fs::create_dir_all(&fw).expect("mkdir fw");
    std::fs::write(fw.join("lapin-0.1.bin"), &bin).expect("write lapin");
    // a newer "lapin" a member keeps in a household of hers: never offered
    // (anyone in a household could have another's wake flow write their
    // file into a new rabbit, and hand it the home Wi-Fi), never signed
    let mut theirs = bin.clone();
    theirs[core + 64..core + 72].copy_from_slice(b"lapin0.9");
    let household = {
        let mut d = b.app.store.write().await.unwrap();
        let acc = d.by_login("Léa").await.unwrap().unwrap();
        let h = d
            .create_household("Les lapins de Léa", &acc.id)
            .await
            .unwrap();
        d.commit().await.unwrap();
        h
    };
    let hdir = overlay
        .join("households")
        .join(household.as_str())
        .join("vl/fw");
    std::fs::create_dir_all(&hdir).expect("mkdir household fw");
    std::fs::write(hdir.join("lapin-0.9.bin"), &theirs).expect("write theirs");

    let json = common::send(b.addr, "GET", "/api/wake", &with_host("192.168.1.10"), b"")
        .await
        .text();
    assert!(
        json.contains(&format!(
            r#""lapin":{{"name":"lapin-0.1.bin","version":"0.1","bytes":{}}}"#,
            bin.len()
        )),
        "{json}"
    );
    assert!(json.contains(r#""server":"192.168.1.10/vl""#), "{json}");
    let sim = lea.get(&b, "/api/wake/lapin.sim").await;
    assert_eq!(sim.status, 200);
    assert!(
        sim.head
            .to_ascii_lowercase()
            .contains("filename=\"lapin-0.1.sim\"")
    );
    assert!(sim.body.starts_with(b"-violet-") && sim.body.ends_with(b"-violet-"));
    // signed, as every image clapier hands: the image, then its trailer
    let signed = clapier::firmware::image(&sim.body).expect("a firmware");
    assert_eq!(signed.len(), bin.len() + clapier::keys::TRAILER);
    assert_eq!(&signed[..bin.len()], bin.as_slice());
    let key = clapier_line::auth::unhex(&clapier::line::trust(&b.app).bytecode_key).unwrap();
    assert!(clapier::keys::verify(&key, &signed, clapier::keys::FIRMWARE).is_some());
}

/// The address given with --advertise wins over anything guessed.
#[tokio::test]
async fn an_advertised_address_is_the_one_given() {
    let b = common::burrow(|c| {
        c.overlay = None;
        c.advertise = Some("10.0.0.2:8080/vl".into());
    })
    .await;
    let lea = common::set_up(&b, "Léa").await;
    let h = [
        ("cookie", format!("clapier={}", lea.cookie.clone().unwrap())),
        ("host", "clapier.local".to_string()),
    ];
    let json = common::send(b.addr, "GET", "/api/wake", &h, b"")
        .await
        .text();
    assert!(json.contains(r#""server":"10.0.0.2:8080/vl""#), "{json}");
    assert!(json.contains(r#""server_from":"flag""#), "{json}");
    assert!(json.contains(r#""overlay":false"#), "{json}");
}
