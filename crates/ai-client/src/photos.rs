//! Free photos from Wikimedia Commons and Openverse, which need no key.
//!
//! Only the search words and the name of the program are sent. What comes
//! back is untrusted: only licences that allow any use are taken, addresses
//! must be ordinary web servers, and pictures have a limit.
//!
//! Checked on 2026-12-23. Openverse allows ten searches a day without an
//! account (its header `x-ratelimit-limit-anon_search`), so Commons is asked
//! first. Commons answers ten questions a minute to a program that names no
//! address of its makers (measured on 2026-12-24), so they are used sparingly.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, TryLockError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::client::{get_bytes, query_escape};
use crate::error::Error;
use crate::provider::is_loopback;

/// Largest picture taken.
pub const LARGEST_PICTURE: usize = 25 * 1024 * 1024;
const LARGEST_PREVIEW: usize = 2 * 1024 * 1024;
const LARGEST_ANSWER: usize = 4 * 1024 * 1024;
/// Photos asked for in one search: as many as Commons gives. A question more
/// is dearer than a longer answer.
const PAGE: usize = 50;
/// Width of the picture taken from Commons, whose originals are huge.
const WIDTH: u32 = 1920;
/// Width of the small pictures of Commons.
const PREVIEW: u32 = 330;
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
    /// When it was taken, as the service writes it, or empty.
    #[serde(default)]
    pub date: String,
}

impl Photo {
    /// Whether this is the same photo, also as a smaller or cropped upload.
    pub fn is_same(&self, other: &Photo) -> bool {
        let name = |p: &Photo| (bare_title(&p.title), bare_title(&p.id));
        let (a, b) = (name(self), name(other));
        let same = |a: &str, b: &str| a.len() > 5 && a == b;
        self.page == other.page || same(&a.0, &b.0) || same(&a.1, &b.1)
    }

    /// The same, for what a picture in a file says about itself: Nexis keeps
    /// the page and the title of a photo in its alternative text.
    pub fn is_told_in(&self, text: &str) -> bool {
        let title = format!("\u{201c}{}\u{201d}", self.title);
        text.contains(&self.page) || (self.title.len() > 5 && text.contains(&title))
    }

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

/// A title without what tells one upload of a photo from another.
fn bare_title(title: &str) -> String {
    let title = title.to_lowercase();
    let title = title.strip_prefix("file:").unwrap_or(&title);
    let title = title.rsplit_once('.').map_or(title, |(name, ending)| {
        match ending.len() <= 4 && !ending.contains(' ') {
            true => name,
            false => title,
        }
    });
    const SAID: [&str; 9] = [
        "crop",
        "cropped",
        "retouched",
        "restored",
        "edited",
        "edit",
        "small",
        "large",
        "b",
    ];
    let words = title.split(|c: char| !c.is_alphanumeric());
    let long = |w: &&str| {
        // "4-3 crop", "(2)": numbers that are no year.
        let number = w.chars().all(|c| c.is_ascii_digit());
        !w.is_empty() && !SAID.contains(w) && !(number && w.len() < 3)
    };
    words.filter(long).collect::<Vec<_>>().join(" ")
}

/// What photos are looked for.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PhotoWish {
    /// A few words each, from narrow to wide.
    pub searches: Vec<String>,
    /// Certain real people, a place or an event are wanted.
    pub real: bool,
    /// What it is to show and where it goes: a year in it counts.
    pub about: String,
}

/// As many different ones are looked for.
const ENOUGH: usize = 12;
/// With as many nobody waits for more.
const SOME: usize = 6;
/// With fewer the second service is asked too.
const FEW: usize = 8;
/// Words of pictures that are no photo of the person or event.
const NO_PHOTO: [&str; 46] = [
    "drawing",
    "painting",
    "painted",
    "poster",
    "cosplay",
    "sign",
    "cover",
    "logo",
    "statue",
    "sculpture",
    "mural",
    "glass",
    "graffiti",
    "wax",
    "tribute",
    "cartoon",
    "illustration",
    "stamp",
    "mosaic",
    "plaque",
    "museum",
    "experience",
    "exhibit",
    "exhibition",
    "memorabilia",
    "merchandise",
    "figurine",
    "figurines",
    "caricature",
    "vector",
    "ticket",
    "advertisement",
    "ad",
    "label",
    "fanart",
    "story",
    "billboard",
    "truck",
    "clothing",
    "booth",
    "survey",
    "single",
    "album",
    "guitar",
    "identification",
    "fans",
];

