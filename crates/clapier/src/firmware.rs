//! Firmware images a rabbit can fetch and flash on its usual network
//! (garenne's `fw` verb): kept raw under the overlay's
//! `common/vl/fw/`, where every rabbit can ask for them.
//!
//! The rabbit refuses whatever it cannot verify, and it verifies
//! against what this side announces: the length and the Adler-32 are
//! computed here, from the very file that will be served.

use std::path::{Path, PathBuf};

/// A firmware's size: more than a stub, and below the config sector.
pub const MIN: usize = 0x1000;
pub const MAX: usize = 0x1F000;

/// Where the images live, as the rabbits ask for them.
pub const URL_DIR: &str = "/vl/fw";

pub fn dir(overlay: &Path) -> PathBuf {
    overlay.join("common/vl/fw")
}

/// Why an upload or an image was refused; the code is the contract.
#[derive(Debug, PartialEq, Eq)]
pub enum Rejected {
    /// Not a `.sim` (the `-violet-` frame) nor a raw image.
    Shape,
    /// Decodes to something that is not a firmware's size.
    Size,
    /// Does not open on the five ARM vectors every firmware carries.
    Vectors,
    /// A file name the overlay would not keep.
    Name,
}

impl Rejected {
    pub fn code(&self) -> &'static str {
        match self {
            Rejected::Shape => "fw_shape",
            Rejected::Size => "fw_size",
            Rejected::Vectors => "fw_vectors",
            Rejected::Name => "fw_name",
        }
    }
}

/// Adler-32, the checksum garenne recomputes before it flashes.
pub fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// Reset, undef, swi and the two aborts: five `ldr pc, [pc, #n]`.
fn vectors_ok(bin: &[u8]) -> bool {
    bin.len() >= 32
        && (0..5).all(|i| {
            bin[4 * i + 3] == 0xE5 && bin[4 * i + 2] == 0x9F && bin[4 * i + 1] & 0xF0 == 0xF0
        })
}

/// The firmware inside a `.sim`: `-violet-`, eight hex digits of
/// length, the payload in hex under the Violet cipher, `-violet-`.
fn decode_sim(sim: &[u8]) -> Option<Vec<u8>> {
    let inner = sim.strip_prefix(b"-violet-")?.strip_suffix(b"-violet-")?;
    let (len, hex) = inner.split_at_checked(8)?;
    let len = usize::from_str_radix(std::str::from_utf8(len).ok()?, 16).ok()?;
    if len != hex.len() || !len.is_multiple_of(2) {
        return None;
    }
    let mut key: u8 = 0x47;
    let mut bin = Vec::with_capacity(len / 2);
    for pair in hex.chunks(2) {
        let byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
        let plain = byte.wrapping_sub(47).wrapping_mul(key);
        bin.push(plain);
        key = plain.wrapping_add(plain).wrapping_add(1);
    }
    Some(bin)
}

/// The `.sim` a rabbit's update page takes for this image: the cipher
/// run forward, lowercase hex, as nabgcc's `mkfirmware` writes it. The
/// cipher has no randomness, so a `.sim` decoded here and encoded back
/// is the very file it came from.
pub fn encode_sim(bin: &[u8]) -> Vec<u8> {
    // the inverse of an odd byte modulo 256, by Newton's steps (every
    // key is odd: 2v + 1)
    let inverse = |k: u8| {
        let mut x = k;
        for _ in 0..3 {
            x = x.wrapping_mul(2u8.wrapping_sub(k.wrapping_mul(x)));
        }
        x
    };
    let hex = bin.len() * 2;
    let mut out = Vec::with_capacity(hex + 24);
    out.extend_from_slice(b"-violet-");
    out.extend_from_slice(format!("{hex:08x}").as_bytes());
    let mut key: u8 = 0x47;
    for &plain in bin {
        let byte = 47u8.wrapping_add(plain.wrapping_mul(inverse(key)));
        out.extend_from_slice(format!("{byte:02x}").as_bytes());
        key = plain.wrapping_add(plain).wrapping_add(1);
    }
    out.extend_from_slice(b"-violet-");
    out
}

/// lapin's rescue core: the first 20 KB of a lapin image, after which
/// the application opens on `LAPA` (garenne's `fw_lapin_image`).
pub const LAPIN_CORE_LEN: usize = 20480;

/// An image of lapin, the Rust firmware, rather than the C one.
pub fn is_lapin(bin: &[u8]) -> bool {
    bin.get(LAPIN_CORE_LEN..LAPIN_CORE_LEN + 4) == Some(b"LAPA")
}

/// The version a lapin image names itself by: its build, `lapin0.1`,
/// as its identity card and its first request say it.
pub fn lapin_version(bin: &[u8]) -> Option<String> {
    bin.windows(5).enumerate().find_map(|(i, w)| {
        if w != b"lapin" {
            return None;
        }
        let rest = &bin[i + 5..];
        let len = rest
            .iter()
            .take_while(|b| b.is_ascii_digit() || **b == b'.')
            .count();
        let version = std::str::from_utf8(&rest[..len]).ok()?;
        let dotted = version.split('.').count() >= 2
            && version
                .split('.')
                .all(|n| !n.is_empty() && n.len() <= 4 && n.bytes().all(|b| b.is_ascii_digit()));
        dotted.then(|| version.to_string())
    })
}

/// Orders dotted versions by their numbers: 0.10 comes after 0.9.
pub fn version_key(version: &str) -> Vec<u32> {
    version.split('.').map(|n| n.parse().unwrap_or(0)).collect()
}

