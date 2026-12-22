//! Fields in slide text, and the date, footer and slide number of slides.
//!
//! A field is an [`Inline::Opaque`] object holding its markup, so that a
//! field from a file is written back as it was. [`SlideField`] knows the ones
//! the editor makes and works out: the slide number and the date.
//!
//! The date, footer and number of a slide are placeholders that take their
//! place and look from the layout's; [`Footers`] is what they say.

use super::*;

/// A moment on this PC's clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Clock {
    pub year: i32,
    /// From 1.
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

const DAYS: [[&str; 7]; 2] = [
    [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ],
    [
        "आइतबार",
        "सोमबार",
        "मङ्गलबार",
        "बुधबार",
        "बिहीबार",
        "शुक्रबार",
        "शनिबार",
    ],
];
const MONTHS: [[&str; 12]; 2] = [
    [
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
    ],
    [
        "जनवरी",
        "फेब्रुअरी",
        "मार्च",
        "अप्रिल",
        "मे",
        "जुन",
        "जुलाई",
        "अगस्ट",
        "सेप्टेम्बर",
        "अक्टोबर",
        "नोभेम्बर",
        "डिसेम्बर",
    ],
];

impl Clock {
    /// The date and time `secs` after 1970, without any time zone.
    pub fn from_unix(secs: i64) -> Clock {
        let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
        // Howard Hinnant's civil_from_days: years start in March.
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        Clock {
            year: (yoe + era * 400 + i64::from(month <= 2)) as i32,
            month: month as u8,
            day: (doy - (153 * mp + 2) / 5 + 1) as u8,
            hour: (rest / 3600) as u8,
            minute: (rest / 60 % 60) as u8,
            second: (rest % 60) as u8,
        }
    }

    /// The reverse of [`Clock::from_unix`].
    pub fn to_unix(&self) -> i64 {
        let (m, d) = (i64::from(self.month), i64::from(self.day));
        let y = i64::from(self.year) - i64::from(m <= 2);
        let era = y.div_euclid(400);
        let yoe = y.rem_euclid(400);
        let mp = if m > 2 { m - 3 } else { m + 9 };
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + (153 * mp + 2) / 5 + d - 1;
        let days = era * 146_097 + doe - 719_468;
        let time = i64::from(self.hour) * 3600 + i64::from(self.minute) * 60;
        days * 86_400 + time + i64::from(self.second)
    }

    /// Sunday is 0.
    fn weekday(&self) -> usize {
        // Sakamoto's method.
        const SHIFT: [i64; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
        let m = usize::from(self.month.clamp(1, 12));
        let y = i64::from(self.year) - i64::from(m < 3);
        let sum = y + y.div_euclid(4) - y.div_euclid(100)
            + y.div_euclid(400)
            + SHIFT[m - 1]
            + i64::from(self.day);
        sum.rem_euclid(7) as usize
    }
}

/// How a date field shows the moment, by the number at the end of its name
/// in the file: `datetime1` to `datetime13`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DateField {
    format: u8,
    /// Nepali names and Devanagari digits.
    pub nepali: bool,
}

impl DateField {
    pub const COUNT: u8 = 13;

    /// `format` counts from 1.
    pub fn new(format: u8, nepali: bool) -> Self {
        DateField {
            format: format.clamp(1, Self::COUNT),
            nepali,
        }
    }

    pub fn format(&self) -> u8 {
        self.format
    }

    /// Whether it changes in the course of a day.
    pub fn has_time(&self) -> bool {
        self.format >= 8
    }

    pub fn show(&self, at: &Clock) -> String {
        let names = usize::from(self.nepali);
        let month = MONTHS[names][usize::from(at.month.clamp(1, 12)) - 1];
        let short: String = match self.nepali {
            // Cut letters would fall apart; Nepali has no short names.
            true => month.into(),
            false => month.chars().take(3).collect(),
        };
        let day = DAYS[names][at.weekday()];
        let (y, m, d) = (at.year, at.month, at.day);
        let yy = y.rem_euclid(100);
        let (h, min, s) = (at.hour, at.minute, at.second);
        let twelve = (h + 11) % 12 + 1;
        let half = match (self.nepali, h < 12) {
            (false, true) => "AM",
            (false, false) => "PM",
            (true, true) => "पूर्वाह्न",
            (true, false) => "अपराह्न",
        };
        let text = match self.format {
            1 => format!("{m}/{d}/{y}"),
            2 => format!("{day}, {month} {d}, {y}"),
            3 => format!("{d} {month} {y}"),
            4 => format!("{month} {d}, {y}"),
            5 => format!("{d}-{short}-{yy:02}"),
            6 => format!("{month} {yy:02}"),
            7 => format!("{short}-{yy:02}"),
            8 => format!("{m}/{d}/{y} {twelve}:{min:02} {half}"),
            9 => format!("{m}/{d}/{y} {twelve}:{min:02}:{s:02} {half}"),
            10 => format!("{h:02}:{min:02}"),
            11 => format!("{h:02}:{min:02}:{s:02}"),
            12 => format!("{twelve}:{min:02} {half}"),
            _ => format!("{twelve}:{min:02}:{s:02} {half}"),
        };
        match self.nepali {
            true => text.chars().map(devanagari_digit).collect(),
            false => text,
        }
    }
}

