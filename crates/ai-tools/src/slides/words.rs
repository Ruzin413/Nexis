//! What is wrong with the words of slides: a look at how one slide is drawn
//! does not show it.

use std::collections::HashSet;

use ed_model::slides::{Presentation, ShapeKind, SlideId};

use super::{bodies, place_name};

/// Words a paragraph needs to count as the same on two slides, and all of
/// them together: a date or a name may well come twice.
const SAME: (usize, usize) = (4, 8);

/// The paragraphs beside the title.
fn paragraphs(pres: &Presentation, slide: SlideId) -> Vec<String> {
    let shapes = pres.slide(slide).into_iter().flat_map(|s| &s.shapes);
    let footer = |k: &ed_model::slides::PlaceholderKind| k.is_footer();
    let shapes = shapes.filter(|s| {
        let place = s.placeholder.as_ref().map(|p| &p.kind);
        place_name(s) != Some("title") && !place.is_some_and(footer)
    });
    let mut all = Vec::new();
    for shape in shapes.flat_map(|s| s.flattened()) {
        for (_, body) in bodies(&shape) {
            let texts = body.paragraphs.iter().map(|p| p.text.text.trim());
            all.extend(texts.filter(|t| !t.is_empty()).map(str::to_owned));
        }
    }
    all
}

fn count(text: &str) -> usize {
    text.split_whitespace().count()
}

/// Another slide that has the same text, by its number.
fn same_text(pres: &Presentation, slide: SlideId) -> Option<usize> {
    let long = |s: SlideId| -> HashSet<String> {
        let all = paragraphs(pres, s).into_iter();
        all.filter(|p| count(p) >= SAME.0).collect()
    };
    let own = long(slide);
    if own.iter().map(|p| count(p)).sum::<usize>() < SAME.1 {
        return None;
    }
    let same = |other: &SlideId| *other != slide && own.is_subset(&long(*other));
    pres.slide_ids().iter().position(same).map(|i| i + 1)
}

/// The number a title promises of something that is listed below it.
fn promised(title: &str) -> Option<usize> {
    const NUMBERS: [&[&str]; 9] = [
        &["two", "दुई", "दो"],
        &["three", "तीन"],
        &["four", "चार"],
        &["five", "पाँच", "पांच"],
        &["six", "छ", "छह"],
        &["seven", "सात"],
        &["eight", "आठ"],
        &["nine", "नौ"],
        &["ten", "दश", "दस"],
    ];
    const LISTED: [&str; 32] = [
        "steps",
        "ways",
        "reasons",
        "things",
        "points",
        "rules",
        "tips",
        "parts",
        "ideas",
        "questions",
        "goals",
        "facts",
        "stages",
        "phases",
        "kinds",
        "types",
        "benefits",
        "lessons",
        "causes",
        "effects",
        "risks",
        "चरण",
        "कारण",
        "तरिका",
        "तरीके",
        "कुरा",
        "बुँदा",
        "नियम",
        "प्रश्न",
        "लक्ष्य",
        "उपाय",
        "फाइदा",
    ];
    let title = title.to_lowercase();
    let mark = |c: char| c.is_ascii_punctuation() || c == '।' || c == '’';
    let words: Vec<&str> = title
        .split_whitespace()
        .map(|w| w.trim_matches(mark))
        .collect();
    let number = |w: &str| {
        let digit = |c: char| match c {
            '०'..='९' => Some(c as usize - '०' as usize),
            _ => c.to_digit(10).map(|d| d as usize),
        };
        let mut chars = w.chars();
        match (chars.next().and_then(digit), chars.next()) {
            (Some(n), None) => Some(n),
            _ => NUMBERS.iter().position(|n| n.contains(&w)).map(|i| i + 2),
        }
    };
    words.iter().enumerate().find_map(|(i, w)| {
        let n = number(w).filter(|n| *n > 1)?;
        // One word may stand between them: four easy steps.
        let mut next = words[i + 1..].iter().take(2);
        next.any(|w| LISTED.contains(w)).then_some(n)
    })
}

/// How many entries a slide has, where its title promises more.
fn too_few(pres: &Presentation, slide: SlideId) -> Option<(usize, usize)> {
    let page = pres.slide(slide)?;
    // Pictures, charts and diagrams may show the rest.
    if !page
        .shapes
        .iter()
        .all(|s| matches!(s.kind, ShapeKind::Auto(_) | ShapeKind::Table(_)))
    {
        return None;
    }
    let wanted = promised(&page.title()?)?;
    let there = paragraphs(pres, slide).len();
    // With one line below it the slide opens a part, and the list follows.
    (there > 1 && there < wanted).then_some((there, wanted))
}

/// In plain words, with what helps.
pub(super) fn faults(pres: &Presentation, slide: SlideId) -> Vec<String> {
    let same = same_text(pres, slide).map(|n| {
        format!(
            "Its text is the same as on slide {n}. One of the two is wrong: give each the contents its title names, or delete one."
        )
    });
    let few = too_few(pres, slide).map(|(there, wanted)| {
        format!(
            "Its title promises {wanted}, and the slide has only {there}. Show all {wanted}, or change the title."
        )
    });
    same.into_iter().chain(few).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_that_counts_is_understood() {
        let known = [
            ("Four steps in the leaf", Some(4)),
            ("Our 3 most important goals", None),
            ("Our 3 main goals", Some(3)),
            ("Five easy ways to save water", Some(5)),
            ("पानी जोगाउने तीन उपाय", Some(3)),
            ("४ चरण", Some(4)),
            // Nothing is listed.
            ("Two days in Pokhara", None),
            ("5 days across the ridge", None),
            ("One reason", None),
            ("Steps", None),
            ("", None),
        ];
        for (title, n) in known {
            assert_eq!(promised(title), n, "{title}");
        }
    }
}