fn years(text: &str) -> Vec<u32> {
    let parts = text.split(|c: char| !c.is_ascii_digit());
    let all = parts
        .filter(|p| p.len() == 4)
        .filter_map(|p| p.parse().ok());
    all.filter(|y| (1800..2100).contains(y)).collect()
}

/// How well a photo fits: the least comes first. Of two that fit alike the
/// one of Commons, then the one whose title has more of the words.
fn misfit(photo: &Photo, wish: &PhotoWish) -> (u8, u8, bool, usize) {
    let title = format!("{} {}", photo.title, photo.id).to_lowercase();
    let words: Vec<&str> = title.split(|c: char| !c.is_alphanumeric()).collect();
    let taken: Vec<u32> = [years(&title), years(&photo.date)].concat();
    let wanted = [years(&wish.about), years(&wish.searches.join(" "))].concat();
    let near = |far: u32| {
        let close = |y: &u32| wanted.iter().any(|w| w.abs_diff(*y) <= far);
        taken.iter().any(close)
    };
    let mut wrong = 0;
    if wish.real {
        wrong += 2 * u8::from(words.iter().any(|w| NO_PHOTO.contains(w)));
        // Of a museum about the event, or of those who play it again.
        wrong += 2 * u8::from(!wanted.is_empty() && !taken.is_empty() && !near(12));
    }
    let year = match wanted.is_empty() {
        true => 0,
        false => 2 - u8::from(near(0)) - u8::from(near(1)),
    };
    let asked = wish.searches.join(" ").to_lowercase();
    let asked = asked.split_whitespace();
    let missing = asked.filter(|w| !words.contains(w)).count();
    let elsewhere = photo.service != PhotoService::Commons;
    (wrong, year, elsewhere, missing)
}

/// Whether a photo is of what is wanted, not only about it.
pub fn is_fitting(photo: &Photo, wish: &PhotoWish) -> bool {
    misfit(photo, wish).0 == 0
}

/// Every photo once, those that fit best first.
fn ranked(all: Vec<Photo>, wish: &PhotoWish) -> Vec<Photo> {
    let mut out: Vec<Photo> = Vec::new();
    for photo in all {
        match out.iter_mut().find(|p| p.is_same(&photo)) {
            // The larger upload is the whole one.
            Some(p) if p.width * p.height < photo.width * photo.height => *p = photo,
            Some(_) => {}
            None => out.push(photo),
        }
    }
    // The order of the service stands where nothing else tells.
    out.sort_by_key(|p| misfit(p, wish));
    out
}

/// The searches of a wish, and a wider one when even the last says much.
fn searches(wish: &PhotoWish) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for s in &wish.searches {
        let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
        if !s.is_empty() && !all.contains(&s) {
            all.push(s);
        }
    }
    if let Some(last) = all.last() {
        let words: Vec<&str> = last.split(' ').collect();
        // Names come first in English.
        let named = words
            .iter()
            .take_while(|w| {
                w.starts_with(char::is_uppercase) || matches!(**w, "the" | "of" | "and" | "de")
            })
            .count();
        let few = if named >= 1 { named.min(3) } else { 2 };
        if words.len() > few {
            all.push(words[..few].join(" "));
        }
    }
    all
}

/// The photos for a wish.
#[derive(Clone, Debug, Default)]
pub struct FoundPhotos {
    /// Best first.
    pub photos: Vec<Photo>,
    /// The services that did not answer, and why: there may be more photos.
    pub silent: Vec<(PhotoService, Error)>,
}

/// Different photos for a wish: its searches one after the other until there
/// are enough that fit.
pub fn photos_for(wish: &PhotoWish, cancel: &AtomicBool) -> Result<FoundPhotos, Error> {
    gather(wish, &mut |service, words, patient| match service {
        PhotoService::Commons => ask_commons(words, patient, cancel),
        PhotoService::Openverse => find_photos(service, words, cancel),
    })
}