/// What an upload holds, as the raw image to serve: a `.sim` is
/// decoded, a raw image is taken as it is, anything else is refused.
pub fn image(upload: &[u8]) -> Result<Vec<u8>, Rejected> {
    let bin = if upload.starts_with(b"-violet-") {
        decode_sim(upload).ok_or(Rejected::Shape)?
    } else {
        upload.to_vec()
    };
    check(&bin)?;
    Ok(bin)
}

/// A raw image a rabbit may be handed.
pub fn check(bin: &[u8]) -> Result<(), Rejected> {
    if bin.len() < MIN || bin.len() > MAX {
        return Err(Rejected::Size);
    }
    if !vectors_ok(bin) {
        return Err(Rejected::Vectors);
    }
    Ok(())
}

/// The name an image is kept under: the upload's, without its folder
/// and extension, reduced to what a URL carries untouched.
pub fn file_name(upload_name: &str) -> Result<String, Rejected> {
    let base = upload_name.rsplit(['/', '\\']).next().unwrap_or_default();
    let stem = base
        .strip_suffix(".sim")
        .or_else(|| base.strip_suffix(".bin"))
        .unwrap_or(base);
    let ok = !stem.is_empty()
        && stem.len() <= 48
        && !stem.starts_with('.')
        && stem
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if ok {
        Ok(format!("{stem}.bin"))
    } else {
        Err(Rejected::Name)
    }
}

/// A listed image's file name, back from the web app: one of ours,
/// never a path.
pub fn listed_name(name: &str) -> Option<&str> {
    (file_name(name).ok()?.as_str() == name).then_some(name)
}

/// The verb's arguments for this image: `/vl/fw/NAME LEN ADLER32`.
pub fn verb_args(name: &str, bin: &[u8]) -> String {
    format!("{URL_DIR}/{name} {} {:08x}", bin.len(), adler32(bin))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn firmware(len: usize) -> Vec<u8> {
        let mut bin = vec![0u8; len];
        for i in 0..5 {
            bin[4 * i..4 * i + 4].copy_from_slice(&[0x18, 0xF0, 0x9F, 0xE5]);
        }
        bin
    }

    fn sim_of(bin: &[u8]) -> Vec<u8> {
        let inv = |k: u8| (0..=255u8).find(|x| x.wrapping_mul(k) == 1).unwrap();
        let mut key = 0x47u8;
        let mut hex = String::new();
        for &v in bin {
            hex += &format!("{:02x}", 47u8.wrapping_add(v.wrapping_mul(inv(key))));
            key = v.wrapping_add(v).wrapping_add(1);
        }
        format!("-violet-{:08x}{hex}-violet-", hex.len()).into_bytes()
    }

    #[test]
    fn adler32_matches_the_reference() {
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }

    #[test]
    fn a_sim_and_a_raw_image_give_the_same_firmware() {
        let bin = firmware(MIN);
        assert_eq!(image(&sim_of(&bin)).as_deref(), Ok(bin.as_slice()));
        assert_eq!(image(&bin).as_deref(), Ok(bin.as_slice()));
    }

    #[test]
    fn what_is_not_a_firmware_is_refused() {
        assert_eq!(image(&firmware(MIN - 1)), Err(Rejected::Size));
        assert_eq!(image(&firmware(MAX + 1)), Err(Rejected::Size));
        assert_eq!(image(&vec![b'x'; MIN]), Err(Rejected::Vectors));
        let mut cut = sim_of(&firmware(MIN));
        cut.truncate(cut.len() - 9);
        assert_eq!(image(&cut), Err(Rejected::Shape));
    }

    #[test]
    fn names_stay_inside_the_folder() {
        assert_eq!(file_name("Nab-r2.sim").as_deref(), Ok("Nab-r2.bin"));
        assert_eq!(file_name("C:\\fw\\Nab.bin").as_deref(), Ok("Nab.bin"));
        assert_eq!(file_name("../../etc/passwd"), Ok("passwd.bin".to_string()));
        assert_eq!(file_name(".sim"), Err(Rejected::Name));
        assert_eq!(file_name("a b.sim"), Err(Rejected::Name));
        assert_eq!(listed_name("Nab-r2.bin"), Some("Nab-r2.bin"));
        assert_eq!(listed_name("../Nab-r2.bin"), None);
        assert_eq!(listed_name("Nab-r2"), None);
    }

    #[test]
    fn a_sim_is_encoded_as_it_is_decoded() {
        let mut bin = firmware(MIN);
        for (i, b) in bin.iter_mut().enumerate().skip(32) {
            *b = (i * 7 + i / 3) as u8;
        }
        let sim = encode_sim(&bin);
        assert_eq!(sim, sim_of(&bin));
        assert_eq!(image(&sim).as_deref(), Ok(bin.as_slice()));
        assert!(sim.starts_with(b"-violet-00002000"));
    }

    #[test]
    fn lapin_is_told_by_its_application_and_named_by_its_build() {
        let mut bin = firmware(LAPIN_CORE_LEN + 0x2000);
        assert!(!is_lapin(&bin));
        assert_eq!(lapin_version(&bin), None);
        bin[LAPIN_CORE_LEN..LAPIN_CORE_LEN + 4].copy_from_slice(b"LAPA");
        bin[0x6000..0x6011].copy_from_slice(b"lapin: no server\0");
        bin[0x6100..0x6108].copy_from_slice(b"lapin0.1");
        assert!(is_lapin(&bin));
        assert_eq!(lapin_version(&bin).as_deref(), Some("0.1"));
        assert!(version_key("0.10") > version_key("0.9"));
        assert!(version_key("1.0") > version_key("0.12.3"));
    }

    #[test]
    fn the_verb_names_what_the_rabbit_must_find() {
        let bin = firmware(MIN);
        assert_eq!(
            verb_args("nab.bin", &bin),
            format!("/vl/fw/nab.bin 4096 {:08x}", adler32(&bin))
        );
    }
}
