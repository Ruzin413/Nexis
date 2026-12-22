//! Citations in the text (`CITATION` fields) and the list of sources
//! (`BIBLIOGRAPHY`), written as APA (7th edition), MLA (9th) or Chicago
//! (17th, author and date).

use super::*;

/// Text with the parts in italics between `*`, which no source keeps.
type Styled = String;

fn clean(s: &str) -> String {
    let words = s.split(|c: char| c.is_whitespace() || c.is_control() || c == OBJECT);
    let words: Vec<&str> = words.filter(|w| !w.is_empty()).collect();
    // The star is ours, see `Styled`.
    words.join(" ").replace('*', "\u{2217}")
}

fn italic(s: &str) -> Styled {
    match clean(s) {
        s if s.is_empty() => s,
        s => format!("*{s}*"),
    }
}

fn is_devanagari(c: char) -> bool {
    ('\u{900}'..='\u{97F}').contains(&c)
}

/// The first letter of a name with a dot, `A.` or `प्र.`.
fn initial(name: &str) -> Option<String> {
    let mut chars = name.trim().chars().peekable();
    let first = chars.next().filter(|c| c.is_alphanumeric())?;
    let mut out: String = first.to_uppercase().collect();
    if is_devanagari(first) {
        let sign = |c: char| matches!(c, '\u{900}'..='\u{903}' | '\u{93A}'..='\u{94F}' | '\u{962}' | '\u{963}');
        while let Some(c) = chars.next_if(|c| sign(*c)) {
            out.push(c);
            // A consonant without its vowel is one letter with the next.
            if c == '\u{94D}' {
                out.extend(chars.next_if(|c| is_devanagari(*c)));
            }
        }
    }
    out.push('.');
    Some(out)
}

fn initials(p: &Person) -> String {
    let words = p.first.split(['-', ' ']).chain(p.middle.split(['-', ' ']));
    let all: Vec<String> = words.filter_map(initial).collect();
    all.join(" ")
}

/// `Rai, Asha Devi`.
fn turned(p: &Person) -> String {
    let given = clean(&format!("{} {}", p.first, p.middle));
    match given.is_empty() {
        true => clean(&p.last),
        false => format!("{}, {given}", clean(&p.last)),
    }
}

/// `Asha Devi Rai`.
fn straight(p: &Person) -> String {
    clean(&format!("{} {} {}", p.first, p.middle, p.last))
}

