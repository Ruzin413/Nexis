//! The fill handle: copies cells onward, or continues the series they start.

use std::borrow::Cow;

use ed_formula::date::{serial_from_ymd, ymd_from_serial};
use ed_model::sheet::{Cell, CellRef, CellValue, SheetPart};
use ed_model::sheet_ops::SheetOp;

use crate::book::{Book, BookError};
use crate::clip::shift_formula;
use crate::entry::round15;
use crate::format::{Kind, kind};
use crate::nav::Rect;

/// Most cells one fill writes.
const MAX_FILL: u64 = 2_000_000;

/// Lists that continue, each name in every way it is written.
const LISTS: &[&[&str]] = &[
    &["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
    &[
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ],
    &[
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ],
    &[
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
    // Nepali
    &[
        "आइतबार",
        "सोमबार",
        "मङ्गलबार",
        "बुधबार",
        "बिहीबार",
        "शुक्रबार",
        "शनिबार",
    ],
    &[
        "आइतवार",
        "सोमवार",
        "मङ्गलवार",
        "बुधवार",
        "बिहीवार",
        "शुक्रवार",
        "शनिवार",
    ],
    &[
        "आइतबार",
        "सोमबार",
        "मंगलबार",
        "बुधबार",
        "बिहिबार",
        "शुक्रबार",
        "शनिबार",
    ],
    &["आइत", "सोम", "मङ्गल", "बुध", "बिही", "शुक्र", "शनि"],
    &["आइत", "सोम", "मंगल", "बुध", "बिहि", "शुक्र", "शनि"],
    &[
        "Aaitabar",
        "Sombar",
        "Mangalbar",
        "Budhabar",
        "Bihibar",
        "Shukrabar",
        "Shanibar",
    ],
    &[
        "बैशाख",
        "जेठ",
        "असार",
        "साउन",
        "भदौ",
        "असोज",
        "कार्तिक",
        "मंसिर",
        "पुस",
        "माघ",
        "फागुन",
        "चैत",
    ],
    &[
        "बैशाख",
        "जेठ",
        "असार",
        "श्रावण",
        "भदौ",
        "असोज",
        "कार्तिक",
        "मङ्सिर",
        "पुष",
        "माघ",
        "फाल्गुन",
        "चैत्र",
    ],
    &[
        "वैशाख",
        "ज्येष्ठ",
        "आषाढ",
        "श्रावण",
        "भाद्र",
        "आश्विन",
        "कार्तिक",
        "मार्ग",
        "पौष",
        "माघ",
        "फाल्गुन",
        "चैत्र",
    ],
    &[
        "Baishakh", "Jestha", "Ashadh", "Shrawan", "Bhadra", "Ashwin", "Kartik", "Mangsir",
        "Poush", "Magh", "Falgun", "Chaitra",
    ],
    &[
        "Baisakh", "Jeth", "Asar", "Saun", "Bhadau", "Asoj", "Kartik", "Mangsir", "Pus", "Magh",
        "Phagun", "Chait",
    ],
    &[
        "वैशाख",
        "जेठ",
        "असार",
        "साउन",
        "भदौ",
        "असोज",
        "कात्तिक",
        "मंसिर",
        "पुस",
        "माघ",
        "फागुन",
        "चैत",
    ],
    // Hindi
    &[
        "रविवार",
        "सोमवार",
        "मंगलवार",
        "बुधवार",
        "गुरुवार",
        "शुक्रवार",
        "शनिवार",
    ],
    &[
        "जनवरी",
        "फ़रवरी",
        "मार्च",
        "अप्रैल",
        "मई",
        "जून",
        "जुलाई",
        "अगस्त",
        "सितंबर",
        "अक्टूबर",
        "नवंबर",
        "दिसंबर",
    ],
];

/// How a run of source cells goes on. `at` counts from the first of them
/// and may be negative.
enum Series {
    Copy,
    /// `start + at * step`
    Linear {
        start: f64,
        step: f64,
    },
    /// Dates on the same day of the month, or on its last.
    Months {
        start: f64,
        step: i64,
        last: bool,
    },
    List {
        list: &'static [&'static str],
        start: i64,
        step: i64,
    },
    /// Text with a number in it.
    Counter {
        prefix: String,
        suffix: String,
        width: usize,
        zero: char,
        start: i64,
        step: i64,
        /// Counts from 1 to 4 and round again.
        quarters: bool,
        /// The ending of the number is spelled with it: 1st, 2nd.
        ordinal: bool,
    },
}

/// A text around the number that counts on in it.
#[derive(Clone, Copy)]
struct Counted<'a> {
    prefix: &'a str,
    suffix: &'a str,
    value: i64,
    digits: usize,
    /// The digit zero of its script.
    zero: char,
    ordinal: bool,
}

