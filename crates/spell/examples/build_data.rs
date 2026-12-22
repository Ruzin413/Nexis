//! Makes the data files of this crate from open word lists and texts.
//! data/LICENSES.md says what they are and where they come from.
//!
//!     build_data count   <raw>          counts the words of the texts
//!     build_data english <raw> <data>   data/en.dawg
//!     build_data nepali  <raw> <data>   data/ne.dawg and data/ne-verbs.dawg
//!     build_data thesaurus <raw> <data> data/en-thesaurus.z, after `english`

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use ed_spell::nepali::rules::{self, Conjugation};
use ed_spell::token::{self, Script};
use ed_spell::{dawg, letters};

fn main() {
    let args: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    let words: Vec<&Path> = args.iter().map(PathBuf::as_path).collect();
    match words[..] {
        [what, raw] if what == Path::new("count") => count(raw),
        [what, raw, data] if what == Path::new("english") => english(raw, data),
        [what, raw, data] if what == Path::new("nepali") => nepali(raw, data),
        [what, raw, data] if what == Path::new("thesaurus") => thesaurus(raw, data),
        _ => println!("build_data count <raw> | english|nepali|thesaurus <raw> <data>"),
    }
}

/// How often a word stands in the texts, and how often not at the beginning of
/// a sentence, where a capital says something.
type Counts = HashMap<String, (u32, u32)>;

fn count(raw: &Path) {
    for (folder, script) in [("en", Script::Latin), ("ne", Script::Devanagari)] {
        let files = fs::read_dir(raw.join(folder)).expect("folder of texts");
        let files: Vec<PathBuf> = files
            .map(|file| file.expect("file").path())
            .filter(|path| path.extension().is_some_and(|e| e == "txt"))
            // Kept away for measuring.
            .filter(|path| !path.ends_with("c7.txt") && !path.ends_with("ic3.txt"))
            .collect();
        let parts: Vec<Counts> = std::thread::scope(|scope| {
            let threads: Vec<_> = files
                .iter()
                .map(|file| scope.spawn(move || count_file(file, script)))
                .collect();
            threads
                .into_iter()
                .map(|t| t.join().expect("counting"))
                .collect()
        });
        let mut all = Counts::new();
        for (word, (total, inside)) in parts.into_iter().flatten() {
            let entry = all.entry(word).or_default();
            entry.0 += total;
            entry.1 += inside;
        }
        let mut lines: Vec<String> = all
            .iter()
            .map(|(word, (total, inside))| format!("{word}\t{total}\t{inside}"))
            .collect();
        lines.sort();
        println!("{folder}: {} different words", lines.len());
        fs::write(raw.join(format!("{folder}.counts")), lines.join("\n")).expect("counts");
    }
}

fn count_file(path: &Path, script: Script) -> Counts {
    let bytes = fs::read(path).expect("text");
    let text = String::from_utf8_lossy(&bytes);
    let mut out = Counts::new();
    for line in text.lines() {
        let mut end = 0;
        for word in token::words(line) {
            let between = &line[end..word.range.start];
            let begins = end == 0 || between.contains(['.', '!', '?', ':', '"', '“', '।', '‘']);
            end = word.range.end;
            if word.skip || word.script != script {
                continue;
            }
            let typed = &line[word.range];
            let word = match script {
                Script::Devanagari => rules::normalise(typed),
                _ => letters::encode(typed)
                    .map(|w| letters::decode(&w))
                    .unwrap_or_default(),
            };
            if !word.is_empty() {
                let entry = out.entry(word).or_default();
                entry.0 += 1;
                entry.1 += u32::from(!begins);
            }
        }
    }
    out
}

fn read_counts(path: &Path) -> Counts {
    let text = fs::read_to_string(path).expect("run `count` first");
    let line = |line: &str| {
        let mut parts = line.split('\t');
        let word = parts.next()?.to_owned();
        Some((
            word,
            (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?),
        ))
    };
    text.lines().filter_map(line).collect()
}

/// Finds much more common words one letter away: `recieve` next to `receive`.
struct Neighbours {
    without_one: HashMap<Vec<char>, Vec<(Vec<char>, u32)>>,
}