fn devanagari_digit(c: char) -> char {
    match c.to_digit(10) {
        Some(d) if c.is_ascii() => char::from_u32(0x0966 + d).unwrap_or(c),
        _ => c,
    }
}

/// A field whose value the editor works out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SlideField {
    Number,
    Date(DateField),
}

/// The value of an attribute in the first tag of some markup.
fn tag_attr<'a>(raw: &'a str, name: &str) -> Option<&'a str> {
    let tag = &raw[..raw.find('>')?];
    let rest = tag.split_once(&format!(" {name}=\""))?.1;
    rest.split_once('"').map(|(v, _)| v)
}

impl SlideField {
    /// The field an object in slide text is, if it is one of these.
    pub fn of(o: &Opaque) -> Option<SlideField> {
        if o.kind != "field" {
            return None;
        }
        match tag_attr(&o.raw, "type")? {
            "slidenum" => Some(SlideField::Number),
            kind => {
                let format = match kind.strip_prefix("datetime")? {
                    // The date a layout of PowerPoint's shows.
                    "FigureOut" | "" => 1,
                    n => n
                        .parse()
                        .ok()
                        .filter(|n| (1..=DateField::COUNT).contains(n))?,
                };
                let nepali = o.raw.contains(r#" lang="ne"#);
                Some(SlideField::Date(DateField::new(format, nepali)))
            }
        }
    }

    /// The language its markup names, for the format of its letter.
    pub fn language(self) -> &'static str {
        match self {
            SlideField::Date(d) if d.nepali => "ne-NP",
            _ => "en-US",
        }
    }

    /// A new object for slide text showing `text` until it is worked out.
    pub fn object(self, text: &str) -> Inline {
        let lang = self.language();
        let (id, kind) = match self {
            SlideField::Number => (
                "{3F6A1E2C-7B4D-4E8A-9C1F-2D5B6A7C8E90}",
                "slidenum".to_string(),
            ),
            SlideField::Date(d) => (
                "{8D2C5F41-3B7E-4A96-B0D8-61E4F7A9C352}",
                format!("datetime{}", d.format),
            ),
        };
        let escaped = text.replace('&', "&amp;").replace('<', "&lt;");
        Inline::Opaque(Opaque {
            kind: "field".into(),
            text: text.into(),
            raw: format!(
                r#"<a:fld id="{id}" type="{kind}"><a:rPr lang="{lang}"/><a:t>{escaped}</a:t></a:fld>"#
            )
            .into(),
        })
    }
}

/// What the date placeholder of a slide shows.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FooterDate {
    /// Today's date whenever the presentation is shown.
    Updating(DateField),
    Fixed(String),
}

/// The date, footer and number at the edge of a slide.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Footers {
    pub date: Option<FooterDate>,
    pub number: bool,
    pub footer: Option<String>,
}

pub(crate) const FOOTER_KINDS: [PlaceholderKind; 3] = [
    PlaceholderKind::Date,
    PlaceholderKind::Footer,
    PlaceholderKind::SlideNumber,
];

pub(crate) fn of_kind<'a>(shapes: &'a [Shape], kind: &PlaceholderKind) -> Option<&'a Shape> {
    shapes
        .iter()
        .find(|s| s.placeholder.as_ref().is_some_and(|p| p.kind == *kind))
}

