//! What is marked, what is left alone, and what is suggested.

use ed_spell::{Checker, Language, Problem, ProblemKind, Run, RunLanguage, Settings};

fn marked(text: &str) -> Vec<(ProblemKind, &str)> {
    marked_by(&Checker::default(), text)
}

fn marked_by<'a>(checker: &Checker, text: &'a str) -> Vec<(ProblemKind, &'a str)> {
    let problems = checker.check(text, &[]);
    problems
        .into_iter()
        .map(|p| (p.kind, &text[p.range]))
        .collect()
}

fn quiet(text: &str) {
    assert_eq!(marked(text), [], "{text}");
}

fn spelling(text: &str) -> Vec<&str> {
    let spelling = marked(text)
        .into_iter()
        .filter(|(kind, _)| kind.is_spelling());
    spelling.map(|(_, word)| word).collect()
}

fn fix(text: &str) -> String {
    let mut out = text.to_owned();
    for Problem {
        range, suggestions, ..
    } in Checker::default().check(text, &[]).into_iter().rev()
    {
        out.replace_range(range, &suggestions[0]);
    }
    out
}

#[test]
fn slips_are_marked() {
    assert_eq!(
        spelling("I beleive this is teh goverment."),
        ["beleive", "teh", "goverment"]
    );
    assert_eq!(
        spelling("Teh Januray report was recieved."),
        ["Teh", "Januray", "recieved"]
    );
    assert_eq!(
        spelling("we live in kathmandu, nepal"),
        ["kathmandu", "nepal"]
    );
    assert_eq!(spelling("उनी बिध्यालय गए।"), ["बिध्यालय"]);
    assert_eq!(spelling("मन्त्रि र कर्मचारि"), ["मन्त्रि", "कर्मचारि"]);
    assert_eq!(
        spelling("उनीहरू घर गएका थिएनन र कााम गर्छन"),
        ["थिएनन", "कााम", "गर्छन"]
    );
    // Slips that are words in some large list.
    assert_eq!(spelling("I cant say wether it stops"), ["cant", "wether"]);
}

#[test]
fn what_is_right_stays_quiet() {
    for text in [
        "Don't worry, it's the dogs' and the children's well-being. She'd've gone.",
        "Don’t worry, it’s John’s co-operation and O’Brien’s re-election.",
        "The CEO of NASA said: the USA, U.K. and WHO will meet, e.g. at 5 p.m., Dr. Smith.",
        "Mail ram.thapa@exmple.com or see https://nexs.example/helo, file reprt_v2.docx, C:\\Tmpp\\x.",
        "Ms. Sarila Maharjan met Aarav Shresth and Bishwas at Ncell in Naxal.",
        "Use getElementById, iPhone, eBay, H2O, 3rd, 24x7, #hashtga, x86_64 and std::vecc.",
        "Kathmandu, Pokhara and Lalitpur are in Nepal. Dashain comes in October.",
        "घर घरहरू घरहरूमा घरहरूबाट रामले रामलाई नेपालका विद्यार्थीहरूलाई पनि।",
        "उहाँले भन्नुभयो, ‘म जान्छु, तिमीहरू पनि आऊ।’",
        "उनीहरू गइरहेका थिए, तर कसैले केही भनेनन्।",
        "मैले Facebook मा The Kathmandu Post पढें।",
        "The word नमस्ते means hello.",
        "Ludwig van Beethoven, l’amour, c’est la vie, a wifi link, the http protocol, 5 oz. of tea.",
        "Learnt amongst grey theatres; the Labour party and Lincoln Centre.",
        "Several CDs, UTs and PhDs.",
        "डिस्ने र मेट्रोप्लसको अश्वदल, अध्यक्षीय भाषण, राष्ट्रीय वर्गमाइल।",
        "सोमवार ईरानी टोली शोमा आयो।",
        "",
        "   ",
        "…—!?",
    ] {
        quiet(text);
    }
}

#[test]
fn joiners_and_split_signs_do_not_matter() {
    // गर्‍यो with and without the joiner; को typed as ा + े.
    quiet("उनले काम गर्‍यो।");
    quiet("उनले काम गर्यो।");
    quiet("नेपालका\u{947} राजधानी काठमाडौं हो।");
}

#[test]
fn language_of_the_run_decides() {
    let checker = Checker::default();
    let text = "The colour of the center.";
    let run = |language| {
        [Run {
            range: 0..text.len(),
            language,
        }]
    };
    let words = |language| -> Vec<&str> {
        checker
            .check(text, &run(language))
            .into_iter()
            .map(|p| &text[p.range])
            .collect()
    };
    assert_eq!(words(RunLanguage::from_tag("en-US")), ["colour"]);
    assert_eq!(words(RunLanguage::from_tag("en-GB")), ["center"]);
    assert_eq!(words(RunLanguage::Auto), ["colour"]);
    assert_eq!(
        checker.check(text, &[])[0].message,
        "“colour” is the UK spelling."
    );
    assert_eq!(words(RunLanguage::from_tag("fr-FR")), Vec::<&str>::new());
    let uk = checker.with_settings(Settings {
        english: Language::EnglishUk,
        ..Settings::default()
    });
    assert_eq!(marked_by(&uk, text), [(ProblemKind::Spelling, "center")]);

    // A run in the middle.
    let text = "right wrogn mauvais wrogn";
    let runs = [Run {
        range: 12..19,
        language: RunLanguage::Other,
    }];
    let found: Vec<_> = checker
        .check(text, &runs)
        .into_iter()
        .map(|p| p.range.start)
        .collect();
    assert_eq!(found, [6, 20]);
}