impl Neighbours {
    fn new<'a>(words: impl Iterator<Item = (&'a str, u32)>) -> Self {
        let mut without_one: HashMap<Vec<char>, Vec<(Vec<char>, u32)>> = HashMap::new();
        for (word, count) in words {
            let word: Vec<char> = word.chars().collect();
            for short in shorter(&word) {
                without_one
                    .entry(short)
                    .or_default()
                    .push((word.clone(), count));
            }
        }
        Self { without_one }
    }

    /// The highest count of a word that is one letter away.
    fn best(&self, word: &str) -> u32 {
        let word: Vec<char> = word.chars().collect();
        let mut best = 0;
        for short in shorter(&word) {
            for (other, count) in self.without_one.get(&short).into_iter().flatten() {
                if *count > best && *other != word && one_apart(&word, other) {
                    best = *count;
                }
            }
        }
        best
    }
}

/// The word itself and the word without each one of its letters.
fn shorter(word: &[char]) -> Vec<Vec<char>> {
    let mut out: Vec<Vec<char>> = (0..word.len())
        .map(|i| [&word[..i], &word[i + 1..]].concat())
        .collect();
    out.push(word.to_vec());
    out.dedup();
    out
}

/// One letter more, less, other, or two neighbours swapped.
fn one_apart(a: &[char], b: &[char]) -> bool {
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[start..], &b[start..]);
    match (a, b) {
        ([_, a @ ..], [_, b @ ..]) if a == b => true,
        ([_, rest @ ..], b) if rest == b => true,
        (a, [_, rest @ ..]) if a == rest => true,
        ([x, y, a @ ..], [v, w, b @ ..]) => x == w && y == v && a == b,
        _ => false,
    }
}

fn step_of(count: u32) -> u8 {
    ((f64::from(count).log2() * 1.8 + 3.0) as u8).clamp(1, 41)
}

/// Right words that nobody wants to be offered.
const NEVER_OFFER: &[&str] = &[
    "fuck", "shit", "cunt", "nigg", "faggot", "bitch", "whore", "slut", "wank", "twat", "asshole",
    "arsehole", "bastard", "dyke", "retard", "spastic", "chink", "paki", "kike", "cock", "dick",
    "pussy", "tits", "penis", "vagina", "rape", "rapist", "porn", "anal", "anus", "turd", "piss",
];

/// Words that exist, or stand in some list, but are nearly always a slip.
const SLIPS: &[&str] = &[
    "wether",
    "curch",
    "stroy",
    "diaster",
    "specif",
    "withing",
    "internation",
    "intergrated",
    "interelated",
    "propellor",
    "propellors",
    "superceded",
    "midwifes",
    "lsat",
    "binominal",
    "causalities",
    "payed",
    "licencing",
    "licenced",
    "interbread",
    "lief",
    "florescent",
    "descendent",
    "conquerer",
    "useable",
    "calender",
    "calenders",
    "cant",
    "wont",
    "thier",
    "ot",
    "alot",
    "ect",
    "Enlish",
];

