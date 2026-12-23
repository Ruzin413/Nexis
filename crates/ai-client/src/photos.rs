//! Free photos from Wikimedia Commons and Openverse, which need no key.
//!
//! Only the search words and the name of the program are sent. What comes
//! back is untrusted: only licences that allow any use are taken, addresses
//! must be ordinary web servers, and pictures have a limit.
//!
//! Checked on 2026-12-23. Openverse allows ten searches a day without an
//! account (its header `x-ratelimit-limit-anon_search`), so Commons is asked
//! first.

use std::sync::atomic::AtomicBool;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::client::{get_bytes, query_escape};
use crate::error::Error;
use crate::provider::is_loopback;

/// Largest picture taken.
pub const LARGEST_PICTURE: usize = 25 * 1024 * 1024;
const LARGEST_PREVIEW: usize = 2 * 1024 * 1024;
const LARGEST_ANSWER: usize = 4 * 1024 * 1024;
/// Photos asked for in one search.
const PAGE: usize = 24;
/// Width of the picture taken from Commons, whose originals are huge.
const WIDTH: u32 = 1920;
const LONGEST_WORDS: usize = 200;
const LONGEST_TEXT: usize = 160;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PhotoService {
    Commons,
    Openverse,
}

impl PhotoService {
    pub fn name(self) -> &'static str {
        match self {
            PhotoService::Commons => "Wikimedia Commons",
            PhotoService::Openverse => "Openverse",
        }
    }
}

/// The licences taken. Those that forbid changes or business are not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum License {
    /// Free of all rights: CC0 or the public domain.
    Free,
    /// Any use, with a credit.
    By,
    /// The same, and what is made of the picture must keep the licence.
    BySa,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Photo {
    pub service: PhotoService,
    /// What the service calls it.
    pub id: String,
    pub title: String,
    pub author: String,
    pub license: License,
    /// Such as "CC BY 4.0".
    pub license_name: String,
    pub license_url: String,
    /// The page about it.
    pub page: String,
    /// A small picture.
    pub preview: String,
    picture: String,
    pub width: u32,
    pub height: u32,
}

impl Photo {
    /// The line that names the author and the licence.
    pub fn credit(&self) -> String {
        let by = match self.author.is_empty() {
            true => String::new(),
            false => format!(" by {}", self.author),
        };
        format!(
            "\u{201c}{}\u{201d}{by}, {}, via {}",
            self.title,
            self.license_name,
            self.service.name()
        )
    }
}

/// Text on one line without markup, not too long.
fn plain(html: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in html.chars() {
        match c {
            '<' => inside = true,
            '>' if inside => {
                inside = false;
                out.push(' ');
            }
            c if !inside => out.push(if c.is_control() { ' ' } else { c }),
            _ => {}
        }
        if out.len() > 8 * LONGEST_TEXT {
            break;
        }
    }
    for (code, sign) in [
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&nbsp;", " "),
        ("&amp;", "&"),
    ] {
        out = out.replace(code, sign);
    }
    let line = out.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(LONGEST_TEXT) {
        Some((at, _)) => format!("{}\u{2026}", line[..at].trim_end()),
        None => line,
    }
}

/// An address of an ordinary web server, and nothing on this PC or in its
/// network.
fn outside(url: &str) -> Option<String> {
    let uri: ureq::http::Uri = url.parse().ok()?;
    let authority = uri.authority()?;
    let host = authority.host().to_ascii_lowercase();
    let named = host.contains('.')
        && host.chars().any(|c| c.is_ascii_alphabetic())
        && !host.starts_with('[')
        && !host.ends_with(".local")
        && host.parse::<std::net::Ipv4Addr>().is_err();
    let fine = uri.scheme_str() == Some("https")
        && named
        && !is_loopback(&host)
        && !authority.as_str().contains('@')
        && authority.port().is_none();
    fine.then(|| url.to_owned())
}

/// Reads `cc-by-sa-4.0` and the like, with the name to show.
fn license(code: &str, version: &str) -> Option<(License, String)> {
    let code = code.trim().to_ascii_lowercase();
    let bare = code.strip_prefix("cc-").unwrap_or(&code);
    let (kind, from_code) = match bare {
        "pd" | "pdm" | "public domain" => return Some((License::Free, "public domain".into())),
        "cc0" | "zero" => return Some((License::Free, "CC0".into())),
        b if b.starts_with("by-sa") => (License::BySa, b.strip_prefix("by-sa")?),
        b if b.starts_with("by") => (License::By, b.strip_prefix("by")?),
        _ => return None,
    };
    let version = match from_code.strip_prefix('-') {
        Some(v) => v,
        // `by-nc` and `by-nd` end here.
        None if from_code.is_empty() => version,
        None => return None,
    };
    let numbers = !version.is_empty() && version.chars().all(|c| c.is_ascii_digit() || c == '.');
    let name = match kind {
        License::BySa => "CC BY-SA",
        _ => "CC BY",
    };
    numbers.then(|| (kind, format!("{name} {version}")))
}

