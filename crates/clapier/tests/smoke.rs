//! The rabbit's protocol, played against a real socket: HTTP/1.0, query
//! string on bc.jsp, and reading until the server closes the connection.

use std::io::{Read, Write};
use std::net::SocketAddr;

use clapier::AppState;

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
    let app = AppState::new(root, overlay, None, garenne);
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

/// A boot fetch carrying `m=` must land the rabbit in the fleet table.
#[tokio::test]
async fn fleet_remembers_the_boot_fetch() {
    let dir = tempfile::tempdir().expect("tempdir");
    let vl = dir.path().join("vl");
    std::fs::create_dir(&vl).expect("mkdir vl");
    std::fs::write(vl.join("bc.jsp"), b"BC").expect("write bc.jsp");

    let addr = spawn_server(dir.path().to_path_buf()).await;
    tokio::task::spawn_blocking(move || {
        raw_request(
            addr,
            b"GET /vl/bc.jsp?v=0.0.0.13&m=00:19:db:9c:28:15&h=4 HTTP/1.0\r\n\r\n",
        )
    })
    .await
    .expect("join");
    let status =
        tokio::task::spawn_blocking(move || raw_request(addr, b"GET /api/status HTTP/1.0\r\n\r\n"))
            .await
            .expect("join");

    let json = String::from_utf8_lossy(&status);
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

    let body = r#"{"ip":"192.168.1.99","cmd":"reboot"}"#;
    let request = format!(
        "POST /api/ctl HTTP/1.0\r\ncontent-type: application/json\r\n\
content-length: {}\r\n\r\n{body}",
        body.len()
    );
    let refused = tokio::task::spawn_blocking(move || raw_request(addr, request.as_bytes()))
        .await
        .expect("join");
    let text = String::from_utf8_lossy(&refused);
    assert!(text.starts_with("HTTP/1.0 404"), "response: {text}");
    assert!(
        text.contains(r#"{"code":"unknown_rabbit"}"#),
        "response: {text}"
    );
}

/// A rabbit named from the web app keeps its name in its burrow, and
/// the status says it.
#[tokio::test]
async fn a_rabbit_keeps_its_name() {
    let dir = tempfile::tempdir().expect("tempdir");
    let overlay = dir.path().join("overlay");
    std::fs::create_dir(&overlay).expect("mkdir overlay");
    let addr = spawn_server_with_overlay(None, Some(overlay.clone())).await;
    tokio::task::spawn_blocking(move || {
        raw_request(addr, b"GET /vl/bc.jsp?m=00:19:db:9c:28:15 HTTP/1.0\r\n\r\n")
    })
    .await
    .expect("join");

    let body = r#"{"mac":"0019db9c2815","name":" Garen "}"#;
    let request = format!(
        "POST /api/name HTTP/1.0\r\ncontent-type: application/json\r\n\
content-length: {}\r\n\r\n{body}",
        body.len()
    );
    let named = tokio::task::spawn_blocking(move || raw_request(addr, request.as_bytes()))
        .await
        .expect("join");
    assert!(
        named.starts_with(b"HTTP/1.0 204"),
        "{}",
        String::from_utf8_lossy(&named)
    );
    assert_eq!(
        std::fs::read_to_string(overlay.join("rabbits/0019db9c2815/name")).expect("name"),
        "Garen\n"
    );

    let status =
        tokio::task::spawn_blocking(move || raw_request(addr, b"GET /api/status HTTP/1.0\r\n\r\n"))
            .await
            .expect("join");
    let json = String::from_utf8_lossy(&status);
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

#[tokio::test]
async fn adoption_installs_garenne_on_first_boot_fetch() {
    let dir = tempfile::tempdir().expect("tempdir");
    let overlay = dir.path().join("overlay");
    std::fs::create_dir(&overlay).expect("mkdir overlay");
    let bin = dir.path().join("garenne.bin");
    let bytecode: Vec<u8> = (0..=255u8).cycle().take(2048).collect();
    std::fs::write(&bin, &bytecode).expect("write garenne.bin");

    let addr = spawn_server_full(None, Some(overlay.clone()), Some(bin)).await;
    let response = tokio::task::spawn_blocking(move || {
        raw_request(
            addr,
            b"GET /vl/bc.jsp?sn=0013&v=13&m=00:11:22:aa:bb:cc HTTP/1.0\r\n\r\n",
        )
    })
    .await
    .expect("join");

    let header_end = response
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("header end")
        + 4;
    assert!(
        response.starts_with(b"HTTP/1.0 200"),
        "adoption should serve the bytecode"
    );
    assert_eq!(
        &response[header_end..],
        &bytecode[..],
        "served bytes differ"
    );

    // The burrow is materialized: the next fetch is a plain overlay hit,
    // and the file can be inspected or overridden by a deploy.
    let installed = overlay.join("rabbits/001122aabbcc/vl/bc.jsp");
    assert_eq!(
        std::fs::read(&installed).expect("installed bc.jsp"),
        bytecode
    );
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

fn body_of(response: &[u8]) -> &[u8] {
    let end = response
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("end of headers");
    &response[end + 4..]
}

/// The "Wake a rabbit" page has its own address, may reach a rabbit in
/// setup mode and nothing else, and carries lapin and the address the
/// rabbit will find this clapier at.
#[tokio::test]
async fn the_wake_page_carries_lapin_and_the_address() {
    let dir = tempfile::tempdir().expect("tempdir");
    let overlay = dir.path().join("overlay");
    std::fs::create_dir(&overlay).expect("mkdir overlay");
    let addr = spawn_server_with_overlay(None, Some(overlay.clone())).await;
    let get = move |request: &'static str| {
        tokio::task::spawn_blocking(move || raw_request(addr, request.as_bytes()))
    };

    let page = get("GET /wake HTTP/1.0\r\n\r\n").await.expect("join");
    let text = String::from_utf8_lossy(&page).to_ascii_lowercase();
    assert!(text.starts_with("http/1.0 200"), "{text}");
    assert!(text.contains("<!doctype html>"), "{text}");
    let csp = text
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

    // no lapin yet: said, and the address the browser used is the one
    let wake = get("GET /api/wake HTTP/1.0\r\nhost: 192.168.1.10:8080\r\n\r\n")
        .await
        .expect("join");
    let json = String::from_utf8_lossy(body_of(&wake)).into_owned();
    assert!(json.contains(r#""lapin":null"#), "{json}");
    assert!(
        json.contains(r#""server":"192.168.1.10:8080/vl""#),
        "{json}"
    );
    assert!(json.contains(r#""server_from":"host""#), "{json}");
    assert!(json.contains(r#""overlay":true"#), "{json}");
    assert!(json.contains(r#""adoption":false"#), "{json}");
    let none = get("GET /api/wake/lapin.sim HTTP/1.0\r\n\r\n")
        .await
        .expect("join");
    assert!(none.starts_with(b"HTTP/1.0 404"));
    assert!(String::from_utf8_lossy(&none).contains(r#"{"code":"no_lapin"}"#));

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

    let wake = get("GET /api/wake HTTP/1.0\r\nhost: 192.168.1.10\r\n\r\n")
        .await
        .expect("join");
    let json = String::from_utf8_lossy(body_of(&wake)).into_owned();
    assert!(
        json.contains(&format!(
            r#""lapin":{{"name":"lapin-0.1.bin","version":"0.1","bytes":{}}}"#,
            bin.len()
        )),
        "{json}"
    );
    assert!(json.contains(r#""server":"192.168.1.10/vl""#), "{json}");
    let sim = get("GET /api/wake/lapin.sim HTTP/1.0\r\n\r\n")
        .await
        .expect("join");
    let head = String::from_utf8_lossy(&sim[..200]).to_ascii_lowercase();
    assert!(head.starts_with("http/1.0 200"), "{head}");
    assert!(head.contains("filename=\"lapin-0.1.sim\""), "{head}");
    let body = body_of(&sim);
    assert!(body.starts_with(b"-violet-") && body.ends_with(b"-violet-"));
    assert_eq!(clapier::firmware::image(body), Ok(bin));
}

/// The address given with --advertise wins over anything guessed.
#[tokio::test]
async fn an_advertised_address_is_the_one_given() {
    let app = AppState::with_advertise(None, None, None, None, Some("10.0.0.2:8080/vl".into()));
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
    let wake = tokio::task::spawn_blocking(move || {
        raw_request(
            addr,
            b"GET /api/wake HTTP/1.0\r\nhost: clapier.local\r\n\r\n",
        )
    })
    .await
    .expect("join");
    let json = String::from_utf8_lossy(body_of(&wake)).into_owned();
    assert!(json.contains(r#""server":"10.0.0.2:8080/vl""#), "{json}");
    assert!(json.contains(r#""server_from":"flag""#), "{json}");
    assert!(json.contains(r#""overlay":false"#), "{json}");
}