/// `Rai, A. D.`.
fn short(p: &Person) -> String {
    match initials(p) {
        i if i.is_empty() => clean(&p.last),
        i => format!("{}, {i}", clean(&p.last)),
    }
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// The name of a month given as a number; other words stay.
fn month(m: &str) -> String {
    let m = clean(m);
    let n = m.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
    let name = n.and_then(|n| MONTHS.get(n));
    name.map_or(m, |n| n.to_string())
}

/// `May 4`.
fn month_day(d: &SourceDate) -> String {
    clean(&format!("{} {}", month(&d.month), d.day))
}

/// `4 May 2020`, with the month as MLA shortens it.
fn day_first(d: &SourceDate) -> String {
    let m = month(&d.month);
    let m = match MONTHS.contains(&&*m) && m.len() > 4 {
        true if m == "September" => "Sept.".into(),
        true => format!("{}.", &m[..3]),
        false => m,
    };
    clean(&format!("{} {m} {}", d.day, d.year))
}

/// `May 4, 2020`.
fn month_first(d: &SourceDate) -> String {
    match (month_day(d), clean(&d.year)) {
        (md, y) if md.is_empty() => y,
        (md, y) if y.is_empty() => md,
        (md, y) => format!("{md}, {y}"),
    }
}

/// A sentence: `s` and a full stop, unless it ends with one.
fn stop(s: &str) -> String {
    let end = s.trim_end_matches(['*', '\u{201D}']);
    match end.ends_with(['.', '?', '!', '।']) || s.is_empty() {
        true => s.to_string(),
        false if s.ends_with('\u{201D}') => format!("{}.\u{201D}", s.trim_end_matches('\u{201D}')),
        false => format!("{s}."),
    }
}

fn joined(parts: &[String], by: &str) -> String {
    let parts: Vec<&str> = parts
        .iter()
        .map(|p| p.as_str())
        .filter(|p| !p.is_empty())
        .collect();
    parts.join(by)
}

/// `45-67` with the dash between numbers.
fn page_range(pages: &str) -> String {
    let p = clean(pages).replace("--", "-").replace(" - ", "-");
    p.replace('-', "\u{2013}")
}

fn several(pages: &str) -> bool {
    pages.contains(['-', '\u{2013}', ','])
}

/// `2nd` of `2`; what is no plain number stays.
fn ordinal(edition: &str) -> String {
    let e = clean(edition);
    let Ok(n) = e.parse::<u32>() else {
        let e = e.trim_end_matches(" edition").trim_end_matches(" ed.");
        return e.trim_end_matches(" ed").to_string();
    };
    let end = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{end}")
}

fn link(s: &Source) -> String {
    let doi = clean(&s.doi);
    match doi
        .trim_start_matches("https://doi.org/")
        .trim_start_matches("doi:")
        .trim()
    {
        "" => clean(&s.url),
        doi => format!("https://doi.org/{doi}"),
    }
}

/// Whether the title is that of a whole work, and so in italics.
fn whole(kind: &SourceKind) -> bool {
    !matches!(
        kind,
        SourceKind::BookSection
            | SourceKind::JournalArticle
            | SourceKind::PeriodicalArticle
            | SourceKind::ConferencePaper
    )
}

/// The authors at the start of an entry, without a full stop of their own.
fn heading_authors(s: &Source, style: CiteStyle) -> String {
    let people = match s.authors.is_empty() {
        false => &s.authors,
        true if !s.group.trim().is_empty() => return clean(&s.group),
        true => &s.editors,
    };
    let Some((last, others)) = people.split_last() else {
        return String::new();
    };
    let edited = s.authors.is_empty();
    let names = match style {
        CiteStyle::Apa => {
            let names: Vec<String> = others.iter().map(short).collect();
            match names.len() {
                0 => short(last),
                // More than twenty: the first nineteen and the last.
                20.. => format!("{}, . . . {}", names[..19].join(", "), short(last)),
                _ => format!("{}, & {}", names.join(", "), short(last)),
            }
        }
        CiteStyle::Mla => match others {
            [] => turned(last),
            [first] => format!("{}, and {}", turned(first), straight(last)),
            [first, ..] => format!("{}, et al.", turned(first)),
        },
        CiteStyle::Chicago => match others {
            [] => turned(last),
            // More than ten: the first seven.
            [first, rest @ ..] if rest.len() > 8 => {
                let rest: Vec<String> = rest[..6].iter().map(straight).collect();
                format!("{}, {}, et al.", turned(first), rest.join(", "))
            }
            [first, rest @ ..] => {
                let mut names = vec![turned(first)];
                names.extend(rest.iter().map(straight));
                format!("{}, and {}", names.join(", "), straight(last))
            }
        },
    };
    match (edited, style) {
        (false, _) => names,
        (true, CiteStyle::Apa) if others.is_empty() => format!("{names} (Ed.)"),
        (true, CiteStyle::Apa) => format!("{names} (Eds.)"),
        (true, CiteStyle::Mla) if others.is_empty() => format!("{names}, editor"),
        (true, CiteStyle::Mla) => format!("{names}, editors"),
        (true, CiteStyle::Chicago) if others.is_empty() => format!("{names}, ed"),
        (true, CiteStyle::Chicago) => format!("{names}, eds"),
    }
}

/// The names in a citation: `Rai`, `Rai and Smith`, `Rai et al.`.
fn cited_authors(s: &Source, style: CiteStyle) -> String {
    let people = if s.authors.is_empty() && s.group.trim().is_empty() {
        &s.editors
    } else {
        &s.authors
    };
    let last = |p: &Person| match clean(&p.last) {
        l if l.is_empty() => clean(&p.first),
        l => l,
    };
    match people.as_slice() {
        [] if !s.group.trim().is_empty() => clean(&s.group),
        [] => {
            // The first words of the title stand for the author.
            let title = clean(&s.title);
            let words: Vec<&str> = title.split(' ').collect();
            let words = words[..words.len().min(4)].join(" ");
            let words = words.trim_end_matches([',', ':', '.', ';']);
            match whole(&s.kind) && s.kind != SourceKind::WebPage || words.is_empty() {
                true => italic(words),
                false => format!("\u{201C}{words}\u{201D}"),
            }
        }
        [a] => last(a),
        [a, b] if style == CiteStyle::Apa => format!("{} & {}", last(a), last(b)),
        [a, b] => format!("{} and {}", last(a), last(b)),
        [a, b, c] if style == CiteStyle::Chicago => {
            format!("{}, {}, and {}", last(a), last(b), last(c))
        }
        [a, ..] => format!("{} et al.", last(a)),
    }
}

fn editors_after(s: &Source, style: CiteStyle) -> String {
    // They stand at the start of the entry when there is no author.
    if s.editors.is_empty() || (s.authors.is_empty() && s.group.trim().is_empty()) {
        return String::new();
    }
    let names: Vec<String> = match style {
        CiteStyle::Apa => s
            .editors
            .iter()
            .map(|p| clean(&format!("{} {}", initials(p), p.last)))
            .collect(),
        _ => s.editors.iter().map(straight).collect(),
    };
    let and = if style == CiteStyle::Apa { "&" } else { "and" };
    let names = match names.as_slice() {
        [one] => one.clone(),
        [a, b] => format!("{a} {and} {b}"),
        [first, ..] if style == CiteStyle::Mla => format!("{first} et al."),
        [others @ .., last] => format!("{}, {and} {last}", others.join(", ")),
        [] => String::new(),
    };
    let one = s.editors.len() == 1;
    match style {
        CiteStyle::Apa => format!("{names} ({})", if one { "Ed." } else { "Eds." }),
        CiteStyle::Mla | CiteStyle::Chicago => format!("edited by {names}"),
    }
}

/// `year` is that of the source, with the letter that tells two apart.
fn apa(s: &Source, year: &str) -> Styled {
    let who = heading_authors(s, CiteStyle::Apa);
    let exact = matches!(
        s.kind,
        SourceKind::WebPage | SourceKind::PeriodicalArticle | SourceKind::Interview
    );
    let when = match month_day(&s.date) {
        md if exact && !md.is_empty() && year != "n.d." => format!("({year}, {md})."),
        _ => format!("({year})."),
    };
    let edition = match ordinal(&s.edition) {
        e if e.is_empty() => e,
        e => format!("{e} ed."),
    };
    let volume = match clean(&s.volume) {
        v if v.is_empty() => v,
        v => format!("Vol. {v}"),
    };
    let pages = page_range(&s.pages);
    let pp = match (pages.is_empty(), several(&pages)) {
        (true, _) => String::new(),
        (_, true) => format!("pp. {pages}"),
        (_, false) => format!("p. {pages}"),
    };
    let around = |parts: &[String]| match joined(parts, ", ") {
        p if p.is_empty() => p,
        p => format!(" ({p})"),
    };
    let title = match whole(&s.kind) {
        true => italic(&s.title),
        false => clean(&s.title),
    };
    let mut out = Vec::new();
    let title = match s.kind {
        SourceKind::Book => stop(&format!(
            "{title}{}",
            around(&[edition.clone(), volume.clone()])
        )),
        SourceKind::Film => stop(&format!("{title} [Film]")),
        SourceKind::Interview => stop(&format!("{title} [Interview]")),
        _ => stop(&title),
    };
    match who.is_empty() {
        true => out.extend([title, when]),
        false => out.extend([stop(&who), when, title]),
    }
    match s.kind {
        SourceKind::JournalArticle | SourceKind::PeriodicalArticle => {
            let issue = match clean(&s.issue) {
                i if i.is_empty() => i,
                i => format!("({i})"),
            };
            let number = format!("{}{issue}", italic(&s.volume));
            out.push(stop(&joined(&[italic(&s.within), number, pages], ", ")));
        }
        SourceKind::BookSection | SourceKind::ConferencePaper => {
            let editors = editors_after(s, CiteStyle::Apa);
            let within = format!("{}{}", italic(&s.within), around(&[edition, volume, pp]));
            let within = joined(&[editors, within], ", ");
            if !within.is_empty() {
                out.push(stop(&format!("In {within}")));
            }
            out.push(stop(&clean(&s.publisher)));
        }
        SourceKind::WebPage => {
            // The site is not said again when it is the author.
            let site = clean(&s.within);
            if site != who {
                out.push(stop(&site));
            }
        }
        _ => {
            let publisher = clean(&s.publisher);
            if publisher != who {
                out.push(stop(&publisher));
            }
        }
    }
    out.push(link(s));
    joined(&out, " ")
}

fn mla(s: &Source) -> Styled {
    let mut out = vec![stop(&heading_authors(s, CiteStyle::Mla))];
    out.push(match whole(&s.kind) && s.kind != SourceKind::WebPage {
        true => stop(&italic(&s.title)),
        false if s.title.trim().is_empty() => String::new(),
        false => stop(&format!("\u{201C}{}\u{201D}", clean(&s.title))),
    });
    let pages = page_range(&s.pages);
    let edition = match ordinal(&s.edition) {
        e if e.is_empty() => e,
        e => format!("{e} ed."),
    };
    let with = |word: &str, v: &str| match clean(v) {
        v if v.is_empty() => v,
        v => format!("{word} {v}"),
    };
    let date = match s.kind {
        SourceKind::WebPage | SourceKind::PeriodicalArticle | SourceKind::Interview => {
            day_first(&s.date)
        }
        _ => clean(&s.date.year),
    };
    let publisher = clean(&s.publisher);
    let publisher = if publisher == clean(&s.group) {
        String::new()
    } else {
        publisher
    };
    let address = link(s);
    let address = match s.doi.trim().is_empty() {
        true => address
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .to_string(),
        false => address,
    };
    let rest = joined(
        &[
            italic(&s.within),
            editors_after(s, CiteStyle::Mla),
            edition,
            with("vol.", &s.volume),
            with("no.", &s.issue),
            publisher,
            date,
            match (pages.is_empty(), several(&pages)) {
                (true, _) => String::new(),
                (_, true) => format!("pp. {pages}"),
                (_, false) => format!("p. {pages}"),
            },
            address,
        ],
        ", ",
    );
    out.push(stop(&rest));
    if s.kind == SourceKind::WebPage {
        out.push(match day_first(&s.accessed) {
            d if d.is_empty() => d,
            d => stop(&format!("Accessed {d}")),
        });
    }
    joined(&out, " ")
}

fn chicago(s: &Source, year: &str) -> Styled {
    let who = heading_authors(s, CiteStyle::Chicago);
    let title = match whole(&s.kind) && s.kind != SourceKind::WebPage {
        true => italic(&s.title),
        false if s.title.trim().is_empty() => String::new(),
        false => format!("\u{201C}{}\u{201D}", clean(&s.title)),
    };
    let year = stop(year);
    let mut out = match who.is_empty() {
        true => vec![stop(&title), year],
        false => vec![stop(&who), year, stop(&title)],
    };
    let pages = page_range(&s.pages);
    let edition = match ordinal(&s.edition) {
        e if e.is_empty() => e,
        e => format!("{e} ed."),
    };
    let place = joined(&[clean(&s.city), clean(&s.publisher)], ": ");
    match s.kind {
        SourceKind::JournalArticle => {
            let mut at = joined(&[italic(&s.within), clean(&s.volume)], " ");
            let issue = clean(&s.issue);
            if !issue.is_empty() {
                at = format!("{at} ({issue})");
            }
            out.push(stop(&joined(&[at, pages], ": ")));
        }
        SourceKind::PeriodicalArticle => {
            out.push(stop(&joined(
                &[italic(&s.within), month_day(&s.date), pages],
                ", ",
            )));
        }
        SourceKind::BookSection | SourceKind::ConferencePaper => {
            let within = joined(
                &[
                    italic(&s.within),
                    editors_after(s, CiteStyle::Chicago),
                    pages,
                ],
                ", ",
            );
            if !within.is_empty() {
                out.push(stop(&format!("In {within}")));
            }
            out.extend([edition, stop(&place)]);
        }
        SourceKind::WebPage => {
            out.push(stop(&clean(&s.within)));
            let date = month_first(&s.date);
            let seen = month_first(&s.accessed);
            out.push(match (month_day(&s.date).is_empty(), seen.is_empty()) {
                (false, _) => stop(&date),
                (true, false) => stop(&format!("Accessed {seen}")),
                (true, true) => String::new(),
            });
        }
        _ => {
            let editors = editors_after(s, CiteStyle::Chicago);
            let mut chars = editors.chars();
            let first = chars.next().map(|c| c.to_uppercase().to_string());
            out.push(stop(&format!(
                "{}{}",
                first.unwrap_or_default(),
                chars.as_str()
            )));
            out.extend([edition, stop(&place)]);
        }
    }
    out.push(stop(&link(s)));
    joined(&out, " ")
}

/// The parts of `s` with whether they are in italics.
fn pieces(s: &str) -> impl Iterator<Item = (&str, bool)> {
    let all = s.split('*').enumerate();
    all.map(|(i, part)| (part, i % 2 == 1))
        .filter(|p| !p.0.is_empty())
}

fn rich(s: &str) -> RichText {
    let mut out = RichText::default();
    for (part, slanted) in pieces(s) {
        let format = CharFormat {
            italic: slanted.then_some(true),
            italic_cs: slanted.then_some(true),
            ..CharFormat::default()
        };
        out.push_str(part, format);
    }
    out
}

/// The year of every source, with a letter where one author has several.
fn years(sources: &[&Source], style: CiteStyle) -> HashMap<String, String> {
    let mut groups: HashMap<(String, String), Vec<&Source>> = HashMap::new();
    for s in sources {
        let key = (heading_authors(s, style), clean(&s.date.year));
        groups.entry(key).or_default().push(s);
    }
    let mut out = HashMap::new();
    for ((who, year), mut all) in groups {
        all.sort_by_key(|s| clean(&s.title).to_lowercase());
        let apart = all.len() > 1 && !who.is_empty() && style != CiteStyle::Mla;
        for (i, s) in all.iter().enumerate() {
            let known = if year.is_empty() {
                "n.d.".to_string()
            } else {
                year.clone()
            };
            let letter = char::from(b'a' + (i % 26) as u8);
            let shown = match (apart, year.is_empty()) {
                (false, _) => known,
                (true, false) => format!("{known}{letter}"),
                (true, true) => format!("{known}-{letter}"),
            };
            out.insert(s.tag.to_lowercase(), shown);
        }
    }
    out
}

/// One source in a citation, and what is said about it there.
struct Cited<'a> {
    source: &'a Source,
    pages: Option<String>,
    volume: Option<String>,
    before: String,
    after: String,
    no_author: bool,
    no_year: bool,
}

