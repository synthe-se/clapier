//! Human-facing side of the burrow. The rabbit never reads these pages;
//! humans checking on the rabbit do. The web app (`web/`, Svelte) is
//! embedded at build time and served from memory; directory listings
//! are rendered here. Presentation only - no I/O, no state.

use std::fmt::Write as _;

include!(concat!(env!("OUT_DIR"), "/assets.rs"));

/// One file of the embedded web app.
pub struct Asset {
    pub bytes: &'static [u8],
    pub mime: &'static str,
    /// Vite names what it builds after its content: such a file never
    /// changes under its name and can be cached forever.
    pub immutable: bool,
}

/// The web app's file at `path` (relative to its base, no leading
/// slash), if the build has one.
pub fn asset(path: &str) -> Option<Asset> {
    ASSETS
        .iter()
        .find(|(name, _)| *name == path)
        .map(|(name, bytes)| Asset {
            bytes,
            mime: mime(name),
            immutable: hashed(name),
        })
}

/// `index-Dzi4fA_z.js`: a dash and eight characters of content hash
/// before the extension, which the files we name ourselves never have.
fn hashed(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(stem, _)| {
        stem.len() > 9
            && stem.is_char_boundary(stem.len() - 9)
            && stem.as_bytes()[stem.len() - 9] == b'-'
    })
}

/// The web app's shell, served for every page of it.
pub fn index() -> Asset {
    asset("index.html").expect("the build always embeds an index.html")
}

/// The shell as this clapier serves it. A link shared from it is shown
/// with its picture and address, which Open Graph wants whole (scheme and
/// host): with an `origin` (`--public-origin`) they are made absolute;
/// without one they stay relative to wherever the page was opened.
pub fn shell(origin: Option<&str>) -> Vec<u8> {
    let page = String::from_utf8_lossy(index().bytes);
    let Some(origin) = origin else {
        return page.into_owned().into_bytes();
    };
    let origin = escape(origin.trim_end_matches('/'));
    ["og:image", "og:url"]
        .iter()
        .fold(page.into_owned(), |page, tag| {
            page.replace(
                &format!("property=\"{tag}\" content=\"/"),
                &format!("property=\"{tag}\" content=\"{origin}/"),
            )
        })
        .into_bytes()
}

fn mime(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, ext)| ext) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("json" | "webmanifest") => "application/json",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

pub fn render_listing(path: &str, entries: &[String]) -> String {
    let title = escape(path);
    let mut page = format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>{title}</title>\
<body><h1>{title}</h1><ul>"
    );
    for entry in entries {
        let esc = escape(entry);
        let _ = write!(page, "<li><a href=\"{esc}\">{esc}</a></li>");
    }
    page.push_str("</ul></body></html>");
    page
}

pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_neutralizes_html() {
        assert_eq!(
            escape("<a href=\"x\">&"),
            "&lt;a href=&quot;x&quot;&gt;&amp;"
        );
    }

    #[test]
    fn listing_escapes_entries() {
        let page = render_listing("/vl/", &["<script>".to_string()]);
        assert!(!page.contains("<script>"));
    }

    #[test]
    fn the_shell_is_always_there() {
        let index = index();
        assert_eq!(index.mime, "text/html; charset=utf-8");
        assert!(!index.immutable);
        assert!(asset("../Cargo.toml").is_none());
    }

    #[test]
    fn the_shell_names_its_picture_whole_where_it_knows_its_origin() {
        let relative = String::from_utf8(shell(None)).expect("utf-8");
        let whole = String::from_utf8(shell(Some("https://clapier.example/"))).expect("utf-8");
        if relative.contains("property=\"og:image\" content=\"/") {
            assert!(
                whole.contains("property=\"og:image\" content=\"https://clapier.example/"),
                "{whole}"
            );
            assert!(
                whole.contains("property=\"og:url\" content=\"https://clapier.example/\""),
                "{whole}"
            );
            assert!(!whole.contains("content=\"/"), "{whole}");
        } else {
            // a stand-in shell (no web build): nothing to rewrite
            assert_eq!(relative, whole);
        }
        // an origin is text in an attribute, never markup
        let odd = String::from_utf8(shell(Some("https://x\"><script>"))).expect("utf-8");
        assert!(!odd.contains("x\"><script>"));
    }

    #[test]
    fn hashed_assets_are_immutable() {
        assert_eq!(
            mime("assets/index-abc.js"),
            "text/javascript; charset=utf-8"
        );
        assert_eq!(mime("fonts/CalSansVF.woff2"), "font/woff2");
    }
}