/// The pages of an answer of Commons, best first.
fn read_commons(answer: &Value) -> Vec<Photo> {
    let pages = answer["query"]["pages"].as_array();
    let mut pages: Vec<&Value> = pages.into_iter().flatten().collect();
    pages.sort_by_key(|p| p["index"].as_u64().unwrap_or(u64::MAX));
    let one = |p: &&Value| {
        let info = &p["imageinfo"][0];
        let about = |name: &str| info["extmetadata"][name]["value"].as_str().unwrap_or("");
        let kind = info["mime"].as_str()?;
        if !matches!(kind, "image/jpeg" | "image/png" | "image/webp") {
            return None;
        }
        // Faces and trademarks have rights besides the picture's.
        if !about("Restrictions").trim().is_empty() {
            return None;
        }
        let (license, license_name) = license(about("License"), "")?;
        let file = p["title"].as_str()?;
        let title = match plain(about("ObjectName")) {
            t if t.is_empty() => plain(file.strip_prefix("File:").unwrap_or(file)),
            t => t,
        };
        Some(Photo {
            service: PhotoService::Commons,
            id: file.to_owned(),
            title,
            author: plain(about("Artist")),
            license,
            license_name,
            license_url: outside(about("LicenseUrl")).unwrap_or_default(),
            page: outside(info["descriptionurl"].as_str()?)?,
            preview: outside(info["thumburl"].as_str()?)?,
            picture: outside(info["url"].as_str()?)?,
            width: size(&info["width"])?,
            height: size(&info["height"])?,
        })
    };
    pages.iter().filter_map(one).collect()
}

fn size(value: &Value) -> Option<u32> {
    let n = u32::try_from(value.as_u64()?).ok()?;
    (n > 0).then_some(n)
}

fn read_openverse(answer: &Value) -> Vec<Photo> {
    let one = |r: &Value| {
        let text = |name: &str| r[name].as_str().unwrap_or("");
        if r["mature"].as_bool() == Some(true) {
            return None;
        }
        let (license, license_name) = license(text("license"), text("license_version"))?;
        let title = match plain(text("title")) {
            t if t.is_empty() => "Untitled".to_owned(),
            t => t,
        };
        Some(Photo {
            service: PhotoService::Openverse,
            id: text("id").to_owned(),
            title,
            author: plain(text("creator")),
            license,
            license_name,
            license_url: outside(text("license_url")).unwrap_or_default(),
            page: outside(text("foreign_landing_url"))?,
            preview: outside(text("thumbnail"))?,
            picture: outside(text("url"))?,
            width: size(&r["width"])?,
            height: size(&r["height"])?,
        })
    };
    let all = answer["results"].as_array();
    all.into_iter().flatten().filter_map(one).collect()
}

fn json(url: &str, cancel: &AtomicBool) -> Result<Value, Error> {
    let bytes = get_bytes(url, "application/json", LARGEST_ANSWER, cancel)?;
    serde_json::from_slice(&bytes).map_err(|_| Error::InvalidResponse {
        message: "The photo service sent an answer that could not be read.".to_owned(),
    })
}

const COMMONS: &str = "https://commons.wikimedia.org/w/api.php?action=query&format=json&formatversion=2&prop=imageinfo&iiprop=url%7Csize%7Cmime%7Cextmetadata&iiextmetadatafilter=ObjectName%7CArtist%7CLicense%7CLicenseUrl%7CRestrictions";
const OPENVERSE: &str =
    "https://api.openverse.org/v1/images/?license=cc0,pdm,by,by-sa&mature=false";

/// Photos for some words, from one of the services.
pub fn find_photos(
    service: PhotoService,
    words: &str,
    cancel: &AtomicBool,
) -> Result<Vec<Photo>, Error> {
    let words: String = words.trim().chars().take(LONGEST_WORDS).collect();
    if words.is_empty() {
        return Ok(Vec::new());
    }
    match service {
        PhotoService::Commons => {
            let words = query_escape(&format!("{words} filetype:bitmap"));
            let url = format!(
                "{COMMONS}&iiurlwidth=330&generator=search&gsrnamespace=6&gsrlimit={PAGE}&gsrsearch={words}"
            );
            json(&url, cancel).map(|v| read_commons(&v))
        }
        PhotoService::Openverse => {
            let url = format!(
                "{OPENVERSE}&page_size={}&q={}",
                PAGE.min(20),
                query_escape(&words)
            );
            json(&url, cancel).map(|v| read_openverse(&v))
        }
    }
}

/// Whether these are the first bytes of a kind of picture that is taken.
pub fn is_picture(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(&[0xFF, 0xD8, 0xFF])
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
}

/// Openverse refuses to be asked for `image/*`; what comes is checked here.
fn picture(url: &str, limit: usize, cancel: &AtomicBool) -> Result<Vec<u8>, Error> {
    let bytes = get_bytes(url, "*/*", limit, cancel)?;
    match is_picture(&bytes) {
        true => Ok(bytes),
        false => Err(Error::InvalidResponse {
            message: "What came was no PNG, JPEG or WebP picture.".to_owned(),
        }),
    }
}

