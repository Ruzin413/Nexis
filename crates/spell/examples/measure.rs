//! Measures the dictionaries on texts and lists outside the repository.
//!
//!     measure slips  <file> <language>   lines "$right" and then its misspellings
//!     measure pairs  <file> <language>   lines "wrong<tab>right"
//!     measure alarms <text> <language>   problems per 1,000 words of clean text
//!     measure speed  <text> <language>
//!
//! A fourth argument is a folder with other data files than the built-in ones.

use std::collections::HashMap;
use std::fs;
use std::time::Instant;

use ed_spell::{Checker, Language, ProblemKind, Settings};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [what, file, tag, folder @ ..] = &args[..] else {
        println!("measure slips|pairs|alarms|speed <file> <language> [<data>]");
        return;
    };
    if let Some(folder) = folder.first() {
        let read = |name: &str| &*fs::read(format!("{folder}/{name}")).expect("data").leak();
        ed_spell::data::replace(ed_spell::data::Files {
            english: read("en.dawg"),
            nepali: read("ne.dawg"),
            nepali_verbs: read("ne-verbs.dawg"),
        });
    }
    let language = Language::from_tag(tag).expect("language");
    let text = String::from_utf8_lossy(&fs::read(file).expect("file")).into_owned();
    match what.as_str() {
        "slips" => {
            let mut right = "";
            let mut pairs = Vec::new();
            for line in text.lines() {
                match line.strip_prefix('$') {
                    Some(word) => right = word,
                    None => pairs.push((line.trim(), right.trim())),
                }
            }
            suggestions(&pairs, language);
        }
        "pairs" => {
            let pairs: Vec<_> = text
                .lines()
                .filter_map(|line| line.split_once('\t'))
                .collect();
            suggestions(&pairs, language);
        }
        "alarms" => alarms(&text, language),
        "speed" => speed(&text, language),
        _ => println!("unknown: {what}"),
    }
}

fn suggestions(pairs: &[(&str, &str)], language: Language) {
    let mut settings = Settings::default();
    if language.is_english() {
        settings.english = language;
    }
    let checker = Checker::new(settings);
    let (mut first, mut five, mut found, mut missed, mut count) = (0, 0, 0, 0, 0);
    let mut slowest = 0.0f64;
    let begin = Instant::now();
    for &(wrong, right) in pairs {
        let (wrong, right) = (wrong.replace('_', " "), right.replace('_', " "));
        if wrong.contains(' ') || wrong == right || wrong.is_empty() {
            continue;
        }
        count += 1;
        if checker.check(&wrong, &[]).is_empty() {
            missed += 1;
            println!("accepted\t{wrong}\t{right}");
            continue;
        }
        let start = Instant::now();
        let list = checker.suggest(&wrong, language);
        slowest = slowest.max(start.elapsed().as_secs_f64() * 1000.0);
        let place = list.iter().position(|w| w.eq_ignore_ascii_case(&right));
        first += usize::from(place == Some(0));
        five += usize::from(place.is_some_and(|p| p < 5));
        found += usize::from(place.is_some());
        if place != Some(0) {
            println!(
                "{}\t{wrong}\t{right}\t{}",
                place.map_or("-".into(), |p| (p + 1).to_string()),
                list.join(", ")
            );
        }
    }
    let share = |n: usize| 100.0 * n as f64 / count.max(1) as f64;
    println!(
        "{count} slips: marked {:.1}%, first {:.1}%, in five {:.1}%, in eight {:.1}%; mean {:.2} ms, slowest {slowest:.1} ms",
        share(count - missed),
        share(first),
        share(five),
        share(found),
        begin.elapsed().as_secs_f64() * 1000.0 / count.max(1) as f64
    );
}

fn alarms(text: &str, language: Language) {
    let mut settings = Settings::default();
    if language.is_english() {
        settings.english = language;
    }
    let checker = Checker::new(settings);
    let mut words = 0;
    let mut kinds: HashMap<ProblemKind, usize> = HashMap::new();
    let mut which: HashMap<String, usize> = HashMap::new();
    for line in text.lines() {
        words += line.split_whitespace().count();
        for problem in checker.check(line, &[]) {
            if problem.kind.is_spelling() && problem.language.is_english() != language.is_english()
            {
                continue;
            }
            *kinds.entry(problem.kind).or_default() += 1;
            let word = &line[problem.range.clone()];
            *which
                .entry(format!(
                    "{:?}\t{word}\t{}",
                    problem.kind,
                    problem.suggestions.join(",")
                ))
                .or_default() += 1;
        }
    }
    let mut which: Vec<_> = which.into_iter().collect();
    which.sort_by_key(|(word, n)| (std::cmp::Reverse(*n), word.clone()));
    for (word, n) in which {
        println!("{n}\t{word}");
    }
    let mut kinds: Vec<_> = kinds.into_iter().collect();
    kinds.sort();
    let all: usize = kinds.iter().map(|k| k.1).sum();
    let per = |n: usize| 1000.0 * n as f64 / words.max(1) as f64;
    println!("{words} words, {all} problems, {:.2} per 1,000", per(all));
    for (kind, n) in kinds {
        println!("  {kind:?}: {n}, {:.2} per 1,000", per(n));
    }
}

fn speed(text: &str, language: Language) {
    let begin = Instant::now();
    let checker = Checker::default();
    let word = if language.is_english() {
        "hello"
    } else {
        "नेपाल"
    };
    assert!(checker.is_right(word, language));
    println!(
        "first word after {:.2} ms",
        begin.elapsed().as_secs_f64() * 1000.0
    );
    let words: Vec<&str> = text.split_whitespace().take(200_000).collect();
    let begin = Instant::now();
    let right = words
        .iter()
        .filter(|w| checker.is_right(w, language))
        .count();
    let time = begin.elapsed().as_secs_f64();
    println!(
        "is_right: {:.2} µs a word, {right} of {} right",
        time * 1e6 / words.len() as f64,
        words.len()
    );
    let lines: Vec<&str> = text.lines().take(10_000).collect();
    let count: usize = lines.iter().map(|l| l.split_whitespace().count()).sum();
    for round in ["first", "second"] {
        let begin = Instant::now();
        let problems: usize = lines
            .iter()
            .map(|line| checker.check(line, &[]).len())
            .sum();
        let time = begin.elapsed().as_secs_f64();
        println!(
            "check, {round} time: {} paragraphs, {count} words, {problems} problems, {:.1} ms, {:.2} µs a word",
            lines.len(),
            time * 1000.0,
            time * 1e6 / count as f64
        );
    }
    // Somebody types: one paragraph again, each time with something new in it.
    let mut times: Vec<f64> = lines
        .iter()
        .filter(|line| line.len() > 100)
        .take(1_000)
        .enumerate()
        .map(|(i, line)| {
            let typed = format!("{line} wrogn{}", ["a", "e", "i"][i % 3]);
            let begin = Instant::now();
            std::hint::black_box(checker.check(&typed, &[]));
            begin.elapsed().as_secs_f64() * 1e6
        })
        .collect();
    times.sort_by(f64::total_cmp);
    if let (Some(middle), Some(last)) = (times.get(times.len() / 2), times.last()) {
        println!("one changed paragraph: {middle:.0} µs in the middle, {last:.0} µs at most");
    }
    for word in ["big", "small"] {
        let begin = Instant::now();
        let meanings = ed_spell::synonyms(word, Language::EnglishUs).len();
        let time = begin.elapsed().as_secs_f64() * 1000.0;
        println!("thesaurus: {meanings} meanings of {word} in {time:.2} ms");
    }
}