impl Slide {
    /// What the slide's own date, footer and number placeholders say.
    pub fn footers(&self) -> Footers {
        let body = |kind| of_kind(&self.shapes, &kind).and_then(Shape::text);
        let date = body(PlaceholderKind::Date).map(|t| {
            let field = t.paragraphs.iter().flat_map(|p| &p.text.objects);
            let field = field.filter_map(|o| match o {
                Inline::Opaque(o) => SlideField::of(o),
                _ => None,
            });
            let updating = field.into_iter().find_map(|f| match f {
                SlideField::Date(d) => Some(FooterDate::Updating(d)),
                SlideField::Number => None,
            });
            updating.unwrap_or_else(|| FooterDate::Fixed(t.to_plain()))
        });
        Footers {
            date,
            number: of_kind(&self.shapes, &PlaceholderKind::SlideNumber).is_some(),
            footer: body(PlaceholderKind::Footer).map(TextBody::to_plain),
        }
    }
}

impl Presentation {
    /// Whether the slide has a title slide's layout.
    pub fn is_title_slide(&self, slide: SlideId) -> bool {
        self.slide(slide)
            .and_then(|s| self.layouts.get(&s.layout))
            .is_some_and(|l| l.kind.as_deref() == Some("title"))
    }

    /// Whether the layout of a slide has a place for its date, footer and
    /// number, in this order.
    pub fn footer_places(&self, slide: SlideId) -> [bool; 3] {
        let layout = self.slide(slide).and_then(|s| self.layouts.get(&s.layout));
        FOOTER_KINDS.map(|k| layout.is_some_and(|l| of_kind(&l.shapes, &k).is_some()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: Clock = Clock {
        year: 2026,
        month: 12,
        day: 22,
        hour: 17,
        minute: 5,
        second: 9,
    };

    #[test]
    fn dates_show_as_powerpoint_shows_them() {
        // What PowerPoint lists in Insert > Date & Time for US English.
        let want = [
            "12/22/2026",
            "Tuesday, December 22, 2026",
            "22 December 2026",
            "December 22, 2026",
            "22-Dec-26",
            "December 26",
            "Dec-26",
            "12/22/2026 5:05 PM",
            "12/22/2026 5:05:09 PM",
            "17:05",
            "17:05:09",
            "5:05 PM",
            "5:05:09 PM",
        ];
        for (i, want) in want.iter().enumerate() {
            assert_eq!(DateField::new(i as u8 + 1, false).show(&AT), *want);
        }
        assert_eq!(
            DateField::new(2, true).show(&AT),
            "मङ्गलबार, डिसेम्बर २२, २०२६"
        );
        let midnight = Clock { hour: 0, ..AT };
        assert_eq!(DateField::new(12, false).show(&midnight), "12:05 AM");
    }

    #[test]
    fn seconds_to_a_date_and_back() {
        // Known values of `date -u -d @…`.
        for (secs, want) in [
            (0, (1970, 1, 1, 0, 0, 0)),
            (951_827_696, (2000, 2, 29, 12, 34, 56)),
            (1_709_251_199, (2024, 2, 29, 23, 59, 59)),
            (1_767_225_600, (2026, 1, 1, 0, 0, 0)),
            (-1, (1969, 12, 31, 23, 59, 59)),
        ] {
            let c = Clock::from_unix(secs);
            let got = (c.year, c.month, c.day, c.hour, c.minute, c.second);
            assert_eq!(got, want, "{secs}");
            assert_eq!(c.to_unix(), secs);
        }
    }

    #[test]
    fn weekdays_across_leap_years() {
        for (y, m, d, day) in [
            (2000, 2, 29, 2),
            (2024, 3, 1, 5),
            (1900, 1, 1, 1),
            (2026, 12, 22, 2),
        ] {
            let at = Clock {
                year: y,
                month: m,
                day: d,
                ..AT
            };
            assert_eq!(at.weekday(), day, "{y}-{m}-{d}");
        }
    }

    #[test]
    fn fields_are_known_by_their_markup() {
        for f in [
            SlideField::Number,
            SlideField::Date(DateField::new(4, false)),
            SlideField::Date(DateField::new(13, true)),
        ] {
            let Inline::Opaque(o) = f.object("a<b") else {
                panic!("a field is an opaque object");
            };
            assert_eq!(SlideField::of(&o), Some(f));
            assert_eq!(o.text, "a<b");
        }
        let other = |raw: &str| {
            SlideField::of(&Opaque {
                kind: "field".into(),
                text: String::new(),
                raw: raw.into(),
            })
        };
        assert_eq!(other(r#"<a:fld id="x" type="datetime99">"#), None);
        assert_eq!(other(r#"<a:fld id="x" type="custom">"#), None);
        assert_eq!(other(r#"<a:fld id="x""#), None);
        assert_eq!(
            other(r#"<a:fld id="x" type="datetimeFigureOut">"#),
            Some(SlideField::Date(DateField::new(1, false)))
        );
    }
}