/// A picture somebody else's answer leads to.
pub(crate) fn picture_from(url: &str, cancel: &AtomicBool) -> Result<Vec<u8>, Error> {
    let url = outside(url).ok_or_else(|| Error::InvalidResponse {
        message: "The answer leads to an address that is not taken.".to_owned(),
    })?;
    picture(&url, LARGEST_PICTURE, cancel)
}

/// The small picture of a photo.
pub fn photo_preview(photo: &Photo, cancel: &AtomicBool) -> Result<Vec<u8>, Error> {
    picture(&photo.preview, LARGEST_PREVIEW, cancel)
}

/// The photo itself, large enough for a slide.
pub fn photo_picture(photo: &Photo, cancel: &AtomicBool) -> Result<Vec<u8>, Error> {
    let mut url = photo.picture.clone();
    if photo.service == PhotoService::Commons && photo.width > WIDTH {
        let ask = format!(
            "{COMMONS}&iiurlwidth={WIDTH}&titles={}",
            query_escape(&photo.id)
        );
        let smaller = json(&ask, cancel).ok().map(|v| read_commons(&v));
        if let Some(p) = smaller.and_then(|all| all.into_iter().next()) {
            url = p.preview;
        }
    }
    picture(&url, LARGEST_PICTURE, cancel)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REAL: [&str; 2] = [
        include_str!("../tests/photos/commons.json"),
        include_str!("../tests/photos/openverse.json"),
    ];

    /// Real answers of both services, saved on 2026-12-23.
    #[test]
    fn real_answers_become_photos_with_their_credit() {
        let commons = read_commons(&serde_json::from_str(REAL[0]).unwrap());
        assert_eq!(commons.len(), 5);
        assert_eq!(
            (commons[0].license, commons[0].width),
            (License::Free, 3032)
        );
        assert_eq!(
            commons[0].credit(),
            "\u{201c}Himalayas\u{201d} by NASA, public domain, via Wikimedia Commons"
        );
        // The author stood in a link.
        assert_eq!(commons[4].author, "Vyacheslav Argenberg");
        assert_eq!(commons[4].license_name, "CC BY 4.0");
        let openverse = read_openverse(&serde_json::from_str(REAL[1]).unwrap());
        assert_eq!(openverse.len(), 5);
        let kinds: Vec<License> = openverse.iter().map(|p| p.license).collect();
        assert_eq!(kinds[..2], [License::By, License::BySa]);
        assert_eq!(openverse[0].license_name, "CC BY 2.0");
        assert_eq!(openverse[0].author, "ustung");
    }

    #[test]
    fn only_licences_that_allow_any_use() {
        let name = |code: &str, version: &str| license(code, version).map(|l| l.1);
        for (code, version, wanted) in [
            ("cc-by-sa-3.0", "", Some("CC BY-SA 3.0")),
            ("by", "4.0", Some("CC BY 4.0")),
            ("cc0", "1.0", Some("CC0")),
            ("pdm", "1.0", Some("public domain")),
            ("by-nc", "4.0", None),
            ("by-nd", "4.0", None),
            ("by-nc-sa", "4.0", None),
            ("cc-by-nc-2.0", "", None),
            ("gfdl", "", None),
            ("", "", None),
        ] {
            assert_eq!(name(code, version).as_deref(), wanted, "{code}");
        }
    }

    #[test]
    fn addresses_lead_outside_and_nowhere_else() {
        assert!(outside("https://upload.wikimedia.org/a/b.jpg?x=1").is_some());
        for bad in [
            "http://upload.wikimedia.org/a.jpg",
            "https://localhost/a.jpg",
            "https://127.0.0.1/a.jpg",
            "https://192.168.1.1/a.jpg",
            "https://[::1]/a.jpg",
            "https://me@host.org/a.jpg",
            "https://host.org:8080/a.jpg",
            "https://printer.local/a",
            "https://router/a",
            "file:///c:/a.jpg",
            "",
        ] {
            assert_eq!(outside(bad), None, "{bad}");
        }
    }

    #[test]
    fn markup_becomes_plain_text() {
        assert_eq!(plain("<a href=\"x\">A &amp; B</a>\n<b>c"), "A & B c");
        assert_eq!(plain("&amp;lt;script"), "&lt;script");
        assert_eq!(plain(&"क".repeat(500)).chars().count(), LONGEST_TEXT + 1);
    }

    proptest::proptest! {
        #[test]
        fn strange_answers_never_panic(text in ".{0,300}", at in 0usize..20_000, cut in 0usize..500) {
            for real in REAL {
                let mut broken = real.to_owned();
                let (from, to) = (at.min(real.len()), (at + cut).min(real.len()));
                if real.is_char_boundary(from) && real.is_char_boundary(to) {
                    broken.replace_range(from..to, &text);
                }
                if let Ok(value) = serde_json::from_str(&broken) {
                    read_commons(&value).iter().for_each(|p| { p.credit(); });
                    read_openverse(&value).iter().for_each(|p| { p.credit(); });
                }
            }
        }
    }
}