#[test]
fn the_likeliest_word_comes_first() {
    let checker = Checker::default();
    for (wrong, right) in [
        ("teh", "the"),
        ("recieve", "receive"),
        ("definately", "definitely"),
        ("goverment", "government"),
        ("fone", "phone"),
        ("Januray", "January"),
        ("kathmandu", "Kathmandu"),
        ("infact", "in fact"),
        ("dont", "don't"),
        ("neccessary", "necessary"),
        ("accomodation", "accommodation"),
        ("RECIEVE", "RECEIVE"),
        ("goverment's", "government's"),
    ] {
        assert_eq!(
            checker.suggest(wrong, Language::EnglishUs)[0],
            right,
            "{wrong}"
        );
    }
    assert_eq!(checker.suggest("dont’", Language::EnglishUs)[0], "don’t");
    assert_eq!(
        checker.suggest("theyr’e", Language::EnglishUs)[0],
        "they’re"
    );
    for (wrong, right) in [
        ("बिध्यालय", "विद्यालय"),
        ("मन्त्रि", "मन्त्री"),
        ("नेपालि", "नेपाली"),
        ("प्रधानमन्त्रिले", "प्रधानमन्त्रीले"),
        ("बिकास", "विकास"),
        ("राष्ट्रपती", "राष्ट्रपति"),
        ("शिक्छा", "शिक्षा"),
    ] {
        assert_eq!(
            checker.suggest(wrong, Language::Nepali)[0],
            right,
            "{wrong}"
        );
    }
    assert!(checker.suggest("", Language::EnglishUs).is_empty());
    assert!(checker.suggest("", Language::Nepali).is_empty());
}

#[test]
fn own_words_are_right() {
    let mut checker = Checker::default();
    assert_eq!(marked_by(&checker, "the frobnitz").len(), 1);
    let before = checker.clone();
    checker.add_words(["frobnitz", "ङ्याकमाङ", "McFoo"]);
    let text = "Frobnitz, the frobnitz’s FROBNITZ and McFoo; ङ्याकमाङहरूलाई";
    assert_eq!(marked_by(&checker, text), []);
    assert_eq!(marked_by(&before, "the frobnitz").len(), 1);
    checker.remove_word("frobnitz");
    assert_eq!(marked_by(&checker, "the frobnitz").len(), 1);
}

#[test]
fn widespread_nepali_spellings_are_an_option() {
    let text = "घरहरुको रुप";
    quiet(text);
    let settings = Settings {
        strict_nepali: true,
        ..Settings::default()
    };
    let strict = Checker::new(settings);
    assert_eq!(marked_by(&strict, text).len(), 2);
    assert_eq!(strict.suggest("घरहरुको", Language::Nepali)[0], "घरहरूको");
    assert_eq!(strict.suggest("रुप", Language::Nepali)[0], "रूप");
    assert_eq!(marked_by(&strict, "घरहरूको रूप"), []);
}

#[test]
fn grammar_is_put_right() {
    for (wrong, right) in [
        ("This is the the end.", "This is the end."),
        (
            "He ate a apple and an banana.",
            "He ate an apple and a banana.",
        ),
        (
            "It took an hour, a university and an unusual day.",
            "It took an hour, a university and an unusual day.",
        ),
        ("We came , we saw.", "We came, we saw."),
        ("There are  two spaces.", "There are two spaces."),
        ("One,two and three.", "One, two and three."),
        ("It works. then it stops.", "It works. Then it stops."),
        ("You could of asked.", "You could have asked."),
        (
            "Its a good day and the dog has it's own bed.",
            "It's a good day and the dog has its own bed.",
        ),
        ("It’s because its not here.", "It’s because it's not here."),
        (
            "More then one of them, rather then none.",
            "More than one of them, rather than none.",
        ),
        ("काम भयो र र घर गए।", "काम भयो र घर गए।"),
        ("राम , सीता र हरि", "राम, सीता र हरि"),
    ] {
        assert_eq!(fix(wrong), right);
    }
}

#[test]
fn grammar_leaves_good_text_alone() {
    for text in [
        "She had had enough, and I know that that is true. No no, bye bye.",
        "Plan A is a go. Vitamin A or B, an A or a B, section a in the text.",
        "It was a one-time event in a European union, an MRI and a UN vote; an historic day.",
        "He met Mr. smith etc. and so on, i.e. nobody. See p. 5, no. 7, vol. 3.",
        "Wait... then go. Node.js runs. Version 2.5 is out.",
        "You could of course ask. The cat licked its paws; its not-so-new collar.",
        "राम विस्तारै विस्तारै घर घर गयो ।",
        "के के भयो ? थाहा छैन !",
        "Total      100",
        "It is 5 , 000",
    ] {
        quiet(text);
    }
}

#[test]
fn checks_can_be_switched_off() {
    let text = "Teh teh , a apple";
    for kind in ProblemKind::ALL {
        let off = vec![kind];
        let checker = Checker::new(Settings {
            off,
            ..Settings::default()
        });
        assert!(
            marked_by(&checker, text)
                .iter()
                .all(|(found, _)| *found != kind)
        );
    }
    let off = ProblemKind::ALL.to_vec();
    assert_eq!(
        marked_by(
            &Checker::new(Settings {
                off,
                ..Settings::default()
            }),
            text
        ),
        []
    );
}

#[test]
fn can_go_to_another_thread() {
    fn check<T: Send + Sync + Clone + 'static>(_: &T) {}
    check(&Checker::default());
    check(&ed_spell::AutoCorrect::new());
}