/// Asks a service, and waits while it is busy or not.
type Find<'f> = dyn FnMut(PhotoService, &str, bool) -> Result<Vec<Photo>, Error> + 'f;

fn gather(wish: &PhotoWish, find: &mut Find<'_>) -> Result<FoundPhotos, Error> {
    let mut all: Vec<Photo> = Vec::new();
    let mut silent = Vec::new();
    let searches = searches(wish);
    let mut fitting = 0;
    for words in &searches {
        match find(PhotoService::Commons, words, fitting < SOME) {
            Ok(found) => all.extend(found),
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(Error::RateLimited { .. }) if fitting >= SOME => break,
            // One that does not answer now has no answer to other words.
            Err(e) => {
                silent.push((PhotoService::Commons, e));
                break;
            }
        }
        all = ranked(all, wish);
        fitting = all.iter().filter(|p| is_fitting(p, wish)).count();
        if fitting >= ENOUGH {
            break;
        }
    }
    // Openverse takes only a few questions a day, so it comes last, with the
    // words that find most.
    if all.len() < FEW
        && let Some(words) = searches.last()
    {
        match find(PhotoService::Openverse, words, true) {
            Ok(found) => all.extend(found),
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(e) => silent.push((PhotoService::Openverse, e)),
        }
    }
    if all.is_empty() && !silent.is_empty() {
        return Err(silent.remove(0).1);
    }
    Ok(FoundPhotos {
        photos: ranked(all, wish),
        silent,
    })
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
            date: plain(about("DateTimeOriginal")),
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
            date: String::new(),
        })
    };
    let all = answer["results"].as_array();
    all.into_iter().flatten().filter_map(one).collect()
}

fn json(url: &str, longest: u64, cancel: &AtomicBool) -> Result<Value, Error> {
    patiently(longest, cancel, &mut || {
        let bytes = get_bytes(url, "application/json", LARGEST_ANSWER, cancel)?;
        let answer: Value = serde_json::from_slice(&bytes).map_err(|_| Error::InvalidResponse {
            message: "The photo service sent an answer that could not be read.".to_owned(),
        })?;
        // Commons says so in an answer that looks like any other: without a
        // look at it, it would seem to have no photos.
        match is_busy(&answer) {
            true => Err(Error::RateLimited { retry_after: None }),
            false => Ok(answer),
        }
    })
}

