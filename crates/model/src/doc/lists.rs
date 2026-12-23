//! Lists: their definitions, and the numbers and bullets that show.

use super::*;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum NumFormat {
    Decimal,
    /// 01, 02, ...
    DecimalZero,
    UpperRoman,
    LowerRoman,
    UpperLetter,
    LowerLetter,
    /// 1st, 2nd, ...
    Ordinal,
    /// Devanagari digits: १, २, ...
    Devanagari,
    Bullet,
    None,
    /// Any other Word format, by its name in files. These have labels of
    /// their own, and the rest is labelled as decimal: `hindiVowels` (which
    /// counts क, ख, ग), `hindiConsonants` (अ, आ, इ), `hindiCounting` (एक,
    /// दो), `cardinalText` (One), `ordinalText` (First), `numberInDash`,
    /// `decimalEnclosedCircle`, `chicago` (*, †, ‡, §) and `hex`.
    Other(String),
}

/// What stands between a label and the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum LabelEnd {
    #[default]
    Tab,
    Space,
    Nothing,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Level {
    pub start: u32,
    pub format: NumFormat,
    /// Label template: `%1` to `%9` stand for the counters of levels 1 to 9.
    pub text: String,
    /// Shows every counter in the label as a decimal number.
    pub legal: bool,
    /// After a paragraph at a level above this one restarts the counter;
    /// `None` restarts after any higher level, `Some(0)` never restarts.
    pub restart: Option<u8>,
    pub end: LabelEnd,
    /// Whether the label starts, is centred or ends where the paragraph's
    /// first line starts.
    pub align: Align,
    /// The id of the paragraph style whose paragraphs have this level, as in
    /// numbered headings. The style names the list too.
    pub style: Option<String>,
    pub para: ParaFormat,
    pub chars: CharFormat,
    /// The markup this level was read from.
    pub origin: Option<Arc<str>>,
}

impl Level {
    pub fn new(format: NumFormat, text: &str) -> Self {
        Level {
            start: 1,
            format,
            text: text.into(),
            legal: false,
            restart: None,
            end: LabelEnd::Tab,
            align: Align::Left,
            style: None,
            para: ParaFormat::default(),
            chars: CharFormat::default(),
            origin: None,
        }
    }

    fn indented(mut self, left: Twips, hanging: Twips) -> Self {
        self.para.indent_left = Some(left);
        self.para.indent_first = Some(-hanging);
        self
    }
}

/// A list definition, shared by the list instances that use it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct AbstractNum {
    /// Up to nine levels.
    pub levels: Vec<Level>,
    /// A list style that has the levels, if this definition only points to
    /// one. It stays in the file.
    pub style_link: Option<String>,
    pub origin: Option<Arc<str>>,
}

/// A list instance. Instances of one definition share their counters
/// unless they restart a level.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Num {
    pub abstract_id: u32,
    /// Level to start value: the instance restarts these levels where it is
    /// first used.
    pub start_overrides: BTreeMap<u8, u32>,
    /// Levels that differ from the definition's.
    pub levels: BTreeMap<u8, Level>,
    pub origin: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Numbering {
    pub abstracts: BTreeMap<u32, AbstractNum>,
    pub nums: BTreeMap<u32, Num>,
}

/// The kinds of list that a menu offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ListPreset {
    /// •, ◦, ▪
    Bullets,
    /// 1. a) i.
    Numbers,
    /// १. क) i.
    Devanagari,
    /// 1. 1.1. 1.1.1.
    Multilevel,
    /// १. १.१. १.१.१.
    DevanagariMultilevel,
    /// I. A. 1. a)
    Outline,
    /// 1, 1.1, 1.1.1, for [`Doc::number_headings`].
    Headings,
}

