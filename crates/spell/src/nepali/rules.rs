//! How Nepali words are built: what is written onto a noun, and the forms of
//! the verbs. No word list here; the tool that makes the word list uses this
//! module as well.

use std::collections::HashSet;
use std::sync::LazyLock;

/// Brings together what looks the same to a reader: joiners go away, and signs
/// typed in two parts become one. `काे` (ा + े) is `को`.
pub fn normalise(word: &str) -> String {
    let mut out: Vec<char> = Vec::with_capacity(word.len() / 3 + 1);
    for c in word.chars() {
        let c = match c {
            '\u{200c}' | '\u{200d}' | '\u{ad}' => continue,
            '\u{958}' => 'क',
            '\u{959}' => 'ख',
            '\u{95a}' => 'ग',
            '\u{95b}' => 'ज',
            '\u{95e}' => 'फ',
            '\u{929}' => 'न',
            '\u{931}' => 'र',
            _ => c,
        };
        let joined = match (out.last(), c) {
            (Some('ा'), 'े') | (Some('े'), 'ा') => 'ो',
            (Some('ा'), 'ै') | (Some('ै'), 'ा') => 'ौ',
            (Some('अ'), 'ा') => 'आ',
            (Some('आ'), 'े') | (Some('अ'), 'ो') => 'ओ',
            (Some('आ'), 'ै') | (Some('अ'), 'ौ') => 'औ',
            (Some('ए'), 'े') => 'ऐ',
            (Some('ं'), 'ँ') | (Some('ँ'), 'ं') => 'ँ',
            (Some('ड'), '\u{93c}') => '\u{95c}',
            (Some('ढ'), '\u{93c}') => '\u{95d}',
            // The other letters with a dot below are the plain ones in Nepali.
            (_, '\u{93c}') => continue,
            // The nasal sign was typed before the vowel sign.
            (Some(&sign @ ('ँ' | 'ं')), 'ा'..='ौ') => {
                out.pop();
                out.push(c);
                out.push(sign);
                continue;
            }
            _ => {
                out.push(c);
                continue;
            }
        };
        out.pop();
        out.push(joined);
    }
    out.into_iter().collect()
}

pub fn encode(word: &str) -> Option<Vec<u8>> {
    let label = |c| match c {
        '\u{901}'..='\u{97f}' => Some((c as u32 - 0x900) as u8),
        _ => None,
    };
    word.chars().map(label).collect()
}

pub fn decode(word: &[u8]) -> String {
    let letter = |&b: &u8| char::from_u32(0x900 + u32::from(b)).unwrap_or('?');
    word.iter().map(letter).collect()
}