/// The sources of a `CITATION` code. `None` if one of them is not known.
fn cited<'a>(doc: &'a Doc, args: &FieldArgs) -> Option<Vec<Cited<'a>>> {
    let new = |tag: &str| {
        Some(Cited {
            source: doc.source(tag)?,
            pages: None,
            volume: None,
            before: String::new(),
            after: String::new(),
            no_author: false,
            no_year: false,
        })
    };
    let mut out = vec![new(args.words.first()?)?];
    for (c, value) in &args.switches {
        let now = out.last_mut()?;
        let text = || Some(value.clone()).filter(|v| !v.trim().is_empty());
        match c {
            'm' => out.push(new(value)?),
            'p' => now.pages = text(),
            'v' => now.volume = text(),
            'f' => now.before = value.clone(),
            's' => now.after = value.clone(),
            'n' => now.no_author = true,
            'y' => now.no_year = true,
            _ => {}
        }
    }
    Some(out)
}

fn one_citation(c: &Cited, style: CiteStyle, years: &HashMap<String, String>) -> Styled {
    let who = match c.no_author {
        true => String::new(),
        false => cited_authors(c.source, style),
    };
    let year = match c.no_year {
        true => "",
        false => years
            .get(&c.source.tag.to_lowercase())
            .map_or("n.d.", |y| y),
    };
    let pages = c.pages.as_deref().map(page_range).unwrap_or_default();
    let volume = c.volume.as_deref().map(clean).unwrap_or_default();
    let text = match style {
        CiteStyle::Apa => {
            let pages = match pages.as_str() {
                "" => String::new(),
                p if several(p) => format!("pp. {p}"),
                p => format!("p. {p}"),
            };
            let volume = match volume.is_empty() {
                true => volume,
                false => format!("Vol. {volume}"),
            };
            joined(&[who, year.into(), volume, pages], ", ")
        }
        CiteStyle::Mla => {
            let at = joined(&[volume, pages], ": ");
            joined(&[who, at], " ")
        }
        CiteStyle::Chicago => {
            let at = joined(&[volume, pages], ":");
            joined(&[joined(&[who, year.into()], " "), at], ", ")
        }
    };
    let (before, after) = (c.before.replace('*', ""), c.after.replace('*', ""));
    format!("{before}{text}{after}")
}

