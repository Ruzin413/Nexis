//! Citations, the sources they name, and the list of those.

use std::rc::Rc;

use ed_model::doc::{CiteStyle, Person, Source, SourceDate, SourceKind};
use ed_ui::dialog::{Dialog, Form, Input, Row};
use ed_ui::theme::{self, rgb};
use gpui::{
    App, Context, Entity, IntoElement, ParentElement, SharedString, Styled, Window, div, px,
};

use super::DocumentView;

/// In the order of the ribbon and of the drop-down.
pub(super) const STYLES: [(CiteStyle, &str); 3] = [
    (CiteStyle::Apa, "APA"),
    (CiteStyle::Mla, "MLA"),
    (CiteStyle::Chicago, "Chicago (author, date)"),
];

/// What each kind of source is asked for beside its author, title and year:
/// the names of what it is part of and of its publisher.
struct Kind {
    kind: SourceKind,
    name: &'static str,
    within: &'static str,
    publisher: &'static str,
    has: &'static [&'static str],
}

const fn kind(
    kind: SourceKind,
    name: &'static str,
    within: &'static str,
    publisher: &'static str,
    has: &'static [&'static str],
) -> Kind {
    Kind {
        kind,
        name,
        within,
        publisher,
        has,
    }
}

const KINDS: [Kind; 10] = [
    kind(
        SourceKind::Book,
        "Book",
        "",
        "Publisher",
        &["editors", "edition", "volume", "city"],
    ),
    kind(
        SourceKind::BookSection,
        "Chapter of a book",
        "Book",
        "Publisher",
        &["editors", "edition", "pages", "city"],
    ),
    kind(
        SourceKind::JournalArticle,
        "Article in a journal",
        "Journal",
        "",
        &["volume", "issue", "pages", "doi"],
    ),
    kind(
        SourceKind::PeriodicalArticle,
        "Article in a newspaper or magazine",
        "Newspaper or magazine",
        "",
        &["date", "pages", "url"],
    ),
    kind(
        SourceKind::ConferencePaper,
        "Paper of a conference",
        "Conference",
        "Publisher",
        &["pages", "city", "doi"],
    ),
    kind(
        SourceKind::Report,
        "Report",
        "",
        "Institution",
        &["city", "url"],
    ),
    kind(
        SourceKind::WebPage,
        "Web page",
        "Website",
        "",
        &["date", "url", "accessed"],
    ),
    kind(SourceKind::Film, "Film", "", "Studio", &["url"]),
    kind(SourceKind::Interview, "Interview", "", "", &["date"]),
    kind(
        SourceKind::Misc,
        "Something else",
        "Part of",
        "Publisher",
        &["date", "pages", "city", "url"],
    ),
];

fn kind_of(form: &Form) -> usize {
    form.chosen("kind").unwrap_or(0).min(KINDS.len() - 1)
}

/// The source as the form says it; `old` is kept where it does not ask.
fn read(form: &Form, old: &Source) -> Source {
    let text = |id: &str| form.text(id).trim().to_string();
    let k = &KINDS[kind_of(form)];
    let has = |id: &str| k.has.contains(&id);
    let one = |id: &'static str| match has(id) {
        true => text(id),
        false => String::new(),
    };
    let mut new = old.clone();
    let same = matches!(
        (&old.kind, form.chosen("kind")),
        (SourceKind::Other(_), None)
    );
    if !same {
        new.kind = k.kind.clone();
    }
    match form.is_on("group") {
        true => (new.authors, new.group) = (Vec::new(), text("author")),
        false => (new.authors, new.group) = (Person::list(&text("author")), String::new()),
    }
    new.title = text("title");
    new.date.year = text("year");
    if has("date") {
        (new.date.month, new.date.day) = (text("month"), text("day"));
    } else {
        new.date = SourceDate::year(&new.date.year);
    }
    new.editors = Person::list(&one("editors"));
    new.within = match k.within {
        "" => String::new(),
        _ => text("within"),
    };
    new.publisher = match k.publisher {
        "" => String::new(),
        _ => text("publisher"),
    };
    new.edition = one("edition");
    new.volume = one("volume");
    new.issue = one("issue");
    new.pages = one("pages");
    new.city = one("city");
    new.url = one("url");
    new.doi = one("doi");
    new.accessed = match has("accessed") {
        true => SourceDate {
            year: text("seen-year"),
            month: text("seen-month"),
            day: text("seen-day"),
        },
        false => SourceDate::default(),
    };
    new
}