/// Written onto nouns, pronouns, names and many verb forms, also several one
/// after the other: घर-हरू-को-लागि, यहाँ-बाट-सम्म.
pub const POSTPOSITIONS: &[&str] = &[
    "ले",
    "लाई",
    "को",
    "का",
    "की",
    "मा",
    "बाट",
    "कै",
    "मै",
    "बाटै",
    "देखि",
    "देखिनै",
    "सम्म",
    "सम्मै",
    "सँग",
    "सँगै",
    "संग",
    "संगै",
    "सित",
    "सितै",
    "द्वारा",
    "तर्फ",
    "तिर",
    "तिरै",
    "भित्र",
    "भित्रै",
    "बाहिर",
    "माथि",
    "मुनि",
    "मुन्तिर",
    "पछि",
    "अघि",
    "अगाडि",
    "पछाडि",
    "अगावै",
    "बिना",
    "विना",
    "विरुद्ध",
    "भन्दा",
    "प्रति",
    "लगायत",
    "सहित",
    "रहित",
    "बारे",
    "मार्फत",
    "मार्फत्",
    "अनुसार",
    "अनुरूप",
    "जस्तो",
    "जस्ता",
    "जस्ती",
    "जस्तै",
    "समेत",
    "मध्ये",
    "बीच",
    "बिच",
    "बीचै",
    "स्थित",
    "अन्तर्गत",
    "सम्बन्धी",
    "निकट",
    "नजिक",
    "नजिकै",
    "वरिपरि",
    "वरपर",
    "माझ",
    "समक्ष",
    "सामु",
    "सामुन्ने",
    "पश्चात्",
    "पश्चात",
    "पूर्व",
    "पर्यन्त",
    "वापत",
    "बापत",
    "बाहेक",
    "योग्य",
    "युक्त",
    "मुक्त",
    "पूर्ण",
    "पूर्वक",
    "विहीन",
    "हीन",
    "मुखी",
    "केन्द्रित",
    "आधारित",
    "जन्य",
    "कालीन",
    "व्यापी",
    "स्तरीय",
    "वासी",
    "बासी",
    "वाला",
    "वाली",
    "भरि",
    "भर",
    "पिच्छे",
    "चाहिँ",
    "चाहिं",
    "चैँ",
    "नै",
    "पनि",
    "मात्र",
    "मात्रै",
    "पट्टि",
    "तुल्य",
    "ताका",
    "जी",
    "ज्यू",
    "लगत्तै",
    "उपर",
    "उपरान्त",
    "रूपी",
    "रूपमा",
    "रुपमा",
    "जति",
    "जत्तिकै",
    "झैँ",
    "झैं",
    "सरह",
    "समान",
    "बमोजिम",
    "मुताबिक",
    "गण",
    "वर्ग",
    "खेरि",
    "ताकै",
    "अन्तर्गतै",
    "लायक",
    "निम्ति",
    "लागि",
    "वटा",
    "वटै",
    "जना",
    "जनै",
    "पटक",
    "चोटि",
    "वर्षीय",
    "बर्षीय",
    "नेर",
    "नेरै",
    "अतिरिक्त",
    "भएको",
    "रहेको",
    "गरी",
    "बेला",
    "अवधि",
    "मार्फतै",
    "छेउ",
    "किनार",
    "मूलक",
    "निर्मित",
    "लक्षित",
    "प्रेमी",
    "कर्मी",
    "विरोधी",
    "नजीक",
    "सँगसँगै",
    "समेतै",
    "सम्बद्ध",
    "वाट",
];

/// Written directly onto the noun, before any postposition.
pub const PLURALS: &[&str] = &["हरू", "हरु"];

/// Spellings that are not in the school dictionary but that half of the
/// newspapers use. They count as wrong only in the strict setting.
pub const TOLERATED: &[(&str, &str)] = &[("हरु", "हरू"), ("रुप", "रूप"), ("संग", "सँग"), ("बिच", "बीच")];

static BY_LENGTH: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let mut all = POSTPOSITIONS.to_vec();
    all.sort_by_key(|p| std::cmp::Reverse(p.len()));
    all
});

/// Calls `f` with every beginning of `word` that can be the word itself, from
/// the longest to the shortest, until it says `true`. A plural ends the
/// search: nothing stands between a noun and its plural.
pub fn stems(word: &str, f: &mut dyn FnMut(&str) -> bool) -> bool {
    peel(word, 5, f)
}

fn peel(word: &str, depth: u8, f: &mut dyn FnMut(&str) -> bool) -> bool {
    if f(word) {
        return true;
    }
    for plural in PLURALS {
        if let Some(stem) = word.strip_suffix(plural).filter(|s| long_enough(s)) {
            return f(stem);
        }
    }
    // The stress on a word: घर, घरै; एउटा, एउटै.
    if let Some(stem) = word.strip_suffix('ै').filter(|s| long_enough(s))
        && (f(stem) || f(&format!("{stem}ा")))
    {
        return true;
    }
    depth > 0
        && BY_LENGTH.iter().any(|post| {
            let stem = word.strip_suffix(post).filter(|s| long_enough(s));
            stem.is_some_and(|stem| peel(stem, depth - 1, f))
        })
}