impl Doc {
    /// The code of a citation of these sources; `pages` belongs to the last.
    pub fn citation_code(tags: &[String], pages: &str) -> String {
        let mut code = String::from("CITATION");
        for (i, tag) in tags.iter().enumerate() {
            code.push_str(if i > 0 { " \\m " } else { " " });
            code.push_str(tag);
        }
        let pages = pages.replace(['"', '\\'], "");
        if !pages.trim().is_empty() {
            code.push_str(&format!(" \\p \"{}\"", pages.trim()));
        }
        code + " \\l 1033"
    }

    /// The tags of the sources that the code of a citation names, and the
    /// pages.
    pub fn cited_by(code: &str) -> (Vec<String>, String) {
        let args = FieldArgs::parse(code);
        let of = |c: char| args.switches.iter().filter(move |s| s.0 == c);
        let mut tags: Vec<String> = args.words.iter().take(1).cloned().collect();
        tags.extend(of('m').map(|s| s.1.clone()));
        let pages = of('p').next_back().map(|s| s.1.clone());
        (tags, pages.unwrap_or_default())
    }

    /// The sources that the text cites, by tag in lower case.
    fn cited_tags(&self, fields: &[Field]) -> HashSet<String> {
        let mut out = HashSet::new();
        for f in fields.iter().filter(|f| f.name() == "CITATION") {
            let args = f.args();
            let more = args.switches.iter().filter(|s| s.0 == 'm').map(|s| &s.1);
            out.extend(
                args.words
                    .iter()
                    .take(1)
                    .chain(more)
                    .map(|t| t.to_lowercase()),
            );
        }
        out
    }