impl ListPreset {
    /// Nine levels, indented as Word does.
    pub fn levels(self) -> Vec<Level> {
        use NumFormat::*;
        let consonants = || Other("hindiVowels".into());
        // The counters of all levels so far.
        let path = |i: usize| {
            let all: Vec<String> = (1..=i + 1).map(|n| format!("%{n}")).collect();
            all.join(".")
        };
        let stepped = |i: usize, l: Level| l.indented(720 * (i as Twips + 1), 360);
        let cycle = |i: usize, all: [(NumFormat, &str); 3]| {
            let (format, end) = all[i % 3].clone();
            stepped(i, Level::new(format, &format!("%{}{end}", i + 1)))
        };
        // Word's indents for labels that grow.
        const LEFT: [Twips; 9] = [360, 792, 1224, 1728, 2232, 2736, 3240, 3744, 4320];
        const HANGING: [Twips; 9] = [360, 432, 504, 648, 792, 936, 1080, 1224, 1440];
        let grown = |i: usize, format: NumFormat| {
            Level::new(format, &format!("{}.", path(i))).indented(LEFT[i], HANGING[i])
        };
        let level = |i: usize| match self {
            ListPreset::Bullets => stepped(i, Level::new(Bullet, ["•", "◦", "▪"][i % 3])),
            ListPreset::Numbers => {
                cycle(i, [(Decimal, "."), (LowerLetter, ")"), (LowerRoman, ".")])
            }
            ListPreset::Devanagari => cycle(
                i,
                [(Devanagari, "."), (consonants(), ")"), (LowerRoman, ".")],
            ),
            ListPreset::Multilevel => grown(i, Decimal),
            ListPreset::DevanagariMultilevel => grown(i, Devanagari),
            ListPreset::Outline => {
                let (format, end) = match i {
                    0 => (UpperRoman, "."),
                    1 => (UpperLetter, "."),
                    2 => (Decimal, "."),
                    3 => (LowerLetter, ")"),
                    _ => ([Decimal, LowerLetter, LowerRoman][(i - 4) % 3].clone(), ")"),
                };
                let text = format!("%{}{end}", i + 1);
                Level::new(format, &text).indented(360 * (i as Twips + 1), 360)
            }
            ListPreset::Headings => {
                let left = 432 + 144 * i as Twips;
                Level::new(Decimal, &path(i)).indented(left, left)
            }
        };
        (0..9).map(level).collect()
    }
}

impl Doc {
    /// The definition that has the levels of a list instance, and its id.
    pub(crate) fn list_definition(&self, num: u32) -> Option<(u32, &AbstractNum)> {
        let find = |num: u32| {
            let id = self.numbering.nums.get(&num)?.abstract_id;
            Some((id, self.numbering.abstracts.get(&id)?))
        };
        let (id, def) = find(num)?;
        let linked = || {
            let style = self.styles.get(def.style_link.as_ref()?)?;
            find(style.para.list?)
        };
        match def.levels.is_empty() {
            true => linked().or(Some((id, def))),
            false => Some((id, def)),
        }
    }

    /// A level of a list instance, with the instance's overrides.
    pub fn list_level(&self, num: u32, level: u8) -> Option<&Level> {
        let own = self.numbering.nums.get(&num)?.levels.get(&level);
        own.or_else(|| self.list_definition(num)?.1.levels.get(usize::from(level)))
    }

    /// The visible list label of every numbered paragraph, such as `2.` or
    /// `•`, computed in one pass in reading order. The body and every
    /// other story count on their own.
    pub fn list_labels(&self) -> HashMap<BlockId, String> {
        let mut out = HashMap::new();
        for story in self.stories() {
            self.label_story(story, &mut out);
        }
        out
    }

    fn label_story(&self, story: Container, out: &mut HashMap<BlockId, String>) {
        let mut counters: HashMap<u32, [Option<u32>; 9]> = HashMap::new();
        // The levels of each instance met so far.
        let mut lists: HashMap<u32, Option<(u32, Vec<&Level>)>> = HashMap::new();
        for id in self.blocks_within(story) {
            let Some(p) = self.paragraph(id) else {
                continue;
            };
            let f = self.resolve_para(&p.format);
            let (Some(num), level) = (f.list, f.list_level.unwrap_or(0)) else {
                continue;
            };
            let first = !lists.contains_key(&num);
            let list = lists.entry(num).or_insert_with(|| {
                let (id, def) = self.list_definition(num)?;
                let levels = 0..def.levels.len() as u8;
                Some((id, levels.filter_map(|l| self.list_level(num, l)).collect()))
            });
            let Some((definition, levels)) = list else {
                continue;
            };
            let level = usize::from(level.min(8));
            let Some(lvl) = levels.get(level) else {
                continue;
            };
            let c = counters.entry(*definition).or_insert([None; 9]);
            if first && let Some(n) = self.numbering.nums.get(&num) {
                for (&l, &start) in &n.start_overrides {
                    if let Some(slot) = c.get_mut(usize::from(l)) {
                        // One below the start, so the next use shows it.
                        *slot = Some(start.wrapping_sub(1));
                    }
                }
            }
            c[level] = Some(match c[level] {
                Some(v) => v.wrapping_add(1),
                None => lvl.start,
            });
            for (deeper, slot) in c.iter_mut().enumerate().skip(level + 1) {
                let restart = levels.get(deeper).and_then(|l| l.restart);
                // `restart` counts levels from 1: it restarts after a
                // paragraph at that level or a higher one.
                if restart.is_none_or(|r| r != 0 && level < usize::from(r)) {
                    *slot = None;
                }
            }
            out.insert(id, format_label(lvl, c, levels));
        }
    }

