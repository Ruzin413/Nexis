//! Dates and times in the text: as plain text, or as a field that shows
//! today whenever the document is opened.

use super::*;

const MONTHS: [&str; 12] = [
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
];

const DAYS: [&str; 7] = [
    "आइतबार",
    "सोमबार",
    "मङ्गलबार",
    "बुधबार",
    "बिहीबार",
    "शुक्रबार",
    "शनिबार",
];

/// The usual ways to write a date or time, in the notation of the file.
pub const ENGLISH_DATES: [&str; 14] = [
    "d MMMM yyyy",
    "MMMM d, yyyy",
    "dddd, d MMMM yyyy",
    "dddd, MMMM d, yyyy",
    "d MMM yyyy",
    "d MMM",
    "MMMM yyyy",
    "dd/MM/yyyy",
    "MM/dd/yyyy",
    "yyyy-MM-dd",
    "HH:mm",
    "h:mm am/pm",
    "d MMMM yyyy, HH:mm",
    "yyyy-MM-dd HH:mm",
];

pub const NEPALI_DATES: [&str; 9] = [
    "d MMMM yyyy",
    "yyyy MMMM d",
    "dddd, d MMMM yyyy",
    "yyyy MMMM d, dddd",
    "MMMM yyyy",
    "yyyy/MM/dd",
    "dd/MM/yyyy",
    "HH:mm",
    "yyyy MMMM d, HH:mm",
];

fn is_devanagari(c: char) -> bool {
    ('\u{900}'..='\u{97F}').contains(&c)
}

/// A moment such as `2026-12-22T18:05:30`, with or without what follows the
/// minutes, written in one of Word's date and time formats, such as
/// `d MMMM yyyy, HH:mm`. `None` if it is no moment.
pub fn format_moment(moment: &str, format: &str, nepali: bool) -> Option<String> {
    let (day, time) = moment.split_once('T').unwrap_or((moment, "00:00"));
    // Checks the day, and knows the day of the week.
    let week = format_date(day, "dddd")?;
    let month: usize = format_date(day, "M")?.parse().ok()?;
    let mut parts = time.trim_end_matches('Z').split(':');
    let mut part = |most: u32| {
        let n: u32 = parts.next()?.get(..2)?.parse().ok()?;
        (n <= most).then_some(n)
    };
    let (hour, minute, second) = (part(23)?, part(59)?, part(59).unwrap_or(0));
    let twelve = match hour % 12 {
        0 => 12,
        h => h,
    };
    let mut out = String::new();
    let mut rest = format;
    while let Some(c) = rest.chars().next() {
        if c == '\'' {
            let (text, after) = rest[1..].split_once('\'').unwrap_or((&rest[1..], ""));
            out.push_str(if text.is_empty() { "'" } else { text });
            rest = after;
            continue;
        }
        if let Some(half) = rest.get(..5).filter(|h| h.eq_ignore_ascii_case("am/pm")) {
            out.push_str(match (nepali, hour < 12) {
                (true, true) => "बिहान",
                (true, false) => "अपराह्न",
                (false, true) => "AM",
                (false, false) => "PM",
            });
            rest = &rest[half.len()..];
            continue;
        }
        let n = rest.chars().take_while(|x| *x == c).count();
        let number = |v: u32| {
            if n == 1 {
                v.to_string()
            } else {
                format!("{v:02}")
            }
        };
        match c {
            'H' => out.push_str(&number(hour)),
            'h' => out.push_str(&number(twelve)),
            'm' => out.push_str(&number(minute)),
            's' => out.push_str(&number(second)),
            'M' if nepali && n > 2 => out.push_str(MONTHS[month - 1]),
            'd' if nepali && n > 2 => {
                let names = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
                let at = names.iter().position(|d| week.starts_with(d))?;
                out.push_str(DAYS[at]);
            }
            'd' | 'M' | 'y' => {
                let same: String = std::iter::repeat_n(c, n).collect();
                out.push_str(&format_date(day, &same)?);
            }
            _ => out.extend(rest.chars().take(n)),
        }
        rest = &rest[n * c.len_utf8()..];
    }
    if nepali {
        // The digits stand in both scripts in the same order.
        let digit = |c: char| match c.to_digit(10) {
            Some(d) => char::from_u32('०' as u32 + d).unwrap_or(c),
            None => c,
        };
        out = out.chars().map(digit).collect();
    }
    Some(out)
}

