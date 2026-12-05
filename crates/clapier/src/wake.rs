//! What the web app's "Wake a rabbit" page needs before the phone
//! leaves the home network: the newest lapin the burrow holds, to write
//! into the rabbit through its own update page, and the address the
//! rabbit will find this clapier at, to type into its setup page for
//! the person.
//!
//! The address must be a dotted IPv4: garenne has no DNS
//! (`garenne/net/conf.mtl`, `url_ip`), and the config sector keeps the
//! server in 40 characters (`ip[:port][/path]`).

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};

use crate::firmware;

/// A lapin image of the burrow, as the page names it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Lapin {
    /// Its file under `common/vl/fw/`.
    pub name: String,
    /// Its build, `0.1`; `None` for an image that does not say.
    pub version: Option<String>,
    /// The raw image's size (its `.sim` is twice that, and 24 bytes).
    pub bytes: usize,
}

/// The lapin image to offer: of the burrow's images, the lapin ones,
/// the newest version first (an unnamed build last), then the name.
pub fn newest_lapin(overlay: &Path) -> Option<(Lapin, Vec<u8>)> {
    newest_lapin_in(&[firmware::dir(overlay)])
}

/// The same, among the images of several folders (the tribe's, and the
/// households' of the person asking). One image is read at a time and
/// only the best so far kept: two in memory at most, however many the
/// folders hold (a household keeps up to 50 MB of them).
pub fn newest_lapin_in(dirs: &[PathBuf]) -> Option<(Lapin, Vec<u8>)> {
    let key = |l: &Lapin| l.version.as_deref().map(firmware::version_key);
    let mut best: Option<(Lapin, Vec<u8>)> = None;
    for entry in dirs
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flatten()
        .filter_map(Result::ok)
    {
        let name = entry.file_name().to_string_lossy().into_owned();
        if firmware::listed_name(&name).is_none()
            || entry
                .metadata()
                .map_or(true, |m| m.len() > firmware::MAX as u64)
        {
            continue;
        }
        let Ok(bin) = std::fs::read(entry.path()) else {
            continue;
        };
        if firmware::check(&bin).is_err() || !firmware::is_lapin(&bin) {
            continue;
        }
        let lapin = Lapin {
            version: firmware::lapin_version(&bin),
            bytes: bin.len(),
            name,
        };
        // the newest version (an unnamed build last), then the first name
        let wins = best.as_ref().is_none_or(|(b, _)| {
            key(&lapin)
                .cmp(&key(b))
                .then_with(|| b.name.cmp(&lapin.name))
                .is_gt()
        });
        if wins {
            best = Some((lapin, bin));
        }
    }
    best
}

/// Brings a lapin `.sim` (or raw image) given at start into the
/// burrow's images, under `lapin-VERSION.bin`, unless the very same
/// image is already there. Returns the name it is kept under.
pub fn import_lapin(overlay: &Path, file: &Path) -> anyhow::Result<String> {
    let upload = std::fs::read(file)?;
    let bin =
        firmware::image(&upload).map_err(|r| anyhow::anyhow!("not a firmware ({})", r.code()))?;
    if !firmware::is_lapin(&bin) {
        anyhow::bail!("a firmware, but not lapin");
    }
    let name = match firmware::lapin_version(&bin) {
        Some(version) => format!("lapin-{version}.bin"),
        None => firmware::file_name(&file.to_string_lossy())
            .map_err(|_| anyhow::anyhow!("no version inside and no usable file name"))?,
    };
    let dir = firmware::dir(overlay);
    let dest = dir.join(&name);
    if std::fs::read(&dest).is_ok_and(|kept| kept == bin) {
        return Ok(name);
    }
    std::fs::create_dir_all(&dir)?;
    let tmp: PathBuf = dir.join(format!(".{name}.tmp"));
    std::fs::write(&tmp, &bin)?;
    std::fs::rename(&tmp, &dest)?;
    Ok(name)
}

/// Where the server address the page gives the rabbit comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// `--advertise`: the person running clapier said so.
    Flag,
    /// The address the browser itself used to open the page.
    Host,
    /// This machine's own address on the way to the browser (or to the
    /// internet, when the browser runs on this very machine).
    Route,
}

/// The server field of a rabbit's config: `IP[:PORT]/vl`, the port
/// left out when it is HTTP's own.
pub fn server_field(ip: Ipv4Addr, port: u16) -> String {
    if port == 80 {
        format!("{ip}/vl")
    } else {
        format!("{ip}:{port}/vl")
    }
}

/// A host name a rabbit can resolve: DNS labels (letters, digits,
/// hyphens) of 1 to 63 bytes, 253 in all, not all digits (a broken
/// dotted quad), and not a `.local` name, which only multicast DNS
/// answers and the rabbit asks its router (garenne/net/dns.mtl).
pub fn host_name_ok(host: &str) -> bool {
    let label_ok = |l: &str| {
        (1..=63).contains(&l.len())
            && l.bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    };
    !host.is_empty()
        && host.len() <= 253
        && host.split('.').all(label_ok)
        && !host.bytes().all(|c| c.is_ascii_digit() || c == b'.')
        && !host.to_ascii_lowercase().ends_with(".local")
        && !host.eq_ignore_ascii_case("localhost")
}