fn entries(view: &DocumentView) -> Vec<SharedString> {
    let Some(e) = view.word() else {
        return Vec::new();
    };
    let doc = e.doc();
    let all = doc.sources.iter();
    all.map(|s| doc.source_text(s).into()).collect()
}

type Then = Rc<dyn Fn(Source, &mut Window, &mut App)>;

fn asks(id: &'static str) -> impl Fn(&Form) -> bool {
    move |form| KINDS[kind_of(form)].has.contains(&id)
}

impl DocumentView {
    /// Asks for a source, new or with what `old` says, and shows how it will
    /// be listed.
    fn ask_source(
        view: &Entity<Self>,
        old: Option<Source>,
        then: Then,
        window: &mut Window,
        cx: &mut App,
    ) {
        let new = old.is_none();
        let old = old.unwrap_or_default();
        let at = KINDS.iter().position(|k| k.kind == old.kind);
        let who = match old.group.is_empty() {
            true => Person::text(&old.authors),
            false => old.group.clone(),
        };
        let text = |id, value: &str| Input::text(id, value.to_string());
        let small = |id, value: &str, hint: &'static str| {
            Input::text(id, value.to_string()).hint(hint).width(90.)
        };
        let mut rows = vec![
            Row::new("Kind", Input::pick("kind", KINDS.map(|k| k.name), at)),
            Row::new(
                "Author",
                text("author", &who).hint("Rai, Asha; Smith, John A."),
            ),
            Row::new(
                "",
                Input::check(
                    "group",
                    "An organization, not people",
                    !old.group.is_empty(),
                ),
            ),
            Row::new("Title", text("title", &old.title)),
        ];
        rows.push(
            Row::new(
                "Part of",
                text("within", &old.within).hint("The book, journal, website or conference"),
            )
            .when(|form| !KINDS[kind_of(form)].within.is_empty()),
        );
        let d = &old.date;
        rows.extend([
            Row::new("Year", small("year", &d.year, "2026")),
            Row::of(
                "Month and day",
                [
                    small("month", &d.month, "December"),
                    small("day", &d.day, "22"),
                ],
            )
            .when(asks("date")),
            Row::new("Editors", text("editors", &Person::text(&old.editors))).when(asks("editors")),
            Row::new(
                "Publisher",
                text("publisher", &old.publisher).hint("Or the institution or studio"),
            )
            .when(|form| !KINDS[kind_of(form)].publisher.is_empty()),
            Row::new("City", text("city", &old.city)).when(asks("city")),
            Row::new("Edition", small("edition", &old.edition, "2nd")).when(asks("edition")),
            Row::new("Volume", small("volume", &old.volume, "")).when(asks("volume")),
            Row::new("Issue", small("issue", &old.issue, "")).when(asks("issue")),
            Row::new("Pages", small("pages", &old.pages, "11-19")).when(asks("pages")),
            Row::new("Address", text("url", &old.url).hint("https://")).when(asks("url")),
            Row::new("DOI", text("doi", &old.doi).hint("10.1000/182")).when(asks("doi")),
        ]);
        let seen = &old.accessed;
        rows.push(
            Row::of(
                "Looked at on",
                [
                    small("seen-year", &seen.year, "2026"),
                    small("seen-month", &seen.month, "December"),
                    small("seen-day", &seen.day, "22"),
                ],
            )
            .when(asks("accessed")),
        );
        let (page, was) = (view.clone(), old.clone());
        rows.push(Row::heading("In the list of sources"));
        rows.push(Row::wide(Input::own(move |form, _, cx| {
            let source = read(form, &was);
            let shown = page.read(cx).word().map(|e| e.doc().source_text(&source));
            div()
                .min_h(px(34.))
                .text_color(rgb(theme::MUTED))
                .child(shown.unwrap_or_default())
                .into_any_element()
        })));
        let page = view.clone();
        Dialog::new(if new { "New Source" } else { "Edit Source" })
            .width(500.)
            .rows(rows)
            .confirm(if new { "Add" } else { "Save" })
            .on_ok(move |form, window, cx| {
                let mut source = read(form, &old);
                if source.title.is_empty() && source.authors.is_empty() && source.group.is_empty() {
                    return Err("Write the title or the author.".into());
                }
                if source.tag.is_empty() {
                    let tag = page
                        .read(cx)
                        .word()
                        .map(|e| e.doc().new_source_tag(&source));
                    source.tag = tag.unwrap_or_default();
                }
                then(source, window, cx);
                Ok(())
            })
            .open(window, cx);
    }

    fn cite(
        &mut self,
        new: Option<Source>,
        tags: &[String],
        pages: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut done = false;
        self.word_edit(window, cx, |e| {
            let sources = new.map(|s| {
                let mut all = e.doc().sources.clone();
                all.push(s);
                all
            });
            done = e.cite(sources, tags, pages);
        });
        done
    }

    pub(super) fn ask_citation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word() else { return };
        let here = e.citation_here();
        let doc = e.doc();
        let tags: Vec<String> = doc.sources.iter().map(|s| s.tag.clone()).collect();
        let view = cx.entity();
        let add = {
            let view = view.clone();
            move |window: &mut Window, cx: &mut App| {
                let page = view.clone();
                let then: Then = Rc::new(move |source, window, cx| {
                    let tag = source.tag.clone();
                    page.update(cx, |v, cx| v.cite(Some(source), &[tag], "", window, cx));
                });
                Self::ask_source(&view, None, then, window, cx);
            }
        };
        if tags.is_empty() {
            return window.defer(cx, add);
        }
        let place = |tag: &String| {
            let same = |t: &String| t.to_lowercase() == tag.to_lowercase();
            tags.iter().position(same)
        };
        let (cited, pages) = here.clone().unwrap_or_default();
        let first = cited.first().and_then(place).unwrap_or(0);
        let second = cited.get(1).and_then(place).map_or(0, |i| i + 1);
        // A third and more are kept as they are.
        let more: Vec<String> = cited.iter().skip(2).cloned().collect();
        let lines = entries(self);
        let mut others: Vec<SharedString> = vec!["No other".into()];
        others.extend(lines.iter().cloned());
        let changes = here.is_some();
        Dialog::new("Citation")
            .width(560.)
            .rows([
                Row::wide(Input::list("source", lines, first, 180.)),
                Row::new(
                    "Pages",
                    Input::text("pages", pages)
                        .hint("Such as 12 or 12-15")
                        .width(160.),
                ),
                Row::new("And also", Input::pick("other", others, second)),
            ])
            .button("New Source...", move |form, window, cx| {
                form.close(window, cx);
                let add = add.clone();
                window.defer(cx, add);
            })
            .confirm(if changes { "Change" } else { "Insert" })
            .on_ok(move |form, window, cx| {
                let at = |i: Option<usize>| i.and_then(|i| tags.get(i).cloned());
                let first = at(form.chosen("source"));
                let first = first.ok_or("Choose a source from the list.")?;
                let second = form.chosen("other").and_then(|i| i.checked_sub(1));
                let second = at(second).filter(|s| *s != first);
                let mut all = vec![first];
                all.extend(second);
                all.extend(more.iter().cloned());
                let pages = form.text("pages").trim().to_string();
                let done = view.update(cx, |v, cx| v.cite(None, &all, &pages, window, cx));
                match done {
                    true => Ok(()),
                    false => Err("Nothing can be cited here.".into()),
                }
            })
            .open(window, cx);
    }

    /// Changes the sources and lists them again in the dialog that shows
    /// them.
    fn change_sources(
        view: &Entity<Self>,
        form: &Entity<Form>,
        change: impl FnOnce(&mut Vec<Source>),
        window: &mut Window,
        cx: &mut App,
    ) {
        let lines = view.update(cx, |v, cx| {
            v.word_edit(window, cx, |e| {
                let mut all = e.doc().sources.clone();
                change(&mut all);
                e.set_sources(all, e.doc().cite_style);
            });
            entries(v)
        });
        form.update(cx, |form, cx| {
            form.set_options("sources", lines, None, cx);
            form.set_error(None, cx);
        });
    }

    pub(super) fn ask_sources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word() else { return };
        let style = STYLES.iter().position(|s| s.0 == e.doc().cite_style);
        let lines = entries(self);
        let view = cx.entity();
        let chosen = |form: &Form| form.chosen("sources").is_some();
        let (add, edit, delete) = (view.clone(), view.clone(), view.clone());
        Dialog::new("Sources")
            .width(600.)
            .rows([
                Row::new("Style", Input::pick("style", STYLES.map(|s| s.1), style)),
                Row::wide(Input::list("sources", lines, None, 220.)),
                Row::wides([
                    Input::button("new", "New...", move |_, window, cx| {
                        let (view, form) = (add.clone(), cx.entity());
                        let then: Then = Rc::new(move |s, window, cx| {
                            Self::change_sources(&view, &form, |all| all.push(s), window, cx);
                        });
                        let view = add.clone();
                        window.defer(cx, move |window, cx| {
                            Self::ask_source(&view, None, then, window, cx);
                        });
                    }),
                    Input::button("edit", "Edit...", move |form, window, cx| {
                        let at = form.chosen("sources");
                        let e = edit.read(cx).word();
                        let old = at.zip(e).and_then(|(i, e)| e.doc().sources.get(i).cloned());
                        let Some((i, old)) = at.zip(old) else { return };
                        let (view, form) = (edit.clone(), cx.entity());
                        let then: Then = Rc::new(move |s, window, cx| {
                            let change = |all: &mut Vec<Source>| {
                                if let Some(to) = all.get_mut(i) {
                                    *to = s;
                                }
                            };
                            Self::change_sources(&view, &form, change, window, cx);
                        });
                        let view = edit.clone();
                        window.defer(cx, move |window, cx| {
                            Self::ask_source(&view, Some(old), then, window, cx);
                        });
                    })
                    .enabled(chosen),
                    Input::button("delete", "Delete", move |form, window, cx| {
                        let Some(i) = form.chosen("sources") else {
                            return;
                        };
                        let used = delete.read(cx).word().is_some_and(|e| {
                            let s = e.doc().sources.get(i);
                            s.is_some_and(|s| e.doc().cites(&s.tag))
                        });
                        if used {
                            let why = "The text cites this source. Delete the citation first.";
                            return form.set_error(Some(why.into()), cx);
                        }
                        let (view, form) = (delete.clone(), cx.entity());
                        window.defer(cx, move |window, cx| {
                            let change = |all: &mut Vec<Source>| {
                                if i < all.len() {
                                    all.remove(i);
                                }
                            };
                            Self::change_sources(&view, &form, change, window, cx);
                        });
                    })
                    .enabled(chosen),
                ]),
                Row::note("Citations and the bibliography follow at once."),
            ])
            .on_change(move |form, id, window, cx| {
                if id != "style" {
                    return;
                }
                let at = form.chosen("style");
                let Some(at) = at else { return };
                let lines = view.update(cx, |v, cx| {
                    v.set_cite_style(at, window, cx);
                    entries(v)
                });
                form.set_options("sources", lines, None, cx);
            })
            .only_close()
            .open(window, cx);
    }

    pub(super) fn cite_style(&self) -> usize {
        let style = self.word().map(|e| e.doc().cite_style);
        let at = STYLES.iter().position(|s| Some(s.0) == style);
        at.unwrap_or(0)
    }

    /// By its place in [`STYLES`].
    pub(super) fn set_cite_style(&mut self, at: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some((style, _)) = STYLES.get(at) else {
            return;
        };
        self.word_edit(w, cx, |e| {
            e.set_sources(e.doc().sources.clone(), *style);
        });
    }

    pub(super) fn add_bibliography(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word() else { return };
        if e.doc().sources.is_empty() {
            Dialog::new("Bibliography")
                .rows([Row::note(
                    "There are no sources yet. Press Insert Citation where the text \
                     uses a book, an article or a web page; the bibliography then \
                     lists them.",
                )])
                .only_close()
                .open(window, cx);
            return;
        }
        let title = match (self.shows_devanagari(), e.doc().cite_style) {
            (true, _) => "सन्दर्भ सामग्री",
            (_, CiteStyle::Mla) => "Works Cited",
            _ => "References",
        };
        let mut done = false;
        self.word_edit(window, cx, |e| done = e.insert_bibliography(Some(title)));
        if !done {
            Dialog::new("Bibliography")
                .rows([Row::note(
                    "Put the caret into the text of the page first: the bibliography \
                     cannot stand in a table, a note or a header.",
                )])
                .only_close()
                .open(window, cx);
        }
    }
}
