//! AutoCorrect, key by key.

use ed_spell::{AutoCorrect, Rule, RunLanguage};

fn type_with(rules: &AutoCorrect, keys: &str) -> String {
    let mut text = String::new();
    for key in keys.chars() {
        let found = rules.correct(&text, key, RunLanguage::Auto);
        text.push(key);
        if let Some(found) = found {
            text.replace_range(found.range, &found.text);
        }
    }
    text
}

fn typed(keys: &str) -> String {
    type_with(&AutoCorrect::new(), keys)
}

#[test]
fn slips_and_capitals() {
    for (keys, text) in [
        ("we saw teh dog ", "We saw the dog "),
        ("Teh dog. teh cat. ", "The dog. The cat. "),
        ("THe end ", "The end "),
        ("PCs and IDs and CDs ", "PCs and IDs and CDs "),
        ("tHE end ", "The end "),
        ("it works! really? yes. ok ", "It works! Really? Yes. Ok "),
        (
            "See Dr. smith at approx. five, e.g. today ",
            "See Dr. smith at approx. five, e.g. today ",
        ),
        ("Wait... then ", "Wait… then "),
        (
            "On monday in january i went ",
            "On Monday in January I went ",
        ),
        ("It may march on ", "It may march on "),
        (
            "He lives in kathmandu, nepal. ",
            "He lives in Kathmandu, Nepal. ",
        ),
        ("I dont know ", "I don't know "),
        ("An iPhone and eBay ", "An iPhone and eBay "),
        ("The host nexis.com is up ", "The host nexis.com is up "),
        ("Buy it at i.e. here ", "Buy it at i.e. here "),
    ] {
        assert_eq!(typed(keys), text, "{keys}");
    }
}

#[test]
fn signs() {
    for (keys, text) in [
        ("\"Hello,\" she said. ", "“Hello,” she said. "),
        ("It's 'fine' ", "It’s ‘fine’ "),
        ("(\"a\") ", "(“a”) "),
        ("A 6\" nail, 5'10\" tall ", "A 6\" nail, 5'10\" tall "),
        ("Born “in 1999\" ", "Born “in 1999” "),
        ("Yes--no matter ", "Yes—no matter "),
        ("Yes - no matter ", "Yes – no matter "),
        ("5 - 3 is 2 ", "5 - 3 is 2 "),
        ("A well-known man ", "A well-known man "),
        ("(c) 2026 ", "© 2026 "),
        ("f(c) is ", "f(c) is "),
        ("A -> b => c <-> d ", "A → b ⇒ c ↔ d "),
        ("Add 1/2 cup ", "Add ½ cup "),
        ("On 1/2/2026 ", "On 1/2/2026 "),
        ("Rock 'n' roll ", "Rock ’n’ roll "),
    ] {
        assert_eq!(typed(keys), text, "{keys}");
    }
}

#[test]
fn ordinals_are_raised() {
    let rules = AutoCorrect::new();
    let raised = |text: &str| {
        let found = rules
            .correct(text, ' ', RunLanguage::Auto)
            .filter(|f| f.rule == Rule::Ordinals);
        found.map(|f| f.text[f.superscript.unwrap()].to_owned())
    };
    for text in [
        "The 1st",
        "The 2nd",
        "The 3rd",
        "The 4th",
        "The 11th",
        "The 112th",
        "The 21st",
    ] {
        assert_eq!(
            raised(text).as_deref(),
            Some(&text[text.len() - 2..]),
            "{text}"
        );
    }
    for text in ["The 11st", "The 2th", "The 1ST", "The st", "The 5"] {
        assert_eq!(raised(text), None, "{text}");
    }
}

#[test]
fn nepali() {
    for (keys, text) in [
        ("उनी घर गए| ", "उनी घर गए। "),
        ("यो घर हो. ", "यो घर हो। "),
        ("डा. राम ", "डा. राम "),
        ("श्लोक|| ", "श्लोक॥ "),
        ("घरहरु र घरहरुको ", "घरहरू र घरहरूको "),
        ("रामलाइ ", "रामलाई "),
        ("काम गर्यो ", "काम गर्‍यो "),
        ("सूर्य र कार्य ", "सूर्य र कार्य "),
        ("बिकास ", "विकास "),
        ("\"नमस्ते\" ", "“नमस्ते” "),
    ] {
        assert_eq!(typed(keys), text, "{keys}");
    }
    assert_eq!(typed("a | b "), "A | b ");
}

#[test]
fn the_user_decides() {
    let mut rules = AutoCorrect::new();
    rules.add_pair("omw", "on my way");
    rules.add_pair("(y)", "👍");
    assert_eq!(
        type_with(&rules, "omw home, OMW (y) "),
        "On my way home, ON MY WAY 👍 "
    );
    rules.never("teh");
    assert_eq!(type_with(&rules, "A teh b "), "A teh b ");
    rules.remove_never("teh");
    rules.add_pair("teh", "tea");
    assert_eq!(type_with(&rules, "A teh b "), "A tea b ");
    rules.remove_pair("teh");
    assert_eq!(type_with(&rules, "A teh b "), "A the b ");

    for rule in Rule::ALL {
        rules.set(rule, false);
        assert!(!rules.is_on(rule));
    }
    let keys = "teh THe. tHE monday 'a' a--b (c) 1/2 1st घर| घरहरु ";
    assert_eq!(type_with(&rules, keys), keys);
}

#[test]
fn the_change_is_only_the_word() {
    let rules = AutoCorrect::new();
    let long = "Some words. ".repeat(1000) + "It is teh";
    let found = rules.correct(&long, ' ', RunLanguage::Auto).unwrap();
    assert_eq!((&long[found.range], found.text.as_str()), ("teh", "the"));
    let caps = rules.correct("tHIS", ' ', RunLanguage::Auto).unwrap();
    assert!(caps.turn_off_caps_lock);
    assert_eq!(rules.correct("teh", ' ', RunLanguage::Other), None);
    assert_eq!(rules.correct("te", 'h', RunLanguage::Auto), None);
}