    /// The visible list label of one paragraph, if it is in a list.
    pub fn list_label(&self, id: BlockId) -> Option<String> {
        self.list_labels().remove(&id)
    }
}

fn format_label(lvl: &Level, counters: &[Option<u32>; 9], levels: &[&Level]) -> String {
    if lvl.format == NumFormat::Bullet {
        return lvl.text.chars().map(bullet_char).collect();
    }
    let mut out = String::new();
    let mut chars = lvl.text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%'
            && let Some(d) = chars.peek().and_then(|d| d.to_digit(10))
            && (1..=9).contains(&d)
        {
            chars.next();
            let i = d as usize - 1;
            let Some(level) = levels.get(i) else { continue };
            let value = counters[i].unwrap_or(level.start);
            let format = if lvl.legal && level.format != NumFormat::None {
                &NumFormat::Decimal
            } else {
                &level.format
            };
            out.push_str(&format_number(value, format));
        } else {
            out.push(c);
        }
    }
    out
}

/// Symbol-font bullets as the Unicode characters they draw.
pub fn bullet_char(c: char) -> char {
    match c {
        '\u{F0B7}' => '•',
        '\u{F0A7}' => '▪',
        '\u{F0A8}' => '□',
        '\u{F0D8}' => '➢',
        '\u{F0FC}' => '✓',
        '\u{F076}' => '❖',
        '\u{F06E}' => '■',
        '\u{F06F}' => '□',
        c => c,
    }
}

/// A counter value in a numbering format.
pub fn format_number(n: u32, format: &NumFormat) -> String {
    match format {
        NumFormat::Decimal => n.to_string(),
        NumFormat::DecimalZero if n < 10 => format!("0{n}"),
        NumFormat::DecimalZero => n.to_string(),
        NumFormat::UpperRoman => roman(n),
        NumFormat::LowerRoman => roman(n).to_lowercase(),
        NumFormat::UpperLetter => letters(n, 'A', 26, 780),
        NumFormat::LowerLetter => letters(n, 'a', 26, 780),
        NumFormat::Ordinal => {
            let suffix = match (n % 10, n % 100) {
                (_, 11..=13) => "th",
                (1, _) => "st",
                (2, _) => "nd",
                (3, _) => "rd",
                _ => "th",
            };
            format!("{n}{suffix}")
        }
        NumFormat::Devanagari => n
            .to_string()
            .chars()
            .map(|d| char::from_u32(0x0966 + d.to_digit(10).unwrap_or(0)).unwrap_or(d))
            .collect(),
        NumFormat::Bullet | NumFormat::None => String::new(),
        NumFormat::Other(name) => match name.as_str() {
            // Word has these two the wrong way round.
            "hindiVowels" => letters(n, 'क', 37, 304),
            "hindiConsonants" => {
                // The last two are signs, which need a letter.
                let letter = letters(n, 'अ', 18, 304);
                letter.replace('\u{0915}', "अं").replace('\u{0916}', "अः")
            }
            "hindiCounting" => hindi_words(n),
            "cardinalText" => capital(english_words(n)),
            "ordinalText" => capital(english_ordinal(n)),
            "numberInDash" => format!("- {n} -"),
            "hex" => format!("{n:X}"),
            "decimalEnclosedCircle" => match n {
                1..=20 => char::from_u32(0x245F + n).map_or(n.to_string(), String::from),
                _ => n.to_string(),
            },
            "chicago" if n > 0 => {
                let sign = ["*", "†", "‡", "§"][(n as usize - 1) % 4];
                sign.repeat(((n as usize - 1) / 4 + 1).min(100))
            }
            _ => n.to_string(),
        },
    }
}