/// The same server field for a host name.
fn server_field_named(host: &str, port: u16) -> String {
    if port == 80 {
        format!("{host}/vl")
    } else {
        format!("{host}:{port}/vl")
    }
}

/// An address the person gave clapier (`--advertise`): `IP[:PORT]` or
/// `NAME[:PORT]`, with or without the `/vl` that rabbits ask under.
/// Anything a rabbit could not use is refused at start, not discovered
/// at its first boot.
pub fn parse_advertise(raw: &str) -> Result<String, String> {
    let bare = raw.trim().trim_end_matches('/');
    let bare = bare.strip_suffix("/vl").unwrap_or(bare);
    let bare = bare.strip_prefix("http://").unwrap_or(bare);
    let (host, port) = match bare.split_once(':') {
        Some((host, port)) => (host, port.parse::<u16>().ok().filter(|p| *p != 0)),
        None => (bare, Some(80)),
    };
    let field = match (host.parse::<Ipv4Addr>(), port) {
        (Ok(ip), Some(port)) if !ip.is_unspecified() => Some(server_field(ip, port)),
        (Err(_), Some(port)) if host_name_ok(host) => Some(server_field_named(host, port)),
        _ => None,
    };
    match field {
        // the config sector keeps 40 characters
        Some(field) if field.len() <= 40 => Ok(field),
        _ => Err(format!(
            "--advertise {raw}: a rabbit needs a dotted IPv4 address or a name its router resolves (not .local), and a port, like 192.168.1.10:8080 or clapier.example.org, 40 characters at most with /vl"
        )),
    }
}

/// The browser's `Host` header as a dotted IPv4 and a port, when it is
/// one a rabbit can use: not loopback, not a name.
fn host_ip(host: &str) -> Option<(Ipv4Addr, u16)> {
    let (ip, port) = match host.rsplit_once(':') {
        Some((ip, port)) => (ip, port.parse().ok()?),
        None => (host, 80),
    };
    let ip: Ipv4Addr = ip.parse().ok()?;
    (!ip.is_loopback() && !ip.is_unspecified() && port != 0).then_some((ip, port))
}

/// The port the browser used: the `Host` header's, else HTTP's.
fn host_port(host: Option<&str>) -> u16 {
    host.and_then(|h| {
        // an IPv6 literal is bracketed; a name or an IPv4 is not
        let tail = h.rsplit_once(']').map_or(h, |(_, t)| t);
        tail.rsplit_once(':').and_then(|(_, p)| p.parse().ok())
    })
    .unwrap_or(80)
}

/// This machine's IPv4 address on the route to `toward`. A UDP socket
/// only asks the routing table when it connects: nothing is sent.
fn route_source(toward: Ipv4Addr) -> Option<Ipv4Addr> {
    let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    sock.connect((toward, 9)).ok()?;
    match sock.local_addr().ok()? {
        SocketAddr::V4(local) => {
            Some(*local.ip()).filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
        }
        SocketAddr::V6(_) => None,
    }
}