/// The code of a field that shows the present moment in a format.
pub fn date_code(format: &str) -> String {
    let time = !format.contains(['d', 'M', 'y']);
    let name = if time { "TIME" } else { "DATE" };
    format!("{name} \\@ \"{}\"", format.replace('"', ""))
}

impl Doc {
    /// Lets the dates and times that go with the clock show `now`, a moment
    /// as for [`format_moment`]. Fields without a format that we know stay.
    pub fn update_dates(&self, now: &str) -> Vec<DocOp> {
        let mut edits = Vec::new();
        for f in self.fields() {
            let args = f.args();
            if !matches!(args.name.as_str(), "DATE" | "TIME") {
                continue;
            }
            let Some(format) = args.switch('@').filter(|s| !s.is_empty()) else {
                continue;
            };
            let old = self.paragraph(f.start.block);
            let old = old.and_then(|p| match f.simple {
                true => match p.text.object_at(f.start.offset)? {
                    Inline::Opaque(o) => Some(o.text.as_str()),
                    _ => None,
                },
                false => p.text.text.get(f.result.offset..f.end.offset),
            });
            let nepali = old.is_some_and(|t| t.contains(is_devanagari));
            if let Some(new) = format_moment(now, format, nepali) {
                edits.push((f, new));
            }
        }
        // The fields are in reading order; from the last one on, the places
        // of the others stay right.
        let edits = edits.iter().rev();
        edits.flat_map(|(f, new)| self.set_result(f, new)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Document;

    #[test]
    fn moments_in_words_and_numbers() {
        let at = |format, nepali| format_moment("2026-12-22T18:05:09Z", format, nepali).unwrap();
        assert_eq!(
            at("dddd, MMMM d, yyyy", false),
            "Tuesday, December 22, 2026"
        );
        assert_eq!(at("dd/MM/yy h:mm am/pm", false), "22/12/26 6:05 PM");
        assert_eq!(at("HH:mm:ss 'o''clock'", false), "18:05:09 oclock");
        assert_eq!(at("dddd, d MMMM yyyy", true), "मङ्गलबार, २२ डिसेम्बर २०२६");
        assert_eq!(at("HH:mm", true), "१८:०५");
        assert_eq!(
            format_moment("2026-02-05", "d MMM HH:mm", false).unwrap(),
            "5 Feb 00:00"
        );
        assert_eq!(
            format_moment("2026-02-05T00:07", "h:mm AM/PM", false).unwrap(),
            "12:07 AM"
        );
        for bad in [
            "2026-02-30T10:00",
            "2026-02-20T25:00",
            "now",
            "",
            "2026-01-01Té:00",
        ] {
            assert_eq!(format_moment(bad, "d", false), None, "{bad}");
        }
        for f in ENGLISH_DATES.iter().chain(&NEPALI_DATES) {
            assert!(format_moment("2026-01-02T03:04", f, true).is_some(), "{f}");
        }
    }

    #[test]
    fn dates_go_with_the_clock() {
        let mut doc = Doc::new();
        let b = doc.body()[0];
        let mut put = |format: &str, old: &str| {
            let at = Pos::new(b, doc.paragraph(b).unwrap().text.len());
            for op in doc.insert_field(at, &date_code(format), old).unwrap() {
                doc.apply(&op).unwrap();
            }
        };
        put("d MMMM yyyy", "1 May 2020");
        put("yyyy MMMM d", "२०२०");
        put("HH:mm", "09:00");
        let ops = doc.update_dates("2026-12-22T18:05");
        assert_eq!(ops.len(), 6);
        ops.iter().for_each(|op| drop(doc.apply(op).unwrap()));
        let text = doc.paragraph(b).unwrap().text.text.replace(OBJECT, "|");
        assert_eq!(text, "|22 December 2026||२०२६ डिसेम्बर २२||18:05|");
        assert!(doc.update_dates("2026-12-22T18:05").is_empty());
        assert_eq!(doc.fields()[2].name(), "TIME");
    }
}