impl Counted<'_> {
    fn continues(&self, other: &Counted) -> bool {
        self.prefix == other.prefix
            && self.suffix == other.suffix
            && self.zero == other.zero
            && self.ordinal == other.ordinal
    }

    fn is_quarter(&self) -> bool {
        let name = self.prefix.trim_end().to_lowercase();
        self.suffix.is_empty()
            && self.digits == 1
            && (1..=4).contains(&self.value)
            && ["q", "qtr", "quarter"].contains(&name.as_str())
    }
}

fn zero_of(c: char) -> Option<char> {
    match c {
        '0'..='9' => Some('0'),
        '\u{966}'..='\u{96F}' => Some('\u{966}'),
        _ => None,
    }
}

/// The number a text ends in, or starts with when a space or the ending of
/// an ordinal follows.
fn counted(text: &str) -> Option<Counted<'_>> {
    let at_end = text.chars().next_back().and_then(zero_of);
    let zero = at_end.or_else(|| text.chars().next().and_then(zero_of))?;
    let of_script = |c: &char| zero_of(*c) == Some(zero);
    let digits = match at_end {
        Some(_) => text.chars().rev().take_while(of_script).count(),
        None => text.chars().take_while(of_script).count(),
    };
    if digits > 15 {
        return None;
    }
    let size = digits * zero.len_utf8();
    let (prefix, number, suffix) = match at_end {
        Some(_) => {
            let (prefix, number) = text.split_at(text.len() - size);
            (prefix, number, "")
        }
        None => {
            let (number, suffix) = text.split_at(size);
            ("", number, suffix)
        }
    };
    let value = number
        .chars()
        .fold(0, |n, c| n * 10 + i64::from(c as u32 - zero as u32));
    let spelled = suffix.split(' ').next().unwrap_or("");
    let ordinal = !spelled.is_empty() && spelled.eq_ignore_ascii_case(ordinal_ending(value));
    if !(suffix.is_empty() || suffix.starts_with(' ') || ordinal) {
        return None;
    }
    Some(Counted {
        prefix,
        suffix: if ordinal {
            &suffix[spelled.len()..]
        } else {
            suffix
        },
        value,
        digits,
        zero,
        ordinal,
    })
}

fn ordinal_ending(n: i64) -> &'static str {
    match (n % 100, n % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    }
}

/// The common step of a list of whole numbers.
fn even_step(values: &[i64]) -> Option<i64> {
    match values {
        [] | [_] => Some(1),
        [a, b, ..] => values
            .windows(2)
            .all(|w| w[1] - w[0] == b - a)
            .then_some(b - a),
    }
}

/// The straight line nearest to the values, as Excel continues numbers.
fn trend(values: &[f64]) -> (f64, f64) {
    let n = values.len() as f64;
    if let [a, b, ..] = values
        && values.windows(2).all(|w| w[1] - w[0] == b - a)
    {
        return (*a, b - a);
    }
    let mean_x = (n - 1.0) / 2.0;
    let mean_y = values.iter().sum::<f64>() / n;
    let (mut xy, mut xx) = (0.0, 0.0);
    for (i, y) in values.iter().enumerate() {
        let x = i as f64 - mean_x;
        xy += x * (y - mean_y);
        xx += x * x;
    }
    let step = xy / xx;
    (mean_y - step * mean_x, step)
}