/// A lone letter takes nothing but the pronoun म and a few names of letters.
fn long_enough(stem: &str) -> bool {
    stem.chars().nth(1).is_some() || matches!(stem, "म" | "छ" | "त" | "ऊ" | "यो" | "ए")
}

/// The last letters of a verb stem decide which endings it takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Conjugation {
    /// गर्, बस्: kept without the last halant.
    Consonant = 0,
    /// खा, जा, धु.
    Vowel = 1,
    /// आउ, पठाउ, पिउ: kept without the उ.
    Glide = 2,
    /// उभि, बिर्सि, and the passive of all others: गरि.
    Middle = 3,
}

impl Conjugation {
    pub const ALL: [Self; 4] = [Self::Consonant, Self::Vowel, Self::Glide, Self::Middle];
}

type Forms = HashSet<&'static str>;

struct Endings {
    of: [Forms; 4],
    /// Whole forms of हुनु and पर्नु that follow the infinitive: गर्नु-भएको.
    after_infinitive: Forms,
}

/// Endings after a stem that ends in a vowel, by the person they belong to.
const PRESENT: &str = "छ छन् छु छौं छौँ छौ छस् छे छिन् छिस् छेस्";
const HABIT: &str = "थ्यो थे थें थेँ थ्यौं थ्यौँ थ्यौ थिन् थी थिस् थिइन् थ्यौ";
const NEGATIVE: &str = "दैन दैनन् दिन दिनँ दैनौं दैनौँ दैनौ दैनस् दिनन् दैनथ्यो दैनथे दैनथें दैनथेँ दैनथिन् दैनथ्यौं दैनथ्यौँ";
const WHILE: &str = "दा दै दो दी दाको दाका दाकी दादेखि दासम्म दासमेत दाखेरि दाहुँदै";
const INFINITIVE: &str =
    "न नु ने ना नेछ नेछन् नेछु नेछौं नेछौँ नेछौ नेछस् नेछिन् नेछैन नेछैनन् नेथ्यो नेथे नेर ने नुपूर्व नुको नुका";
/// After the stem of the past: गर-ेको, खा-एको.
const PAST: &str = "को का की कै";

const BE: &str = "भयो भो भए भएन भएनन् भएको भएका भएकी भएकै भई भइन् भइन भएर भएमा भएपछि भएछ भएथ्यो भएदेखि भएसम्म \
    भैसकेको भइसकेको भइसकेका भइसक्यो भइरहेको भइरहेका हुन्छ हुन्न हुने हुनेछ हुनेछन् हुनेछैन हुन हुनु हुँदै हुँदा हुँदैन \
    हुन्थ्यो हुँदैनथ्यो होस् होला होओस् हुँदाको हुनुहुन्छ हुनेहरू हुनेहरु पर्छ पर्दछ पर्ने पर्नेछ पर्यो पर्थ्यो पर्दा पर्दैन पर्दै पर्ला पर्नु पर्न परेको \
    परेका परे परेन परी परेमा परेर पर्नाले पर्दैनथ्यो पर्नेमा हुदैन हुदै हुदा थियो भनेको भन्दा भन्ने";

fn leak(forms: Vec<String>) -> Forms {
    forms.into_iter().map(|form| &*form.leak()).collect()
}