/// Word's Roman numerals; zero and values above 3999 show as decimals.
fn roman(mut n: u32) -> String {
    if n == 0 || n > 3999 {
        return n.to_string();
    }
    const TABLE: [(u32, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut out = String::new();
    for (v, s) in TABLE {
        while n >= v {
            out.push_str(s);
            n -= v;
        }
    }
    out
}

/// Word's numbering with `count` letters from `first`: A..Z, then AA..ZZ,
/// AAA.. (the letter repeats), and from the start again after `all`.
fn letters(n: u32, first: char, count: u32, all: u32) -> String {
    if n == 0 {
        return String::new();
    }
    let n = (n - 1) % all;
    let letter = char::from_u32(first as u32 + n % count).unwrap_or(first);
    std::iter::repeat_n(letter, (n / count + 1) as usize).collect()
}

fn capital(s: String) -> String {
    let mut chars = s.chars();
    let first = chars.next().map(|c| c.to_ascii_uppercase());
    first.into_iter().chain(chars).collect()
}

const SMALL: &str = "zero one two three four five six seven eight nine ten eleven twelve \
    thirteen fourteen fifteen sixteen seventeen eighteen nineteen";
const TENS: &str = "twenty thirty forty fifty sixty seventy eighty ninety";

fn word(list: &str, i: u32) -> &str {
    list.split(' ').nth(i as usize).unwrap_or_default()
}

/// Hundreds and thousands around the words of a language for 0 to 99.
fn spelled(n: u32, hundred: &str, thousand: &str, small: &dyn Fn(u32) -> String) -> String {
    let below = |n: u32| -> Vec<String> {
        let mut out = Vec::new();
        if n >= 100 {
            out.push(format!("{} {hundred}", small(n / 100)));
        }
        if !n.is_multiple_of(100) {
            out.push(small(n % 100));
        }
        out
    };
    let mut out = Vec::new();
    if n >= 1000 {
        out.push(format!("{} {thousand}", below(n / 1000).join(" ")));
    }
    out.extend(below(n % 1000));
    match n {
        0 => small(0),
        _ => out.join(" "),
    }
}

fn english_words(n: u32) -> String {
    if n > 999_999 {
        return n.to_string();
    }
    spelled(n, "hundred", "thousand", &|n| match (n / 10, n % 10) {
        (0 | 1, _) => word(SMALL, n).to_string(),
        (t, 0) => word(TENS, t - 2).to_string(),
        (t, u) => format!("{}-{}", word(TENS, t - 2), word(SMALL, u)),
    })
}

fn english_ordinal(n: u32) -> String {
    let all = english_words(n);
    let at = all.rfind([' ', '-']).map_or(0, |i| i + 1);
    let (start, last) = all.split_at(at);
    let last = match last {
        "one" => "first".into(),
        "two" => "second".into(),
        "three" => "third".into(),
        "five" => "fifth".into(),
        "eight" => "eighth".into(),
        "nine" => "ninth".into(),
        "twelve" => "twelfth".into(),
        w => match w.strip_suffix('y') {
            Some(w) => format!("{w}ieth"),
            None => format!("{w}th"),
        },
    };
    format!("{start}{last}")
}

/// 1 to 99 as Word spells them.
const HINDI: &str = "एक दो तीन चार पाँच छः सात आठ नौ दस ग्यारह बारह तेरह चौदह पंद्रह सोलह \
    सत्रह अठ्ठारह उन्नीस बीस इक्कीस बाईस तेईस चौबीस पच्चीस छब्बीस सत्ताईस \
    अठ्ठाईस उन्तीस तीस इक्तीस बत्तीस तैंतीस चौंतीस पैंतीस छतीस सैंतीस \
    अड़तीस उन्तालीस चालीस इक्तालीस बयालीस तैतालीस चवालीस पैंतालीस छियालीस \
    सत्तालीस अड़तालीस उन्चास पचास इकावन बावन तिरपन चौवन पचपन छप्पन सत्तावन \
    अठ्ठावन उनसठ साठ इकसठ बासठ तिरसठ चौंसठ पैंसठ छियासठ सड़सठ अड़सठ उनहत्तर \
    सत्तर एकहत्तर बहत्तर तिहत्तर चौहत्तर पछत्तर छिहत्तर सतहत्तर अठहत्तर \
    उन्नासी अस्सी इक्यासी बयासी तिरासी चौरासी पचासी छियासी सत्तासी अठ्ठासी \
    नवासी नब्बे इक्यानवे बानवे तिरानवे चौरानवे पछानवे छ्यानवे सत्तानवे \
    अठ्ठानवे निन्यानवे";

fn hindi_words(n: u32) -> String {
    if n == 0 || n > 99_999 {
        return n.to_string();
    }
    spelled(n, "सौ", "हजार", &|n| {
        word(HINDI, n - 1).to_string()
    })
}