/// The address a rabbit should be given, and where it comes from; `None`
/// when clapier cannot know one (then the page says so and asks).
///
/// In order: what the person said (`--advertise`); the dotted address
/// the browser opened the page at (it reached clapier there, so will a
/// rabbit on the same network); else this machine's address on the way
/// to the browser, with the browser's port.
pub fn server_address(
    advertise: Option<&str>,
    host: Option<&str>,
    peer: IpAddr,
) -> Option<(String, Source)> {
    if let Some(field) = advertise {
        return Some((field.to_string(), Source::Flag));
    }
    if let Some((ip, port)) = host.and_then(host_ip) {
        return Some((server_field(ip, port), Source::Host));
    }
    let toward = match peer.to_canonical() {
        IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => ip,
        // the browser runs here: the way out names the LAN address
        _ => Ipv4Addr::new(1, 1, 1, 1),
    };
    let ip = route_source(toward)?;
    Some((server_field(ip, host_port(host)), Source::Route))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_field_leaves_http_port_out() {
        let ip = Ipv4Addr::new(192, 168, 1, 10);
        assert_eq!(server_field(ip, 80), "192.168.1.10/vl");
        assert_eq!(server_field(ip, 8080), "192.168.1.10:8080/vl");
        // the longest one still fits the config sector's 40 characters
        assert!(server_field(Ipv4Addr::new(255, 255, 255, 255), 65535).len() <= 40);
    }

    #[test]
    fn advertise_takes_what_a_rabbit_can_use() {
        assert_eq!(
            parse_advertise("192.168.1.10").as_deref(),
            Ok("192.168.1.10/vl")
        );
        assert_eq!(
            parse_advertise("http://192.168.1.10:8080/vl/").as_deref(),
            Ok("192.168.1.10:8080/vl")
        );
        assert_eq!(
            parse_advertise("192.168.1.10:80/vl").as_deref(),
            Ok("192.168.1.10/vl")
        );
        assert_eq!(
            parse_advertise("Clapier.example.org").as_deref(),
            Ok("Clapier.example.org/vl")
        );
        assert_eq!(
            parse_advertise("burrow.example.org:8080/vl").as_deref(),
            Ok("burrow.example.org:8080/vl")
        );
        for refused in [
            "clapier.local",
            "localhost",
            "300.1.2.3",
            "clap_er!.org",
            "a-name-so-long-that-it-cannot-fit-the-sector.example.org",
            "0.0.0.0",
            "192.168.1.10:0",
            "192.168.1.10:http",
            "::1",
            "",
        ] {
            assert!(parse_advertise(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn the_browsers_dotted_address_is_the_rabbits() {
        let peer: IpAddr = "192.168.1.42".parse().unwrap();
        assert_eq!(
            server_address(None, Some("192.168.1.10:8080"), peer),
            Some(("192.168.1.10:8080/vl".to_string(), Source::Host))
        );
        assert_eq!(
            server_address(None, Some("192.168.1.10"), peer),
            Some(("192.168.1.10/vl".to_string(), Source::Host))
        );
        assert_eq!(
            server_address(Some("10.0.0.2/vl"), Some("192.168.1.10"), peer),
            Some(("10.0.0.2/vl".to_string(), Source::Flag))
        );
    }

    #[test]
    fn a_name_or_loopback_is_not_an_address_for_a_rabbit() {
        assert_eq!(host_ip("clapier.local"), None);
        assert_eq!(host_ip("127.0.0.1:8080"), None);
        assert_eq!(host_ip("[::1]:8080"), None);
        assert_eq!(host_port(Some("clapier.local")), 80);
        assert_eq!(host_port(Some("localhost:8080")), 8080);
        assert_eq!(host_port(Some("[fe80::1]:8081")), 8081);
        assert_eq!(host_port(Some("[fe80::1]")), 80);
        // a name falls back on the route; on this machine it may have
        // none (no network in a sandbox), and then it says so
        if let Some((field, from)) = server_address(
            None,
            Some("clapier.local:8080"),
            "127.0.0.1".parse().unwrap(),
        ) {
            assert_eq!(from, Source::Route);
            assert!(field.ends_with(":8080/vl"), "{field}");
            assert!(!field.starts_with("127."), "{field}");
        }
    }

    fn lapin_image(version: &[u8]) -> Vec<u8> {
        let mut bin = vec![0u8; firmware::LAPIN_CORE_LEN + 0x2000];
        for i in 0..5 {
            bin[4 * i..4 * i + 4].copy_from_slice(&[0x18, 0xF0, 0x9F, 0xE5]);
        }
        bin[firmware::LAPIN_CORE_LEN..firmware::LAPIN_CORE_LEN + 4].copy_from_slice(b"LAPA");
        bin[0x5100..0x5100 + version.len()].copy_from_slice(version);
        bin
    }

    #[test]
    fn the_newest_lapin_is_offered() {
        let overlay = tempfile::tempdir().unwrap();
        assert_eq!(newest_lapin(overlay.path()), None);
        let dir = firmware::dir(overlay.path());
        std::fs::create_dir_all(&dir).unwrap();
        // a C firmware is not lapin, whatever its name
        let mut c = lapin_image(b"lapin9.9");
        c[firmware::LAPIN_CORE_LEN] = 0;
        std::fs::write(dir.join("lapin-9.9.bin"), &c).unwrap();
        std::fs::write(dir.join("lapin-0.9.bin"), lapin_image(b"lapin0.9")).unwrap();
        std::fs::write(dir.join("lapin-0.10.bin"), lapin_image(b"lapin0.10")).unwrap();
        std::fs::write(dir.join("lapin-full.bin"), lapin_image(b"")).unwrap();
        let (lapin, bin) = newest_lapin(overlay.path()).unwrap();
        assert_eq!(lapin.name, "lapin-0.10.bin");
        assert_eq!(lapin.version.as_deref(), Some("0.10"));
        assert_eq!(lapin.bytes, bin.len());
    }

    #[test]
    fn a_lapin_given_at_start_joins_the_images_once() {
        let overlay = tempfile::tempdir().unwrap();
        let given = tempfile::tempdir().unwrap();
        let sim = given.path().join("lapin.sim");
        std::fs::write(&sim, firmware::encode_sim(&lapin_image(b"lapin0.1"))).unwrap();
        assert_eq!(import_lapin(overlay.path(), &sim).unwrap(), "lapin-0.1.bin");
        assert_eq!(import_lapin(overlay.path(), &sim).unwrap(), "lapin-0.1.bin");
        let kept = firmware::dir(overlay.path()).join("lapin-0.1.bin");
        assert_eq!(std::fs::read(kept).unwrap(), lapin_image(b"lapin0.1"));
        // a firmware that is not lapin stays out
        let mut c = lapin_image(b"lapin0.2");
        c[firmware::LAPIN_CORE_LEN] = 0;
        std::fs::write(&sim, firmware::encode_sim(&c)).unwrap();
        assert!(import_lapin(overlay.path(), &sim).is_err());
    }
}