/// Asks again after a pause while the service says it is busy, but waits no
/// longer than `longest` seconds in all.
fn patiently<T>(
    longest: u64,
    cancel: &AtomicBool,
    ask: &mut dyn FnMut() -> Result<T, Error>,
) -> Result<T, Error> {
    let (mut turn, mut waited) = (0, 0);
    loop {
        let error = match ask() {
            Ok(it) => return Ok(it),
            Err(e) => e,
        };
        let pause = pause(&error, turn).filter(|p| waited + p <= longest);
        let Some(pause) = pause else {
            return Err(error);
        };
        turn += 1;
        waited += pause;
        for _ in 0..pause * 10 {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Seconds before a busy service is asked again.
const PAUSES: [u64; 3] = [2, 5, 10];
/// Nobody waits longer for a service or a picture, in seconds.
const LONGEST_WAIT: u64 = 10;
/// Commons counts the questions of a minute and says when the next begins.
const A_MINUTE: u64 = 60;

/// Seconds after which a service that failed is asked once more, if at all.
fn pause(error: &Error, turn: usize) -> Option<u64> {
    let once = |s: u64| (turn == 0 && s <= LONGEST_WAIT).then_some(s.max(1));
    match error {
        Error::RateLimited { retry_after: None } => PAUSES.get(turn).copied(),
        Error::RateLimited {
            retry_after: Some(s),
        } => (turn < PAUSES.len() && *s <= A_MINUTE).then_some((*s).max(1)),
        Error::NoConnection
        | Error::ConnectionLost
        | Error::Timeout
        | Error::ModelUnavailable { .. }
        | Error::Server { .. } => once(1),
        _ => None,
    }
}

fn is_busy(answer: &Value) -> bool {
    let code = answer["error"]["code"].as_str().unwrap_or("");
    ["busy", "ratelimited", "maxlag", "unavailable"]
        .iter()
        .any(|w| code.contains(w))
}

const COMMONS: &str = "https://commons.wikimedia.org/w/api.php?action=query&format=json&formatversion=2&prop=imageinfo&iiprop=url%7Csize%7Cmime%7Cextmetadata&iiextmetadatafilter=ObjectName%7CArtist%7CLicense%7CLicenseUrl%7CRestrictions%7CDateTimeOriginal";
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
        PhotoService::Commons => ask_commons(&words, true, cancel),
        PhotoService::Openverse => {
            let url = format!(
                "{OPENVERSE}&page_size={}&q={}",
                PAGE.min(20),
                query_escape(&words)
            );
            json(&url, LONGEST_WAIT, cancel).map(|v| read_openverse(&v))
        }
    }
}

/// What Commons said. Whoever asks it holds this, so that the pictures of one
/// file, whose widest words are often the same, ask once.
struct Said {
    /// By the words.
    photos: Vec<(String, Vec<Photo>)>,
    /// Somebody waited for it in vain: until then the others do not.
    quiet: Option<Instant>,
}

static SAID: Mutex<Said> = Mutex::new(Said {
    photos: Vec::new(),
    quiet: None,
});
/// As many answers are kept.
const KEPT: usize = 40;
/// Without patience nobody waits longer for others that ask.
const SOON: Duration = Duration::from_secs(4);

fn ask_commons(words: &str, patient: bool, cancel: &AtomicBool) -> Result<Vec<Photo>, Error> {
    let words: String = words.trim().chars().take(LONGEST_WORDS).collect();
    let since = Instant::now();
    let mut said = loop {
        match SAID.try_lock() {
            Ok(said) => break said,
            // Only whole answers are put in.
            Err(TryLockError::Poisoned(said)) => break said.into_inner(),
            Err(TryLockError::WouldBlock) => {}
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        if !patient && since.elapsed() > SOON {
            return Err(Error::RateLimited { retry_after: None });
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    if let Some((_, photos)) = said.photos.iter().find(|(w, _)| *w == words) {
        return Ok(photos.clone());
    }
    let left = |until: Instant| until.checked_duration_since(Instant::now());
    if let Some(left) = said.quiet.and_then(left) {
        return Err(Error::RateLimited {
            retry_after: Some(left.as_secs() + 1),
        });
    }
    let search = query_escape(&format!("{words} filetype:bitmap"));
    let url = format!(
        "{COMMONS}&iiurlwidth={PREVIEW}&generator=search&gsrnamespace=6&gsrlimit={PAGE}&gsrsearch={search}"
    );
    let longest = if patient { A_MINUTE } else { 0 };
    let photos = json(&url, longest, cancel).map(|v| read_commons(&v));
    if let Err(Error::RateLimited { retry_after }) = &photos
        && patient
    {
        let pause = retry_after.unwrap_or(A_MINUTE / 2).min(A_MINUTE);
        said.quiet = Some(Instant::now() + Duration::from_secs(pause));
    }
    let photos = photos?;
    if said.photos.len() >= KEPT {
        said.photos.remove(0);
    }
    said.photos.push((words, photos.clone()));
    Ok(photos)
}

/// Whether these are the first bytes of a kind of picture that is taken.
pub fn is_picture(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || bytes.starts_with(&[0xFF, 0xD8, 0xFF])
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
}

/// Openverse refuses to be asked for `image/*`; what comes is checked here.
fn picture(url: &str, limit: usize, cancel: &AtomicBool) -> Result<Vec<u8>, Error> {
    let bytes = patiently(LONGEST_WAIT, cancel, &mut || {
        get_bytes(url, "*/*", limit, cancel)
    })?;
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
    let mut from = vec![photo.preview.clone()];
    // It makes them itself, and not always in time.
    if photo.service == PhotoService::Openverse {
        from.push(photo.picture.clone());
    }
    let mut bring = |url: &str| picture(url, LARGEST_PREVIEW, cancel);
    let came = first_that_fits(&from, &mut bring, Some)?;
    came.ok_or(Error::Cancelled)
}

/// The photo itself, large enough for a slide, or a smaller one when that
/// cannot be brought or does not fit. `None`: none of what came did.
pub fn photo_picture<T>(
    photo: &Photo,
    fits: impl Fn(Vec<u8>) -> Option<T>,
    cancel: &AtomicBool,
) -> Result<Option<T>, Error> {
    let mut bring = |url: &str| picture(url, LARGEST_PICTURE, cancel);
    first_that_fits(&sizes(photo), &mut bring, fits)
}

/// Where a photo is, the one that suits a slide best first.
fn sizes(photo: &Photo) -> Vec<String> {
    // Commons has its photos in some widths under addresses that differ only
    // there. Asking it for them would cost one of the few questions.
    let as_wide = |width: u32| {
        let small = format!("/{PREVIEW}px-");
        let there = photo.width > width && photo.preview.contains(&small);
        there.then(|| photo.preview.replace(&small, &format!("/{width}px-")))
    };
    let mut all = Vec::new();
    if photo.service == PhotoService::Commons {
        all.extend(as_wide(WIDTH));
    }
    all.push(photo.picture.clone());
    all.extend(match photo.service {
        PhotoService::Openverse => photo
            .preview
            .ends_with("/thumb/")
            .then(|| format!("{}?full_size=true", photo.preview)),
        PhotoService::Commons => as_wide(960),
    });
    all.push(photo.preview.clone());
    all
}

type Bring<'f> = dyn FnMut(&str) -> Result<Vec<u8>, Error> + 'f;

fn first_that_fits<T>(
    from: &[String],
    bring: &mut Bring<'_>,
    fits: impl Fn(Vec<u8>) -> Option<T>,
) -> Result<Option<T>, Error> {
    let mut failed = None;
    let mut came = false;
    for url in from {
        match bring(url) {
            Ok(bytes) => {
                came = true;
                if let Some(it) = fits(bytes) {
                    return Ok(Some(it));
                }
            }
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(e) => failed = failed.or(Some(e)),
        }
    }
    match failed.filter(|_| !came) {
        Some(e) => Err(e),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REAL: [&str; 2] = [
        include_str!("../tests/photos/commons.json"),
        include_str!("../tests/photos/openverse.json"),
    ];
    const BEATLES: &str = include_str!("../tests/photos/beatles.json");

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

    /// The six slides of a user, of which four got the same stained glass.
    /// Answers of Commons, saved on 2026-12-24.
    #[test]
    fn six_slides_about_the_same_band_get_six_photos() {
        let saved: Value = serde_json::from_str(BEATLES).unwrap();
        let mut find = |service: PhotoService, words: &str, _: bool| {
            let there = &saved[words];
            Ok(match (service, there.is_null()) {
                (PhotoService::Commons, false) => read_commons(there),
                _ => Vec::new(),
            })
        };
        let slides: [(&str, &[&str]); 6] = [
            ("The Beatles in 1964", &["The Beatles 1964", "The Beatles"]),
            ("The Beatles in 1963", &["Beatles 1963", "The Beatles"]),
            (
                "The Beatles in the studio in 1965",
                &["The Beatles 1965", "The Beatles"],
            ),
            (
                "The Beatles on stage in 1965",
                &["The Beatles 1965", "The Beatles"],
            ),
            ("Sgt. Pepper, 1967", &["The Beatles 1967", "The Beatles"]),
            (
                "Four albums close the story, 1968",
                &["The Beatles 1968", "The Beatles"],
            ),
        ];
        let mut taken: Vec<Photo> = Vec::new();
        for (about, words) in slides {
            let wish = PhotoWish {
                searches: words.iter().map(|w| w.to_string()).collect(),
                real: true,
                about: about.to_owned(),
            };
            let found = gather(&wish, &mut find).unwrap().photos;
            for (i, a) in found.iter().enumerate() {
                assert!(!found[i + 1..].iter().any(|b| a.is_same(b)), "{}", a.title);
            }
            let free = |p: &&Photo| !taken.iter().any(|t| t.is_same(p));
            let new = found.iter().find(free).unwrap().clone();
            assert!(is_fitting(&new, &wish), "{about}: {}", new.id);
            taken.push(new);
        }
        assert_eq!(taken.len(), 6);
        // Each of the year its slide is about.
        for (photo, year) in taken
            .iter()
            .zip(["1964", "1963", "1965", "1965", "1967", "1968"])
        {
            let told = format!("{} {}", photo.id, photo.date);
            assert!(told.contains(year), "{year}: {told}");
        }
    }

    #[test]
    fn a_busy_service_is_no_empty_one() {
        let busy = r#"{"error": {"code": "cirrussearch-too-busy-error", "info": "Search is currently too busy."}}"#;
        assert!(is_busy(&serde_json::from_str(busy).unwrap()));
        assert!(!is_busy(&serde_json::from_str(REAL[0]).unwrap()));
    }

    /// "The Beatles 1968" once brought photos of Openverse only, and nobody
    /// was told that Commons had not answered.
    #[test]
    fn a_service_without_an_answer_is_named() {
        let wish = PhotoWish {
            searches: vec!["The Beatles 1968".to_owned(), "The Beatles".to_owned()],
            ..PhotoWish::default()
        };
        let openverse = read_openverse(&serde_json::from_str(REAL[1]).unwrap());
        let busy = Error::RateLimited { retry_after: None };
        let mut asked = Vec::new();
        let found = gather(&wish, &mut |service, words, _| {
            asked.push((service, words.to_owned()));
            match service {
                PhotoService::Commons => Err(busy.clone()),
                PhotoService::Openverse => Ok(openverse.clone()),
            }
        });
        let found = found.unwrap();
        assert_eq!(found.photos.len(), openverse.len());
        assert_eq!(found.silent, [(PhotoService::Commons, busy.clone())]);
        assert_eq!(asked.len(), 2, "{asked:?}");
        // Without any photo it is an error, not an empty list.
        let none = gather(&wish, &mut |_, _, _| Err(busy.clone()));
        assert_eq!(none.unwrap_err(), busy);
    }

    /// Six pictures at once use up the questions of a minute.
    #[test]
    fn nobody_waits_for_more_when_there_are_some() {
        let wish = PhotoWish {
            searches: vec!["The Beatles 1964".to_owned(), "The Beatles".to_owned()],
            ..PhotoWish::default()
        };
        let saved: Value = serde_json::from_str(BEATLES).unwrap();
        let all = ranked(read_commons(&saved["The Beatles"]), &wish);
        let busy = Error::RateLimited {
            retry_after: Some(50),
        };
        for (there, waits) in [(SOME, false), (SOME - 1, true)] {
            let mut patience = Vec::new();
            let found = gather(&wish, &mut |service, _, patient| {
                if service == PhotoService::Openverse {
                    return Ok(Vec::new());
                }
                patience.push(patient);
                match patience.len() {
                    1 => Ok(all[..there].to_vec()),
                    _ => Err(busy.clone()),
                }
            });
            let found = found.unwrap();
            assert_eq!(patience, [true, waits]);
            assert_eq!(found.photos.len(), there);
            assert_eq!(found.silent.is_empty(), !waits);
        }
    }

    #[test]
    fn few_photos_of_commons_are_joined_by_those_of_openverse() {
        let wish = PhotoWish {
            searches: vec!["Kathmandu".to_owned()],
            ..PhotoWish::default()
        };
        let commons = read_commons(&serde_json::from_str(REAL[0]).unwrap());
        let openverse = read_openverse(&serde_json::from_str(REAL[1]).unwrap());
        assert!(!commons.is_empty() && commons.len() < FEW);
        let found = gather(&wish, &mut |service, _, _| {
            Ok(match service {
                PhotoService::Commons => commons.clone(),
                PhotoService::Openverse => openverse.clone(),
            })
        });
        let photos = found.unwrap().photos;
        assert_eq!(photos.len(), commons.len() + openverse.len());
        assert_eq!(photos[0].service, PhotoService::Commons);
        let last = photos.last().map(|p| p.service);
        assert_eq!(last, Some(PhotoService::Openverse));
    }

    #[test]
    fn a_service_is_asked_again_only_when_that_may_help() {
        let limited = |retry_after| Error::RateLimited { retry_after };
        assert_eq!(pause(&limited(None), 0), Some(2));
        assert_eq!(pause(&limited(None), 3), None);
        assert_eq!(pause(&limited(Some(5)), 0), Some(5));
        // The minute may be used up again by the other pictures.
        assert_eq!(pause(&limited(Some(17)), 2), Some(17));
        assert_eq!(pause(&limited(Some(17)), 3), None);
        // The searches of a day are used up.
        assert_eq!(pause(&limited(Some(40_000)), 0), None);
        assert_eq!(pause(&Error::NoConnection, 0), Some(1));
        assert_eq!(pause(&Error::NoConnection, 1), None);
        assert_eq!(pause(&Error::Cancelled, 0), None);
    }

    #[test]
    fn nobody_waits_longer_than_is_allowed() {
        let cancel = AtomicBool::new(false);
        let mut asked = 0;
        let mut ask = || -> Result<(), Error> {
            asked += 1;
            Err(Error::RateLimited {
                retry_after: Some(1),
            })
        };
        assert!(patiently(0, &cancel, &mut ask).is_err());
        assert!(patiently(1, &cancel, &mut ask).is_err());
        assert_eq!(asked, 1 + 2);
        // Another failure does not wait at all then.
        let mut lost = || -> Result<(), Error> { Err(Error::NoConnection) };
        assert_eq!(patiently(0, &cancel, &mut lost), Err(Error::NoConnection));
    }

    #[test]
    fn another_size_comes_when_one_does_not_fit() {
        let all = ["large".to_owned(), "gone".to_owned(), "small".to_owned()];
        let mut bring = |url: &str| match url {
            "gone" => Err(Error::NoConnection),
            url => Ok(url.as_bytes().to_vec()),
        };
        let fits = |b: Vec<u8>| (b == b"small").then_some(b);
        let came = first_that_fits(&all, &mut bring, fits).unwrap();
        assert_eq!(came.as_deref(), Some(&b"small"[..]));
        // What came did not fit, or nothing came.
        assert_eq!(first_that_fits(&all[..2], &mut bring, fits), Ok(None));
        let failed = first_that_fits(&all[1..2], &mut bring, fits);
        assert_eq!(failed, Err(Error::NoConnection));
        let photo = &read_openverse(&serde_json::from_str(REAL[1]).unwrap())[0];
        let sizes = sizes(photo);
        assert_eq!(sizes.first(), Some(&photo.picture));
        assert_eq!(sizes.last(), Some(&photo.preview));
    }

    /// Commons gave 1920px- in place of 330px- on 2026-12-24.
    #[test]
    fn a_large_photo_comes_in_the_width_of_a_slide() {
        let saved: Value = serde_json::from_str(BEATLES).unwrap();
        let all = read_commons(&saved["The Beatles"]);
        let large = all.iter().find(|p| p.width > WIDTH).unwrap();
        let from = sizes(large);
        assert!(from[0].contains("/1920px-"), "{from:?}");
        assert_eq!(from[1], large.picture);
        assert!(from[2].contains("/960px-"), "{from:?}");
        // One that is smaller has no such address.
        let small = Photo {
            width: 800,
            ..large.clone()
        };
        assert_eq!(
            sizes(&small),
            [small.picture.clone(), small.preview.clone()]
        );
    }

    #[test]
    fn uploads_of_one_photo_are_the_same() {
        let all = [
            "File:Beatles ad 1965 just the beatles crop.jpg",
            "File:Beatles ad 1965 just the beatles crop 2.jpg",
            "Beatles ad 1965 just the Beatles (cropped)",
            "File:Beatles ad 1965 just the beatles restored.jpg",
        ];
        for title in all {
            assert_eq!(bare_title(title), "beatles ad 1965 just the beatles");
        }
        assert_ne!(
            bare_title("The Beatles 1963"),
            bare_title("The Beatles 1968")
        );
        assert_eq!(bare_title("Sgt. Pepper's Band"), "sgt pepper s band");
    }

    #[test]
    fn long_words_are_followed_by_the_name_alone() {
        let wish = |s: &[&str]| PhotoWish {
            searches: s.iter().map(|s| s.to_string()).collect(),
            ..PhotoWish::default()
        };
        assert_eq!(
            searches(&wish(&["The Beatles in the studio around 1965"])),
            ["The Beatles in the studio around 1965", "The Beatles"]
        );
        assert_eq!(searches(&wish(&["red apple"])), ["red apple"]);
        assert_eq!(
            searches(&wish(&["hands planting a tree", "tree"])),
            ["hands planting a tree", "tree"]
        );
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