static ENDINGS: LazyLock<Endings> = LazyLock::new(|| {
    let consonant = {
        let mut out: Vec<String> = Vec::new();
        let mut half = |list: &str| out.extend(list.split_whitespace().map(|e| format!("्{e}")));
        half(INFINITIVE);
        half(PRESENT);
        half(HABIT);
        half(NEGATIVE);
        half(WHILE);
        half("दछ दछन् दछु दछौं दछौ दथ्यो यो यौ यौं यौँ यौं ला लान् लिन् लास् लौ लौं लाउ नाले नेहरू नेहरु दिनु");
        out.extend(PAST.split(' ').map(|e| format!("े{e}")));
        let own = "े ें ेँ ेर ेछ ेछन् ेछौ ेथ्यो ेथे ेन ेनन् ेनौं ेनौँ ेनौ ेनस् िन् िन िनन् िनँ िस् ेस् ी ू ौं ौँ ऊँ ुँ ूँ ुन् ून् ोस् ेमा ेपछि ेदेखि े पनि िनछ ेसम्म ेसरी ेजति ेबापत ेवापत ौंला ौँला ौला ुँला उँला";
        out.extend(own.split_whitespace().map(str::to_owned));
        // The command: गर.
        out.push(String::new());
        out.push("्".to_owned());
        out
    };
    // What खा, जा and उभि have in common.
    let after_vowel = || {
        let mut out: Vec<String> = Vec::new();
        let mut plain = |list: &str, before: &str| {
            out.extend(list.split_whitespace().map(|e| format!("{before}{e}")));
        };
        plain(INFINITIVE, "");
        plain(PRESENT, "न्");
        plain(HABIT, "न्");
        plain("न ", "न्");
        for nasal in ["ँ", "ं", ""] {
            plain(NEGATIVE, nasal);
            plain(WHILE, nasal);
            plain("दछ दछन् दछु दछौं दछौ", nasal);
        }
        plain(PAST, "ए");
        plain(
            "ए एँ एं एर एछ एछन् एथ्यो एथे एन एनन् एनौं एनौँ एनौ एमा एपछि एदेखि एसम्म इन् इन इस् यो यौ यौं यौँ ई ओस् ऊन् उन् ऊ ऊँ उँ औं औँ ला लान् लिन् लास् औंला औँला नाले नेहरू नेहरु",
            "",
        );
        out
    };
    let glide = {
        let mut out: Vec<String> = Vec::new();
        let mut plain = |list: &str, before: &str| {
            out.extend(list.split_whitespace().map(|e| format!("{before}{e}")));
        };
        plain(INFINITIVE, "उ");
        for nasal in ["ँ", "ं", ""] {
            plain(PRESENT, &format!("उ{nasal}"));
            plain(NEGATIVE, &format!("उ{nasal}"));
            plain(WHILE, &format!("उ{nasal}"));
            plain("दछ दछन् दछु दछौं दछौ", &format!("उ{nasal}"));
        }
        plain(HABIT, "उँ");
        plain(HABIT, "उ");
        plain(PAST, "ए");
        plain(
            "ए एँ एं एर एछ एछन् एथ्यो एथे एन एनन् एनौं एनौँ एनौ एमा एपछि एदेखि एसम्म इन् इन इस् यो यौ यौं यौँ ई इ ओस् ऊन् उन् ऊ ऊँ उँ औं औँ उ उला उलान् उलिन् औंला औँला उनाले उनेहरू उनेहरु",
            "",
        );
        out
    };
    let mut middle = after_vowel();
    middle.push(String::new());
    let of = [
        leak(consonant),
        leak(after_vowel()),
        leak(glide),
        leak(middle),
    ];
    Endings {
        of,
        after_infinitive: BE.split_whitespace().collect(),
    }
});

/// Verbs that are written onto another one: गरि-रहेको, गरि-दिनुभयो, भइ-सक्यो.
const HELPERS: &[(&str, Conjugation)] = &[
    ("रह", Conjugation::Consonant),
    ("सक", Conjugation::Consonant),
    ("दि", Conjugation::Middle),
    ("हाल", Conjugation::Consonant),
    ("राख", Conjugation::Consonant),
    ("छाड", Conjugation::Consonant),
    ("छोड", Conjugation::Consonant),
    ("पठा", Conjugation::Glide),
    ("ल्या", Conjugation::Glide),
    ("माग", Conjugation::Consonant),
    ("टोपल", Conjugation::Consonant),
    ("बस", Conjugation::Consonant),
    ("ला", Conjugation::Glide),
    ("हेर", Conjugation::Consonant),
];

