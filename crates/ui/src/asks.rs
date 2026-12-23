//! Dialogs that several apps ask in the same way: a link, a date.

use std::rc::Rc;

use gpui::{App, Context, Entity, PathPromptOptions, SharedString, Window};

use crate::dialog::{Dialog, Form, Input, Row};

/// Where a link goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// A page of the web, or a file: `https://...`, `C:\\Papers\\a.docx`.
    Address(String),
    Mail {
        to: String,
        subject: String,
    },
    /// One of [`LinkAsk::places`].
    Place(usize),
}

impl Target {
    /// As files write it. `None` for a place.
    pub fn address(&self) -> Option<String> {
        match self {
            Target::Address(a) => Some(a.clone()),
            Target::Mail { to, subject } if subject.is_empty() => Some(format!("mailto:{to}")),
            Target::Mail { to, subject } => {
                Some(format!("mailto:{to}?subject={}", escaped(subject)))
            }
            Target::Place(_) => None,
        }
    }
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn unescaped(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let code = (bytes[i] == b'%')
            .then(|| text.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match code {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What the dialog for a link starts with.
#[derive(Clone, Default)]
pub struct LinkAsk {
    /// The words the link is on. `None`: a picture or several things are
    /// selected, whose words are not asked for.
    pub text: Option<String>,
    /// The address, when there is a link to change.
    pub address: String,
    /// Headings, bookmarks, slides or sheets to go to.
    pub places: Vec<SharedString>,
    pub place: Option<usize>,
    /// Shown when the mouse is on the link.
    pub tip: String,
}

/// The answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub text: Option<String>,
    pub target: Target,
    pub tip: String,
}

const WEB: usize = 0;
const FILE: usize = 1;
const PLACE: usize = 2;
const MAIL: usize = 3;

/// Completes what people leave out: "nexis.org" is a page, "a@b.np" an
/// address for mail.
fn complete(address: &str) -> Result<String, SharedString> {
    let address = address.trim();
    if address.is_empty() {
        return Err("Write where the link goes, such as nexis.example.com.".into());
    }
    if address.contains(char::is_whitespace) {
        return Err("The address of a page has no spaces in it.".into());
    }
    // "localhost:80" is a computer with a port, no scheme.
    let has_scheme = address.split_once(':').is_some_and(|(s, _)| {
        s.len() > 1 && s != "localhost" && s.bytes().all(|b| b.is_ascii_alphanumeric())
    });
    Ok(match has_scheme || address.starts_with('#') {
        true => address.into(),
        false => format!("https://{address}"),
    })
}

fn mail(address: &str) -> Option<(String, String)> {
    let rest = address.strip_prefix("mailto:")?;
    let (to, query) = rest.split_once('?').unwrap_or((rest, ""));
    let subject = query
        .split('&')
        .find_map(|p| p.strip_prefix("subject="))
        .map(unescaped);
    Some((unescaped(to), subject.unwrap_or_default()))
}

/// Which kind an address is.
fn kind(address: &str) -> usize {
    let drive = address.as_bytes().get(1) == Some(&b':');
    if address.starts_with("mailto:") {
        MAIL
    } else if drive || address.starts_with("\\\\") || address.starts_with("file:") {
        FILE
    } else {
        WEB
    }
}

type Remove = Rc<dyn Fn(&mut Window, &mut App)>;

/// Asks for a link. `on_ok` gets it; `remove`, for a link that is there
/// already, takes it away.
pub fn link(
    ask: LinkAsk,
    on_ok: impl Fn(Link, &mut Window, &mut App) + 'static,
    remove: Option<Remove>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Form> {
    let is = |kind: usize| move |form: &Form| form.chosen("kind") == Some(kind);
    let first = match ask.place {
        Some(_) => PLACE,
        None => kind(&ask.address),
    };
    let (to, subject) = mail(&ask.address).unwrap_or_default();
    let of = |kind: usize| match first == kind {
        true => ask.address.clone(),
        false => String::new(),
    };
    let has_text = ask.text.is_some();
    let mut rows = Vec::new();
    if let Some(text) = &ask.text {
        rows.push(Row::new(
            "Text",
            Input::text("text", text).hint("The address itself"),
        ));
    }
    rows.push(Row::new(
        "Goes to",
        Input::choice("kind", ["Web page", "File", "This file", "E-mail"], first),
    ));
    rows.extend([
        Row::new(
            "Address",
            Input::text("web", of(WEB)).hint("nexis.example.com"),
        )
        .when(is(WEB)),
        Row::of(
            "File",
            [
                Input::text("file", of(FILE)),
                Input::button("browse", "Browse", browse),
            ],
        )
        .when(is(FILE)),
        Row::new(
            "Place",
            Input::list("place", ask.places.clone(), ask.place, 200.),
        )
        .when(is(PLACE)),
        Row::new("To", Input::text("to", to).hint("name@example.com")).when(is(MAIL)),
        Row::new("Subject", Input::text("subject", subject)).when(is(MAIL)),
        Row::new(
            "Hint",
            Input::text("tip", &*ask.tip).hint("Shown when the mouse is on the link"),
        ),
    ]);
    let old = !ask.address.is_empty() || ask.place.is_some();
    let mut dialog = Dialog::new(if old { "Edit Link" } else { "Insert Link" })
        .rows(rows)
        .width(480.)
        .confirm(if old { "Change" } else { "Insert" })
        .on_ok(move |form, window, cx| {
            let target = answer(
                form.chosen("kind").unwrap_or(WEB),
                [
                    form.text("web"),
                    form.text("file"),
                    form.text("to"),
                    form.text("subject"),
                ],
                form.chosen("place"),
            )?;
            let text = has_text.then(|| form.text("text").to_owned());
            let tip = form.text("tip").to_owned();
            on_ok(Link { text, target, tip }, window, cx);
            Ok(())
        });
    if let Some(remove) = remove {
        dialog = dialog.button("Remove Link", move |form, window, cx| {
            remove(window, cx);
            form.close(window, cx);
        });
    }
    let form = dialog.open(window, cx);
    form.update(cx, |form, cx| {
        // The words are there mostly: the address is what is missing.
        let id = ["web", "file", "place", "to"][match first {
            WEB => 0,
            FILE => 1,
            PLACE => 2,
            _ => 3,
        }];
        form.focus_on(id, window, cx);
    });
    form
}

fn answer(
    kind: usize,
    [web, file, to, subject]: [&str; 4],
    place: Option<usize>,
) -> Result<Target, SharedString> {
    match kind {
        FILE if file.trim().is_empty() => Err("Choose the file the link opens.".into()),
        FILE => Ok(Target::Address(file.trim().trim_matches('"').into())),
        PLACE => place
            .map(Target::Place)
            .ok_or_else(|| "Choose the place the link goes to.".into()),
        MAIL => {
            let to = to.trim().trim_start_matches("mailto:");
            let right = to
                .split_once('@')
                .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty())
                && !to.contains(char::is_whitespace);
            match right {
                true => Ok(Target::Mail {
                    to: to.into(),
                    subject: subject.trim().into(),
                }),
                false => Err("Write the e-mail address, such as name@example.com.".into()),
            }
        }
        // An address for mail typed as a page is what it looks like.
        _ if web.contains('@') && !web.contains([':', '/']) => {
            answer(MAIL, ["", "", web, ""], None)
        }
        _ => complete(web).map(Target::Address),
    }
}

/// Asks for a file, for the field "file".
pub fn browse(_: &mut Form, window: &mut Window, cx: &mut Context<Form>) {
    let paths = crate::outside::pick(
        PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        },
        cx,
    );
    cx.spawn_in(window, async move |form, cx| {
        if let Some(paths) = paths.await
            && let Some(path) = paths.first()
        {
            let path = path.display().to_string();
            let _ = form.update(cx, |form, cx| form.set_text("file", &path, cx));
        }
    })
    .detach();
}

/// A date and time to put in: the ways to write it, in English and in Nepali.
/// `on_ok` gets the place of the way, whether it is a Nepali one, and whether
/// it goes with the clock.
pub fn date(
    english: Vec<SharedString>,
    nepali: Vec<SharedString>,
    in_nepali: bool,
    on_ok: impl Fn(usize, bool, bool, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Form> {
    let first = match in_nepali {
        true => nepali.clone(),
        false => english.clone(),
    };
    Dialog::new("Date & Time")
        .width(400.)
        .rows([
            Row::new(
                "Language",
                Input::choice("language", ["English", "नेपाली"], usize::from(in_nepali)),
            ),
            Row::wide(Input::list("format", first, 0, 230.)),
            Row::wide(Input::check(
                "follow",
                "Always show today when the file is opened",
                false,
            )),
        ])
        .confirm("Insert")
        .on_change(move |form, changed, _, cx| {
            if changed == "language" {
                let at = form.chosen("format");
                let to = match form.chosen("language") {
                    Some(1) => nepali.clone(),
                    _ => english.clone(),
                };
                form.set_options("format", to, at, cx);
            }
        })
        .on_ok(move |form, window, cx| {
            let Some(format) = form.chosen("format") else {
                return Err("Choose how the date is written.".into());
            };
            let nepali = form.chosen("language") == Some(1);
            on_ok(format, nepali, form.is_on("follow"), window, cx);
            Ok(())
        })
        .open(window, cx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn web(text: &str) -> Result<Target, SharedString> {
        answer(WEB, [text, "", "", ""], None)
    }

    #[test]
    fn what_people_leave_out_is_completed() {
        let page = |a: &str| Ok(Target::Address(a.into()));
        assert_eq!(
            web(" nexis.example.com/a "),
            page("https://nexis.example.com/a")
        );
        assert_eq!(web("http://a.np"), page("http://a.np"));
        assert_eq!(web("localhost:80/x"), page("https://localhost:80/x"));
        assert_eq!(web("tel:12"), page("tel:12"));
        assert_eq!(web("#part"), page("#part"));
        let to = |to: &str| Target::Mail {
            to: to.into(),
            subject: String::new(),
        };
        assert_eq!(web("ram@example.com"), Ok(to("ram@example.com")));
        assert!(web("two words").is_err() && web("").is_err());
        assert!(answer(MAIL, ["", "", "ram", ""], None).is_err());
        assert!(answer(PLACE, [""; 4], None).is_err());
    }

    #[test]
    fn a_letter_keeps_its_subject() {
        let target = Target::Mail {
            to: "a@b.np".into(),
            subject: "नमस्ते & hello".into(),
        };
        let address = target.address().unwrap();
        assert!(address.is_ascii() && !address.contains(' '), "{address}");
        assert_eq!(
            mail(&address),
            Some(("a@b.np".into(), "नमस्ते & hello".into()))
        );
        assert_eq!(kind(&address), MAIL);
        assert_eq!(unescaped("100%"), "100%");
        assert_eq!(unescaped("%é"), "%é");
        assert_eq!(kind("C:\\a.docx"), FILE);
        assert_eq!(kind("https://a"), WEB);
    }
}