/// The step in months of dates on the same day or the last day of theirs;
/// `true` for the last.
fn months(values: &[f64], date1904: bool) -> Option<(i64, bool)> {
    let mut last = true;
    let parts: Option<Vec<(i64, u32)>> = values
        .iter()
        .map(|v| {
            let serial = v.floor() as i64;
            let (y, m, d) = ymd_from_serial(serial, date1904)?;
            last &= ymd_from_serial(serial + 1, date1904).is_some_and(|next| next.2 == 1);
            Some((y * 12 + i64::from(m), d))
        })
        .collect();
    let parts = parts?;
    let same_day = parts.windows(2).all(|w| w[0].1 == w[1].1);
    let counts: Vec<i64> = parts.iter().map(|p| p.0).collect();
    let step = even_step(&counts).filter(|s| *s != 0);
    ((same_day || last) && values.len() > 1).then_some((step?, last))
}

/// `alone` when the cells are all that is filled from in their line.
fn series(
    cells: &[Option<Cow<'_, Cell>>],
    shown: Kind,
    date1904: bool,
    extend: bool,
    alone: bool,
) -> Series {
    let date = matches!(shown, Kind::Date { .. });
    let numbers: Option<Vec<f64>> = cells
        .iter()
        .map(|c| match c.as_ref().map(|c| &c.value) {
            Some(CellValue::Number(n)) => Some(*n),
            _ => None,
        })
        .collect();
    if let Some(v) = numbers {
        return match v.as_slice() {
            // One number repeats and one date goes on, unless asked for the
            // other. Among other cells a number goes on too.
            [one] if (date || !alone) == extend => Series::Linear {
                start: *one,
                step: match shown {
                    Kind::Date { date: false, .. } => 1.0 / 24.0,
                    _ => 1.0,
                },
            },
            [_] => Series::Copy,
            _ if !extend => Series::Copy,
            v => match months(v, date1904).filter(|_| date) {
                Some((step, last)) => Series::Months {
                    start: v[0],
                    step,
                    last,
                },
                None => {
                    let (start, step) = trend(v);
                    Series::Linear { start, step }
                }
            },
        };
    }
    let texts: Option<Vec<&str>> = cells
        .iter()
        .map(|c| match c.as_ref().map(|c| &c.value) {
            Some(CellValue::Text(t)) => Some(t.as_str()),
            _ => None,
        })
        .collect();
    let Some(texts) = texts.filter(|_| extend) else {
        return Series::Copy;
    };
    for list in LISTS {
        let places: Option<Vec<i64>> = texts
            .iter()
            .map(|t| {
                let t = t.trim().to_lowercase();
                let i = list.iter().position(|n| n.to_lowercase() == t)?;
                Some(i as i64)
            })
            .collect();
        let Some(mut places) = places else { continue };
        // Saturday, Sunday is one step on, not six back.
        for i in 1..places.len() {
            while places[i] < places[i - 1] {
                places[i] += list.len() as i64;
            }
        }
        if let Some(step) = even_step(&places) {
            return Series::List {
                list,
                start: places[0],
                step,
            };
        }
    }
    let parts: Option<Vec<_>> = texts.iter().map(|t| counted(t)).collect();
    if let Some(parts) = parts
        && let Some(first) = parts.first()
        && parts.iter().all(|p| first.continues(p))
        && let Some(step) = even_step(&parts.iter().map(|p| p.value).collect::<Vec<_>>())
    {
        // Only a number that starts with zero keeps its length.
        let width = first.digits;
        let padded = parts.iter().all(|p| p.digits == width)
            && width > 1
            && texts[0][first.prefix.len()..].starts_with(first.zero);
        return Series::Counter {
            prefix: first.prefix.to_owned(),
            suffix: first.suffix.to_owned(),
            width: if padded { width } else { 0 },
            zero: first.zero,
            start: first.value,
            step,
            quarters: parts.iter().all(Counted::is_quarter),
            ordinal: first.ordinal,
        };
    }
    Series::Copy
}

/// The name written the way `like` is: all capitals, or none.
fn in_case(name: &str, like: &str) -> String {
    let upper = like.chars().any(char::is_uppercase);
    match (upper, like.chars().any(char::is_lowercase)) {
        (true, false) => name.to_uppercase(),
        (false, true) => name.to_lowercase(),
        _ => name.to_owned(),
    }
}

impl Series {
    fn value(&self, at: i64, source: &Cell, date1904: bool) -> CellValue {
        match self {
            Series::Copy => source.value.clone(),
            Series::Linear { start, step } => CellValue::Number(round15(start + step * at as f64)),
            Series::Months { start, step, last } => {
                let Some((y, m, d)) = ymd_from_serial(start.floor() as i64, date1904) else {
                    return source.value.clone();
                };
                let month = y * 12 + i64::from(m) - 1 + step * at;
                let (y, m) = (month.div_euclid(12), month.rem_euclid(12) as u32 + 1);
                let d = if *last { 31 } else { d };
                // The 31st becomes the last day of a shorter month.
                let serial = (28..=d.max(28))
                    .rev()
                    .map(|last| d.min(last))
                    .find_map(|d| serial_from_ymd(y, m, d, date1904));
                serial.map_or(source.value.clone(), |s| {
                    CellValue::Number(s as f64 + start.fract())
                })
            }
            Series::List { list, start, step } => {
                let i = (start + step * at).rem_euclid(list.len() as i64) as usize;
                let like = match &source.value {
                    CellValue::Text(t) => t.as_str(),
                    _ => "",
                };
                CellValue::Text(in_case(list[i], like))
            }
            Series::Counter {
                prefix,
                suffix,
                width,
                zero,
                start,
                step,
                quarters,
                ordinal,
            } => {
                let n = start + step * at;
                // Counting down past zero Excel goes up again.
                let n = match quarters {
                    true => (n - 1).rem_euclid(4) + 1,
                    false => n.abs(),
                };
                let ending = if *ordinal { ordinal_ending(n) } else { "" };
                let digits = format!("{n:0width$}", width = *width);
                let digits: String = digits
                    .bytes()
                    .filter_map(|b| char::from_u32(*zero as u32 + u32::from(b - b'0')))
                    .collect();
                CellValue::Text(format!("{prefix}{digits}{ending}{suffix}"))
            }
        }
    }
}

/// Splits a line of source cells into runs that continue together: numbers,
/// dates, texts; formulas and other values each on their own.
fn runs(book: &Book, sheet: usize, places: &[CellRef]) -> Vec<(usize, usize)> {
    let class = |at: &CellRef| {
        let c = book.cell_shown(sheet, *at)?;
        if c.formula.is_some() {
            return None;
        }
        match &c.value {
            CellValue::Number(_) => Some(match kind(&book.cell_style(sheet, *at).number_format) {
                Kind::Date { .. } => 1,
                _ => 0,
            }),
            CellValue::Text(_) => Some(2),
            _ => None,
        }
    };
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut last = None;
    for (i, at) in places.iter().enumerate() {
        let c = class(at);
        match out.last_mut() {
            Some(r) if c.is_some() && c == last => r.1 += 1,
            _ => out.push((i, 1)),
        }
        last = c;
    }
    out
}

impl Book {
    /// Fills `to`, which holds `from` and reaches past one of its sides, as
    /// dragging the fill handle does. With `extend` series go on (one lone
    /// number repeats); without it everything repeats and a lone number
    /// counts up, as with Ctrl held down.
    pub fn fill(
        &mut self,
        sheet: usize,
        from: Rect,
        to: Rect,
        extend: bool,
    ) -> Result<(), BookError> {
        self.fill_with(sheet, from, to, Some(extend))
    }

    /// Repeats `from` over the rest of `to` without continuing any series, as
    /// Ctrl+D and Ctrl+R do.
    pub fn copy_into(&mut self, sheet: usize, from: Rect, to: Rect) -> Result<(), BookError> {
        self.fill_with(sheet, from, to, None)
    }

    fn fill_with(
        &mut self,
        sheet: usize,
        from: Rect,
        to: Rect,
        extend: Option<bool>,
    ) -> Result<(), BookError> {
        let vertical = to.top < from.top || to.bottom > from.bottom;
        if to == from || to.union(&from) != to {
            return Ok(());
        }
        if u64::from(to.rows()) * u64::from(to.cols()) > MAX_FILL {
            return Err(BookError::Refused("That is too many cells to fill at once"));
        }
        let outside = |m: &Rect| !(from.contains(m.top_left()) && m.union(&from) == from);
        if self.merges_in(sheet, to).any(|m| outside(&m)) {
            return Err(BookError::Refused("Cells that are merged cannot be filled"));
        }
        let Some(s) = self.sheet(sheet) else {
            return Ok(());
        };
        let date1904 = self.workbook().date1904;
        let (lines, len, base) = match vertical {
            true => (from.left..=from.right, i64::from(from.rows()), from.top),
            false => (from.top..=from.bottom, i64::from(from.cols()), from.left),
        };
        let place = |line: u32, i: u32| match vertical {
            true => CellRef { row: i, col: line },
            false => CellRef { row: line, col: i },
        };
        let range = if vertical {
            to.top..=to.bottom
        } else {
            to.left..=to.right
        };
        let filtered = crate::filter::active(s).next().is_some()
            || crate::table_criteria::list_in(self.workbook(), sheet).is_some();
        let mut cells = Vec::new();
        for line in lines {
            let places: Vec<CellRef> = (0..len as u32).map(|i| place(line, base + i)).collect();
            let parts: Vec<(usize, usize, Series)> = runs(self, sheet, &places)
                .into_iter()
                .map(|(start, n)| {
                    let at = places[start];
                    let cells: Vec<_> = places[start..start + n]
                        .iter()
                        .map(|p| self.cell_shown(sheet, *p))
                        .collect();
                    let code = &self.cell_style(sheet, at).number_format;
                    let alone = n == places.len();
                    let plain = cells.iter().flatten().all(|c| c.formula.is_none());
                    let series = match extend {
                        Some(extend) if plain => {
                            series(&cells, kind(code), date1904, extend, alone)
                        }
                        _ => Series::Copy,
                    };
                    (start, n, series)
                })
                .collect();
            let mut part_of = vec![0; len as usize];
            for (i, (start, n, _)) in parts.iter().enumerate() {
                part_of[*start..start + n].fill(i);
            }
            for i in range.clone() {
                let offset = i64::from(i) - i64::from(base);
                if (0..len).contains(&offset) {
                    continue;
                }
                let at = place(line, i);
                if filtered && s.hidden_rows.contains(at.row) {
                    continue;
                }
                let inside = offset.rem_euclid(len) as usize;
                let round = offset.div_euclid(len);
                let source = places[inside];
                let cell = match self.cell_shown(sheet, source).as_deref() {
                    Some(c) => {
                        let (start, n, series) = &parts[part_of[inside]];
                        let nth = round * *n as i64 + (inside - start) as i64;
                        let mut new = c.clone();
                        if let Some(f) = &c.formula {
                            let rows = i64::from(at.row) - i64::from(source.row);
                            let cols = i64::from(at.col) - i64::from(source.col);
                            let to = |f: &str| shift_formula(f, rows, cols);
                            new.formula = Some(match extend {
                                Some(_) => to(&self.next_columns(sheet, source, f, cols)),
                                None => to(f),
                            });
                        } else {
                            new.value = series.value(nth, c, date1904);
                        }
                        Some(new)
                    }
                    None => {
                        let style = s.style_at(source);
                        (style != s.band_style(at)).then(|| Cell {
                            style,
                            ..Cell::default()
                        })
                    }
                };
                if cell.is_some() || s.cells.contains_key(&at) {
                    cells.push((at, cell));
                }
            }
        }
        let skip = |row| filtered && s.hidden_rows.contains(row);
        let sparks = self.sparks_filled(sheet, from, to, skip);
        let ops = sparks.map(|groups| SheetOp::SetPart {
            sheet,
            part: SheetPart::Sparks(groups),
        });
        self.put("Fill", sheet, cells, ops.into_iter().collect())
    }

    /// Where a double click on the fill handle fills `r` to: down as far as
    /// the column beside it, or the one at its right, has content.
    pub fn fill_down_to(&self, sheet: usize, r: Rect) -> Rect {
        let filled = |row, col| self.has_value(sheet, CellRef { row, col });
        let beside = r.left.checked_sub(1).into_iter().chain([r.right + 1]);
        let end = beside
            .filter(|col| filled(r.bottom, *col))
            .map(|col| {
                let mut row = r.bottom;
                while filled(row + 1, col) {
                    row += 1;
                }
                row
            })
            .find(|row| *row > r.bottom);
        // Never over what is there already.
        let mut bottom = r.bottom;
        while bottom < end.unwrap_or(r.bottom) {
            let next = Rect {
                top: bottom + 1,
                bottom: bottom + 1,
                ..r
            };
            if !self.is_blank(sheet, next) {
                break;
            }
            bottom += 1;
        }
        Rect { bottom, ..r }
    }
}