/// Whether `ending` makes a right form of a verb stem of this kind.
pub fn is_verb_ending(kind: Conjugation, ending: &str) -> bool {
    verb_ending(kind, ending, 3)
}

fn verb_ending(kind: Conjugation, ending: &str, depth: u8) -> bool {
    use Conjugation::*;
    let endings = &*ENDINGS;
    if endings.of[kind as usize].contains(ending) {
        return true;
    }
    if depth == 0 {
        return false;
    }
    let infinitive = match kind {
        Consonant => "्नु",
        Vowel | Middle => "नु",
        Glide => "उनु",
    };
    if let Some(rest) = ending.strip_prefix(infinitive)
        && endings.after_infinitive.contains(rest)
    {
        return true;
    }
    // गरि-, खाइ-, पठाइ-: the passive, or another verb after it.
    let passive = match kind {
        Consonant => ending
            .strip_prefix('ि')
            .or_else(|| ending.strip_prefix('ी')),
        Vowel | Glide => ending
            .strip_prefix('इ')
            .or_else(|| ending.strip_prefix('ई')),
        Middle => Some(ending),
    };
    if let Some(rest) = passive {
        if kind != Middle && verb_ending(Middle, rest, depth - 1) {
            return true;
        }
        for (helper, kind) in HELPERS {
            if let Some(rest) = rest.strip_prefix(helper)
                && verb_ending(*kind, rest, depth - 1)
            {
                return true;
            }
        }
    }
    // गरा-: to have somebody do it.
    kind == Consonant
        && ending
            .strip_prefix('ा')
            .is_some_and(|rest| verb_ending(Glide, rest, depth - 1))
}

/// What a verb stem can look like, from a form that ends in the infinitive.
pub fn stem_of_infinitive(infinitive: &str) -> Option<(&str, Conjugation)> {
    let stem = infinitive
        .strip_suffix("नु")
        .or_else(|| infinitive.strip_suffix("ने"))?;
    if let Some(stem) = stem.strip_suffix('्') {
        return Some((stem, Conjugation::Consonant));
    }
    if let Some(stem) = stem.strip_suffix('उ') {
        return Some((stem, Conjugation::Glide));
    }
    match stem.chars().next_back()? {
        'ि' => Some((stem, Conjugation::Middle)),
        'ा' | 'ु' | 'ो' | 'े' => Some((stem, Conjugation::Vowel)),
        _ => None,
    }
}

/// Letters that sound alike or are mixed up, as one: words with the same key
/// are spellings of the same word.
pub fn sound_key(word: &str) -> String {
    let mut out = String::with_capacity(word.len());
    let chars: Vec<char> = word.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let next = chars.get(i + 1).copied();
        let c = match chars[i] {
            'ी' => 'ि',
            'ई' => 'इ',
            'ू' => 'ु',
            'ऊ' => 'उ',
            'श' | 'ष' => 'स',
            'व' => 'ब',
            'ण' => 'न',
            'ँ' | 'ं' => 'ं',
            'ङ' | 'ञ' | 'न' | 'म' if next == Some('्') && chars.get(i + 2) != Some(&'य') =>
            {
                // ङ्ग, ञ्च, न्त, म्ब are also written with ं.
                let after = chars.get(i + 2).copied().unwrap_or(' ');
                if is_stop(after) {
                    i += 2;
                    out.push('ं');
                    continue;
                }
                chars[i]
            }
            c => c,
        };
        out.push(c);
        i += 1;
    }
    if out.ends_with('्') {
        out.pop();
    }
    out
}

fn is_stop(c: char) -> bool {
    matches!(c, 'क'..='घ' | 'च'..='झ' | 'ट'..='ढ' | 'त'..='ध' | 'प'..='भ' | 'व')
}