    /// Whether the text cites a source.
    pub fn cites(&self, tag: &str) -> bool {
        self.cited_tags(&self.fields())
            .contains(&tag.to_lowercase())
    }

    fn citation(&self, args: &FieldArgs, years: &HashMap<String, String>) -> Option<Styled> {
        let all = cited(self, args)?;
        let all: Vec<String> = all
            .iter()
            .map(|c| one_citation(c, self.cite_style, years))
            .collect();
        Some(format!("({})", all.join("; ")))
    }

    /// What a citation with this code reads, without its looks. `None` when
    /// it names a source that the document does not know.
    pub fn citation_text(&self, code: &str) -> Option<String> {
        let all: Vec<&Source> = self.sources.iter().collect();
        let text = self.citation(&FieldArgs::parse(code), &years(&all, self.cite_style))?;
        Some(text.replace('*', ""))
    }

    /// The entry of a source in the list, without its looks.
    pub fn source_text(&self, s: &Source) -> String {
        let year = match clean(&s.date.year) {
            y if y.is_empty() => "n.d.".into(),
            y => y,
        };
        self.entry(s, &year).replace('*', "")
    }

    fn entry(&self, s: &Source, year: &str) -> Styled {
        match self.cite_style {
            CiteStyle::Apa => apa(s, year),
            CiteStyle::Mla => mla(s),
            CiteStyle::Chicago => chicago(s, year),
        }
    }