fn english(raw: &Path, data: &Path) {
    const BOTH: u8 = 0;
    const US: u8 = 1;
    const UK: u8 = 2;
    let folder = raw.join("scowl/final");
    // Where a word is right, and the commonest list it stands in.
    let mut words: HashMap<String, (bool, bool, u32)> = HashMap::new();
    let mut rare: HashSet<String> = HashSet::new();
    let mut variants: HashMap<String, (bool, bool)> = HashMap::new();
    for file in fs::read_dir(&folder).expect("SCOWL") {
        let path = file.expect("file").path();
        let name = path
            .file_name()
            .expect("name")
            .to_string_lossy()
            .into_owned();
        let Some((list, level)) = name.split_once('.') else {
            continue;
        };
        let level: u32 = level.parse().expect("level");
        let (kind, sort) = list.split_once('-').expect("kind");
        if sort == "roman-numerals" || sort == "hacker" {
            continue;
        }
        let (us, uk, variant) = match kind {
            "english" => (true, true, false),
            "american" => (true, false, false),
            "british" | "british_z" => (false, true, false),
            "variant_1" => (true, true, true),
            "british_variant_1" => (false, true, true),
            _ => continue,
        };
        let bytes = fs::read(&path).expect("list");
        let text: String = bytes.iter().map(|&b| b as char).collect();
        for word in text.lines().filter(|w| !w.ends_with("'s")) {
            let Some(word) = letters::encode(word).map(|w| letters::decode(&w)) else {
                continue;
            };
            if level > 70 {
                rare.insert(word);
            } else if variant {
                let entry = variants.entry(word).or_default();
                entry.0 |= us;
                entry.1 |= uk;
            } else {
                let entry = words.entry(word).or_insert((false, false, 99));
                *entry = (entry.0 | us, entry.1 | uk, entry.2.min(level));
            }
        }
    }
    for line in fs::read_to_string(data.join("en-extra.txt"))
        .expect("en-extra.txt")
        .lines()
    {
        let line = line.split('#').next().unwrap_or_default();
        for word in line.split_whitespace() {
            let level = words.get(word).map_or(60, |w| w.2);
            words.insert(word.to_owned(), (true, true, level));
        }
    }
    for slip in SLIPS {
        words.remove(*slip);
        variants.remove(*slip);
    }
    let counts = read_counts(&raw.join("en.counts"));
    let count = |word: &str| {
        let own = counts.get(word).map_or(0, |c| c.0);
        // A word at the beginning of a sentence.
        if !word.starts_with(|c: char| c.is_lowercase()) {
            return own;
        }
        own + counts.get(&letters::capital(word)).map_or(0, |c| c.0 - c.1)
    };

    // Words the lists do not have, when the texts have them often enough and
    // they are not a slip in a common word.
    let known: Vec<(String, u32)> = words
        .keys()
        .map(|w| (w.to_lowercase(), count(w)))
        .filter(|w| w.1 > 100)
        .collect();
    let near = Neighbours::new(known.iter().map(|(w, n)| (w.as_str(), *n)));
    // The texts have the common slips often enough to look right.
    let pairs = fs::read_to_string(data.join("autocorrect.txt")).expect("autocorrect.txt");
    let pairs = pairs.lines().filter_map(|line| line.split_once('\t'));
    let mut slips: HashSet<String> = pairs.map(|(typed, _)| typed.to_lowercase()).collect();
    let short = words.keys().filter(|w| w.contains('\''));
    slips.extend(SLIPS.iter().map(|w| w.to_lowercase()));
    slips.extend(short.map(|w| w.replace('\'', "").to_lowercase()));
    let mut added: Vec<(String, u32)> = Vec::new();
    for (word, &(total, inside)) in &counts {
        let lower = word.to_lowercase();
        let small = counts.get(&lower).map_or(0, |c| c.0);
        let length = word.chars().count();
        if words.contains_key(word)
            || variants.contains_key(word)
            || word.contains('\'')
            || length < 2
            || slips.contains(&lower)
            || lower.starts_with("nbsp")
        {
            continue;
        }
        let capital = letters::case_of(word) == letters::Case::First;
        let enough = if *word == lower {
            if rare.contains(word) {
                total >= 6
            } else {
                total >= 40
            }
        } else if capital {
            length > 2
                && !words.contains_key(&lower)
                && inside >= if rare.contains(word) { 4 } else { 10 }
                && inside > small * 6
        } else {
            total >= 15 && small * 4 < total && !words.contains_key(&lower)
        };
        if !enough {
            continue;
        }
        let ratio = if capital {
            150
        } else if rare.contains(word) {
            100
        } else {
            60
        };
        if near.best(&lower) < total * ratio {
            added.push((word.clone(), total));
        }
    }
    added.sort_by_key(|(word, total)| (std::cmp::Reverse(*total), word.clone()));
    let list: Vec<String> = added.iter().map(|(w, n)| format!("{w}\t{n}")).collect();
    fs::write(raw.join("en.added"), list.join("\n")).expect("list");
    println!(
        "{} words from the lists, {} from the texts",
        words.len(),
        added.len()
    );

    let mut entries: Vec<(Vec<u8>, u8)> = Vec::new();
    let mut put = |word: &str, place: u8, step: u8| {
        if let Some(letters) = letters::encode(word).filter(|w| w.len() <= 40) {
            entries.push((letters, place * 42 + step));
        }
    };
    for (word, &(us, uk, level)) in &words {
        let place = if us && uk {
            BOTH
        } else if us {
            US
        } else {
            UK
        };
        let lower = word.to_lowercase();
        let hidden = NEVER_OFFER.iter().any(|bad| lower.starts_with(bad))
            && ![
                "cocktail",
                "cockpit",
                "cockroach",
                "cocker",
                "dickens",
                "analy",
                "analog",
                "retarda",
            ]
            .iter()
            .any(|good| lower.starts_with(good));
        let step = match count(word) {
            _ if hidden => 0,
            0 => 1 + u8::from(level <= 50),
            n => step_of(n),
        };
        put(word, place, step);
    }
    for (word, &(us, uk)) in &variants {
        if !words.contains_key(word) {
            put(
                word,
                if us && uk {
                    BOTH
                } else if us {
                    US
                } else {
                    UK
                },
                0,
            );
        }
    }
    for (word, total) in &added {
        put(word, BOTH, step_of(*total));
    }
    let count = entries.len();
    let bytes = dawg::build(entries);
    println!("en.dawg: {count} words, {} bytes", bytes.len());
    fs::write(data.join("en.dawg"), bytes).expect("en.dawg");
}