    /// The list of all sources, or of those that the text cites.
    fn bibliography(&self, ops: &mut Vec<DocOp>) -> FieldLines {
        let mut all: Vec<&Source> = self.sources.iter().collect();
        let years = years(&all, self.cite_style);
        let style = self.need_style("Bibliography", ops);
        let key = |s: &Source| {
            let entry = self.entry(s, years.get(&s.tag.to_lowercase()).map_or("", |y| y));
            let plain = entry.replace(['*', '\u{201C}'], "").to_lowercase();
            // Titles are sorted without their article.
            let word = ["the ", "a ", "an "];
            let word = word.iter().find_map(|w| plain.strip_prefix(w));
            match s.authors.is_empty() && s.group.is_empty() && s.editors.is_empty() {
                true => word.unwrap_or(&plain).to_string(),
                false => plain,
            }
        };
        all.sort_by_cached_key(|s| key(s));
        if all.is_empty() {
            let text = "There are no sources in this document yet.";
            let text = RichText::plain(text, CharFormat::default());
            return vec![(ParaFormat::default(), text)];
        }
        let line = |s: &Source| {
            let year = years.get(&s.tag.to_lowercase()).map_or("n.d.", |y| y);
            let format = ParaFormat {
                style: style.clone(),
                ..ParaFormat::default()
            };
            (format, rich(&self.entry(s, year)))
        };
        all.into_iter().map(line).collect()
    }

    /// Puts the list of sources after a block of the body, or at its start.
    pub fn insert_bibliography(
        &mut self,
        after: Option<BlockId>,
        title: Option<&str>,
    ) -> Result<(BlockId, Vec<DocOp>), DocError> {
        if let Some(b) = after
            && self.parent(b) != Some(Container::Body)
        {
            return Err(DocError::NotInContainer(b));
        }
        let mut ops = Vec::new();
        let lines = self.bibliography(&mut ops);
        let blocks = self.field_blocks(title, "BIBLIOGRAPHY \\l 1033", lines, &mut ops);
        let first = blocks.top[0];
        ops.push(DocOp::InsertBlocks {
            parent: Container::Body,
            after,
            blocks,
        });
        Ok((first, ops))
    }

    /// Writes citations and lists of sources anew where the sources or the
    /// style changed. Citations of sources that are not known stay.
    pub fn update_sources(&self) -> Vec<DocOp> {
        // The lists first: they are changed from their places, which the
        // citations before and after them leave alone when they come last.
        let mut citations = Vec::new();
        let fields = self.fields();
        let all: Vec<&Source> = self.sources.iter().collect();
        if all.is_empty() {
            return Vec::new();
        }
        let years = years(&all, self.cite_style);
        for f in fields.iter().filter(|f| f.name() == "CITATION") {
            if let Some(text) = self.citation(&f.args(), &years) {
                citations.push((f, text.replace('*', "")));
            }
        }
        let mut ops: Vec<DocOp> = Vec::new();
        for (f, text) in citations.iter().rev() {
            ops.extend(self.set_result(f, text));
        }
        ops.extend(self.update_lists("BIBLIOGRAPHY", |_, ops| self.bibliography(ops)));
        ops
    }
}