fn nepali(raw: &Path, data: &Path) {
    let mut counts: HashMap<String, u32> = read_counts(&raw.join("ne.counts"))
        .into_iter()
        .map(|(w, c)| (w, c.0))
        .collect();
    let is_word = |w: &str| {
        let first = w.chars().next();
        let mut before = ' ';
        first.is_some_and(|c| matches!(c, 'अ'..='औ' | 'क'..='ह' | 'ॐ' | '\u{95c}' | '\u{95d}'))
            && w.chars().all(|c| {
                // Two vowel signs, or a sign on a halant, are never right.
                let sign = |c| matches!(c, 'ा'..='ौ');
                let bad =
                    sign(before) && (sign(c) || c == '्') || before == '्' && (sign(c) || c == '्');
                before = c;
                !bad
            })
    };
    counts.retain(|w, _| is_word(w));

    // Google's lexicon was made by people for a voice: its spellings count.
    let lexicon = fs::read_to_string(raw.join("lexicon.tsv")).expect("lexicon.tsv");
    let lexicon = lexicon
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split('\t').next());
    let extra = fs::read_to_string(data.join("ne-extra.txt")).expect("ne-extra.txt");
    let extra = extra
        .lines()
        .flat_map(|l| l.split('#').next().unwrap_or_default().split_whitespace());
    let trusted: HashSet<String> = lexicon
        .chain(extra)
        .map(rules::normalise)
        .filter(|w| is_word(w))
        .collect();
    for word in &trusted {
        *counts.entry(word.clone()).or_default() += 1;
    }

    // Give every form to the word it was made of: घरहरूको to घर.
    let mut kinds: HashMap<String, u32> = HashMap::new();
    for word in counts.keys() {
        let mut seen: Vec<String> = Vec::new();
        rules::stems(word, &mut |stem| {
            if stem != word && !seen.iter().any(|s| s == stem) {
                seen.push(stem.to_owned());
            }
            false
        });
        for stem in seen {
            *kinds.entry(stem).or_default() += 1;
        }
    }
    let mut totals: HashMap<String, u32> = HashMap::new();
    for (word, &count) in &counts {
        let mut base = word.clone();
        let mut best = 0u64;
        rules::stems(word, &mut |stem| {
            // Often seen by itself, or with many different endings.
            let own = u64::from(counts.get(stem).copied().unwrap_or(0));
            let forms = u64::from(kinds.get(stem).copied().unwrap_or(0));
            let score = if stem == word {
                own
            } else if own > 0 || forms >= 3 && is_word(stem) {
                own + forms * forms
            } else {
                0
            };
            if score > best && (stem == word || own * 8 >= u64::from(count) || forms >= 6) {
                best = score;
                base = stem.to_owned();
            }
            false
        });
        *totals.entry(base).or_default() += count;
    }

    // Among spellings that sound the same the common ones are right.
    let mut groups: HashMap<String, u32> = HashMap::new();
    for (word, &total) in &totals {
        let most = groups.entry(rules::sound_key(word)).or_default();
        *most = (*most).max(total);
    }
    let common: Vec<(&str, u32)> = totals
        .iter()
        .filter(|w| *w.1 >= 200)
        .map(|(w, n)| (w.as_str(), *n))
        .collect();
    let near = Neighbours::new(common.into_iter());
    // बिध्यालय is two slips from विद्यालय, one of them for the ear only.
    let sounds: Vec<(&str, u32)> = groups
        .iter()
        .filter(|w| *w.1 >= 200)
        .map(|(w, n)| (w.as_str(), *n))
        .collect();
    let near_sounds = Neighbours::new(sounds.into_iter());
    let mut right: HashMap<String, u32> = HashMap::new();
    let mut refused: Vec<(String, u32)> = Vec::new();
    for (word, &total) in &totals {
        let trust = trusted.contains(word);
        let key = rules::sound_key(word);
        let most = groups[&key];
        let share = f64::from(total) / f64::from(most);
        let letters = word.chars().count();
        let ok = if trust {
            share >= 0.004 || total >= 200
        } else {
            total >= 3
                && share >= 0.12
                && (letters < 6
                    || near.best(word) < total.saturating_mul(250)
                        && near_sounds.best(&key) < total.saturating_mul(400))
        };
        if ok {
            right.insert(word.clone(), total);
        } else if total >= 3 {
            refused.push((word.clone(), total));
        }
    }

    // Verb stems: those of which the texts have several forms.
    let mut stems: HashMap<(String, Conjugation), u32> = HashMap::new();
    for word in right.keys() {
        if let Some((stem, kind)) = rules::stem_of_infinitive(word)
            && !stem.is_empty()
        {
            stems.entry((stem.to_owned(), kind)).or_default();
        }
    }
    let mut forms: HashMap<(String, Conjugation), u32> = HashMap::new();
    for word in right.keys() {
        for (at, _) in word.char_indices().skip(1) {
            for kind in Conjugation::ALL {
                let key = (word[..at].to_owned(), kind);
                if stems.contains_key(&key) && rules::is_verb_ending(kind, &word[at..]) {
                    *stems.get_mut(&key).expect("known") += right[word];
                    *forms.entry(key).or_default() += 1;
                }
            }
        }
    }
    let mut verbs: Vec<(String, Conjugation, u32)> = stems
        .into_iter()
        .filter(|(key, _)| forms.get(key).is_some_and(|&n| n >= 5))
        // So short a beginning fits many words by chance.
        .filter(|(key, _)| {
            let short = [
                (Conjugation::Vowel, "खा जा धु धो रु रो छु"),
                (Conjugation::Middle, "दि लि"),
                (Conjugation::Glide, "आ पा ला गा छा पि सि जि"),
            ];
            key.0.chars().count() > 2
                || key.1 == Conjugation::Consonant && !key.0.ends_with(|c| matches!(c, 'ा'..='ौ'))
                || short
                    .iter()
                    .any(|(kind, list)| *kind == key.1 && list.split(' ').any(|s| s == key.0))
        })
        .map(|((stem, kind), total)| (stem, kind, total))
        .collect();
    verbs.sort();
    let list: Vec<String> = verbs
        .iter()
        .map(|(stem, kind, n)| format!("{stem}\t{kind:?}\t{n}"))
        .collect();
    fs::write(raw.join("ne.verbs"), list.join("\n")).expect("list");
    refused.sort_by_key(|(word, total)| (std::cmp::Reverse(*total), word.clone()));
    let list: Vec<String> = refused.iter().map(|(w, n)| format!("{w}\t{n}")).collect();
    fs::write(raw.join("ne.refused"), list.join("\n")).expect("list");
    let mut list: Vec<String> = right.iter().map(|(w, n)| format!("{w}\t{n}")).collect();
    list.sort();
    fs::write(raw.join("ne.right"), list.join("\n")).expect("list");
    println!(
        "{} words, {} verbs, {} refused",
        right.len(),
        verbs.len(),
        refused.len()
    );

    let step = |count: u32| (f64::from(count).log2() * 5.0 + 2.0).clamp(1.0, 127.0) as u8;
    let words = right
        .iter()
        .filter_map(|(w, &n)| Some((rules::encode(w)?, step(n))));
    let bytes = dawg::build(words.filter(|w| w.0.len() <= 40).collect());
    println!("ne.dawg: {} bytes", bytes.len());
    fs::write(data.join("ne.dawg"), bytes).expect("ne.dawg");
    // One stem can belong to two kinds: a bit for each.
    let mut kinds: HashMap<Vec<u8>, u8> = HashMap::new();
    for (stem, kind, _) in &verbs {
        *kinds
            .entry(rules::encode(stem).expect("letters"))
            .or_default() |= 1 << *kind as u8;
    }
    let bytes = dawg::build(kinds.into_iter().collect());
    println!("ne-verbs.dawg: {} bytes", bytes.len());
    fs::write(data.join("ne-verbs.dawg"), bytes).expect("ne-verbs.dawg");
}

struct Synset {
    part: char,
    words: Vec<String>,
    about: String,
    similar: Vec<String>,
    broader: Vec<String>,
    opposites: Vec<(usize, String, usize)>,
}

fn thesaurus(raw: &Path, data: &Path) {
    let folder = raw.join("wordnet");
    let list = dawg::Dawg::new(
        fs::read(data.join("en.dawg"))
            .expect("run `english` first")
            .leak(),
    );
    let used = |word: &str| {
        word.split([' ', '-'])
            .map(|part| {
                letters::encode(part)
                    .and_then(|w| list.get(&w))
                    .map_or(0, |v| v % 42)
            })
            .min()
            .unwrap_or(0)
    };
    let mut synsets: HashMap<String, Synset> = HashMap::new();
    for (file, part) in [("noun", 'n'), ("verb", 'v'), ("adj", 'a'), ("adv", 'r')] {
        let text = fs::read_to_string(folder.join(format!("data.{file}"))).expect("WordNet");
        // The licence at the top begins each line with a space.
        for line in text
            .lines()
            .filter(|line| !line.starts_with(' ') && !line.is_empty())
        {
            let (fields, gloss) = line.split_once(" | ").expect("gloss");
            let fields: Vec<&str> = fields.split(' ').collect();
            let count = usize::from_str_radix(fields[3], 16).expect("count of words");
            let word = |i: usize| {
                let word = fields[4 + i * 2];
                // `galore(ip)`: where the adjective may stand.
                word.split('(').next().unwrap_or(word).replace('_', " ")
            };
            let words: Vec<String> = (0..count).map(word).collect();
            let (mut similar, mut broader, mut opposites) = (Vec::new(), Vec::new(), Vec::new());
            let at = 4 + count * 2;
            let pointers: usize = fields[at].parse().expect("count of pointers");
            for i in 0..pointers {
                let [sign, offset, target, ends] = fields[at + 1 + i * 4..][..4] else {
                    continue;
                };
                let target = format!("{}{offset}", if target == "s" { "a" } else { target });
                let end = |text: &str| usize::from_str_radix(text, 16).expect("word number");
                match sign {
                    "&" => similar.push(target),
                    "@" => broader.push(target),
                    "!" => opposites.push((end(&ends[..2]), target, end(&ends[2..]))),
                    _ => {}
                }
            }
            // Only what is meant, without the examples.
            let about = gloss.split("; \"").next().unwrap_or(gloss).trim();
            let mut about = about.to_owned();
            if about.chars().count() > 70 {
                let cut = about.char_indices().nth(70).map_or(about.len(), |c| c.0);
                let cut = about[..cut].rfind([';', ' ']).unwrap_or(cut);
                about.truncate(cut);
                about = about.trim_end_matches([';', ',', ' ']).to_owned() + "…";
            }
            let synset = Synset {
                part,
                words,
                about,
                similar,
                broader,
                opposites,
            };
            synsets.insert(format!("{part}{}", fields[0]), synset);
        }
    }
    // The meanings of each word, with how often each was met.
    let mut senses: HashMap<String, Vec<(u32, String)>> = HashMap::new();
    let text = fs::read_to_string(folder.join("index.sense")).expect("index.sense");
    for line in text.lines() {
        let [key, offset, number, met] = line.split(' ').collect::<Vec<_>>()[..] else {
            continue;
        };
        let (word, sense) = key.split_once('%').expect("sense key");
        let part = ['n', 'v', 'a', 'r', 'a'][sense[..1].parse::<usize>().expect("part") - 1];
        let met: u32 = met.parse().expect("count");
        let number: u32 = number.parse().expect("number");
        let order = met * 100 + 100 - number.min(99);
        senses
            .entry(word.replace('_', " "))
            .or_default()
            .push((order, format!("{part}{offset}")));
    }

    let offer = |words: &[String], own: &[String], most: usize| {
        let mut out: Vec<&String> = Vec::new();
        for word in words {
            if used(word) > 0 && !own.contains(word) && !out.contains(&word) && !word.contains('|')
            {
                out.push(word);
            }
        }
        out.sort_by_key(|w| std::cmp::Reverse(used(w)));
        out.truncate(most);
        out.iter().map(|w| w.as_str()).collect::<Vec<_>>().join("|")
    };
    let mut lines: Vec<String> = Vec::new();
    let mut ids: HashMap<&str, usize> = HashMap::new();
    let mut keys: Vec<&String> = synsets.keys().collect();
    keys.sort();
    for key in keys {
        let synset = &synsets[key];
        if synset.words.iter().all(|w| used(w) < 7) {
            continue;
        }
        let own = offer(&synset.words, &[], 14);
        let of = |keys: &[String]| -> Vec<String> {
            keys.iter()
                .filter_map(|key| synsets.get(key))
                .flat_map(|s| s.words.clone())
                .collect()
        };
        let near = [of(&synset.similar), of(&synset.broader)].concat();
        let near = offer(&near, &synset.words, 10);
        let opposite = |(_, key, word): &(usize, String, usize)| {
            let words = &synsets.get(key)?.words;
            words.get(word.checked_sub(1).unwrap_or(0)).cloned()
        };
        let mut opposites: Vec<String> = synset.opposites.iter().filter_map(opposite).collect();
        if opposites.is_empty() {
            // `torrid` is like hot, and so against cold.
            let around = synset.similar.iter().filter_map(|key| synsets.get(key));
            opposites = around
                .flat_map(|s| s.opposites.iter().filter_map(opposite))
                .collect();
        }
        let opposites = offer(&opposites, &synset.words, 6);
        if !own.contains('|') && near.is_empty() && opposites.is_empty() {
            continue;
        }
        lines.push(format!(
            "{}\t{}\t{own}\t{near}\t{opposites}",
            synset.part, synset.about
        ));
        ids.insert(key, lines.len());
    }
    let mut words: Vec<String> = Vec::new();
    let mut known: HashSet<&str> = HashSet::new();
    for (word, list) in &mut senses {
        list.sort_by_key(|(met, key)| (std::cmp::Reverse(*met), key.clone()));
        let list: Vec<String> = list
            .iter()
            .filter_map(|(_, key)| ids.get(key.as_str()))
            .map(|id| id.to_string())
            .collect();
        if !list.is_empty() && used(word) + used(&letters::capital(word)) > 0 {
            known.insert(word);
            words.push(format!("{word}\t{}", list.join(",")));
        }
    }
    let mut irregular: HashSet<String> = HashSet::new();
    for file in ["verb", "noun", "adj", "adv"] {
        let text = fs::read_to_string(folder.join(format!("{file}.exc"))).expect("exceptions");
        for line in text.lines() {
            let Some((form, base)) = line.split_once(' ') else {
                continue;
            };
            let base = base.split(' ').next().unwrap_or(base);
            if known.contains(base) && !known.contains(form) && irregular.insert(form.to_owned()) {
                words.push(format!("{form}\t={base}"));
            }
        }
    }
    words.sort_by(|a, b| a.split('\t').next().cmp(&b.split('\t').next()));
    let text = format!(
        "{}\n{}\n{}\n",
        lines.len(),
        lines.join("\n"),
        words.join("\n")
    );
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(text.as_bytes(), 10);
    println!(
        "{} meanings, {} words, {} bytes, packed {}",
        lines.len(),
        words.len(),
        text.len(),
        packed.len()
    );
    fs::write(data.join("en-thesaurus.z"), packed).expect("en-thesaurus.z");
}
