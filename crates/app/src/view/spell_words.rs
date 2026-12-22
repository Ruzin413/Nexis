//! The one checker of the app: its rules, the words and pairs of the user,
//! and how they are kept between two starts.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use ed_ai_client::serde_json::{Value, json};
use ed_model::doc::Doc;
use ed_spell::{AutoCorrect, Checker, Language, ProblemKind, Rule, RunLanguage, Settings};
use ed_store::Store;
use gpui::{App, Global};

const KEY: &str = "app.proofing";
/// More words than anybody adds by hand, and longer ones.
const MOST: usize = 50_000;
const LONGEST: usize = 200;

/// What the user chose.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Proofing {
    /// Lines under words while typing.
    pub lines: bool,
    pub english: Language,
    pub strict_nepali: bool,
    /// Kinds of problem not looked for.
    pub off: Vec<ProblemKind>,
    /// Correct while typing.
    pub corrects: bool,
    pub rules_off: Vec<Rule>,
    pub pairs: BTreeMap<String, String>,
    /// Added to the dictionary.
    pub words: BTreeSet<String>,
}

impl Default for Proofing {
    fn default() -> Self {
        Self {
            lines: true,
            english: Language::EnglishUs,
            strict_nepali: false,
            off: Vec::new(),
            corrects: true,
            rules_off: Vec::new(),
            pairs: BTreeMap::new(),
            words: BTreeSet::new(),
        }
    }
}

fn kind_key(kind: ProblemKind) -> String {
    format!("{kind:?}")
}

fn rule_key(rule: Rule) -> String {
    format!("{rule:?}")
}

impl Proofing {
    /// Anything odd in what was saved is left out.
    fn load(store: &Store) -> Self {
        let saved = store.get_setting(KEY).ok().flatten().unwrap_or(Value::Null);
        let new = Self::default();
        let list = |name: &str| {
            let list = saved[name].as_array().map(Vec::as_slice);
            list.unwrap_or_default().iter().take(MOST)
        };
        let word = |v: &Value| {
            let word = v.as_str()?.trim();
            (!word.is_empty() && word.len() <= LONGEST).then(|| word.to_string())
        };
        let names = |name: &str| -> Vec<&str> { list(name).filter_map(Value::as_str).collect() };
        let (off, rules_off) = (names("off"), names("rules_off"));
        let pair = |v: &Value| Some((word(&v[0])?, word(&v[1])?));
        let english = saved["english"].as_str().and_then(Language::from_tag);
        Self {
            lines: saved["lines"].as_bool().unwrap_or(new.lines),
            english: english.filter(|l| l.is_english()).unwrap_or(new.english),
            strict_nepali: saved["strict_nepali"].as_bool().unwrap_or(false),
            off: ProblemKind::ALL
                .into_iter()
                .filter(|k| off.contains(&kind_key(*k).as_str()))
                .collect(),
            corrects: saved["corrects"].as_bool().unwrap_or(new.corrects),
            rules_off: Rule::ALL
                .into_iter()
                .filter(|r| rules_off.contains(&rule_key(*r).as_str()))
                .collect(),
            pairs: list("pairs").filter_map(pair).collect(),
            words: list("words").filter_map(word).collect(),
        }
    }

    fn save(&self, store: &mut Store) {
        let off: Vec<String> = self.off.iter().map(|k| kind_key(*k)).collect();
        let rules: Vec<String> = self.rules_off.iter().map(|r| rule_key(*r)).collect();
        let pairs: Vec<[&String; 2]> = self.pairs.iter().map(|p| [p.0, p.1]).collect();
        let value = json!({
            "lines": self.lines,
            "english": self.english.tag(),
            "strict_nepali": self.strict_nepali,
            "off": off,
            "corrects": self.corrects,
            "rules_off": rules,
            "pairs": pairs,
            "words": self.words,
        });
        let _ = store.set_setting(KEY, &value);
    }

    fn checker(&self) -> Checker {
        let mut checker = Checker::new(Settings {
            english: self.english,
            off: self.off.clone(),
            strict_nepali: self.strict_nepali,
        });
        checker.add_words(&self.words);
        checker
    }

    fn auto(&self) -> AutoCorrect {
        let mut auto = AutoCorrect::new();
        for rule in &self.rules_off {
            auto.set(*rule, false);
        }
        for (typed, with) in &self.pairs {
            auto.add_pair(typed, with);
        }
        auto
    }
}

/// The checker as every page uses it. There is none in the bare window that
/// is used for measuring.
pub(crate) struct Speller {
    chosen: Proofing,
    checker: Checker,
    auto: AutoCorrect,
    /// Words whose correction was taken back since the start.
    never: Vec<String>,
    /// Goes up with every change to what is checked.
    version: u64,
    store: Option<Arc<Mutex<Store>>>,
}

impl Global for Speller {}

impl Speller {
    fn new(chosen: Proofing, store: Option<Arc<Mutex<Store>>>) -> Self {
        Self {
            checker: chosen.checker(),
            auto: chosen.auto(),
            chosen,
            never: Vec::new(),
            version: 1,
            store,
        }
    }

    /// Makes the one of the app, with what was chosen before.
    /// A new document is in the English that was chosen.
    pub(crate) fn new_language(doc: &mut Doc, cx: &App) {
        let Some(speller) = cx.try_global::<Speller>() else {
            return;
        };
        let to = speller.chosen().english;
        if to != Language::EnglishUs && crate::preferences::is_blank(doc) {
            doc.defaults.chars.language = Some(to.tag().into());
        }
    }

    pub(crate) fn start(store: Arc<Mutex<Store>>, cx: &mut App) {
        let chosen = store.lock().map(|s| Proofing::load(&s)).unwrap_or_default();
        cx.set_global(Self::new(chosen, Some(store)));
    }

    #[cfg(test)]
    pub(crate) fn for_tests(chosen: Proofing) -> Self {
        Self::new(chosen, None)
    }

    pub(crate) fn chosen(&self) -> &Proofing {
        &self.chosen
    }

    pub(crate) fn checker(&self) -> &Checker {
        &self.checker
    }

    pub(crate) fn version(&self) -> u64 {
        self.version
    }

    /// What to put in place of what was just typed. See
    /// [`AutoCorrect::correct`].
    pub(crate) fn correction(
        &self,
        before: &str,
        typed: char,
        language: RunLanguage,
    ) -> Option<ed_spell::Correction> {
        let on = self.chosen.corrects;
        on.then(|| self.auto.correct(before, typed, language))?
    }

    /// The user took the correction of `word` back: not again today.
    pub(crate) fn never(&mut self, word: &str) {
        self.auto.never(word);
        self.never.push(word.to_string());
    }

    /// Changes what is chosen, everywhere and for the next start.
    pub(crate) fn change(cx: &mut App, f: impl FnOnce(&mut Proofing)) {
        let Some(now) = cx.try_global::<Self>() else {
            return;
        };
        let mut chosen = now.chosen.clone();
        f(&mut chosen);
        if chosen == now.chosen {
            return;
        }
        let this = cx.global_mut::<Self>();
        this.checker = chosen.checker();
        this.auto = chosen.auto();
        this.never.iter().for_each(|w| this.auto.never(w));
        this.chosen = chosen;
        this.version += 1;
        if let Some(Ok(mut store)) = this.store.as_ref().map(|s| s.lock()) {
            this.chosen.save(&mut store);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_chosen_is_there_after_a_start() {
        let mut store = Store::in_memory().unwrap();
        assert_eq!(Proofing::load(&store), Proofing::default());
        let chosen = Proofing {
            lines: false,
            english: Language::EnglishUk,
            strict_nepali: true,
            off: vec![ProblemKind::Spacing],
            corrects: false,
            rules_off: vec![Rule::Quotes, Rule::Dashes],
            pairs: [("kinldy".to_string(), "kindly".to_string())].into(),
            words: ["नेक्सिस".to_string(), "Nexis".to_string()].into(),
        };
        chosen.save(&mut store);
        assert_eq!(Proofing::load(&store), chosen);
        let odd = json!({"lines": 3, "english": "ne-NP", "off": ["x", 1],
            "pairs": [["a"], [1, 2], "b", ["", "c"]], "words": [" ", 7, "ok"]});
        store.set_setting(KEY, &odd).unwrap();
        let loaded = Proofing::load(&store);
        let expected = Proofing {
            words: ["ok".to_string()].into(),
            ..Proofing::default()
        };
        assert_eq!(loaded, expected);
    }

    #[test]
    fn own_words_and_pairs_count() {
        let mut s = Speller::for_tests(Proofing {
            pairs: [("hq".to_string(), "Head Office".to_string())].into(),
            words: ["bhaktapurish".to_string()].into(),
            ..Proofing::default()
        });
        let wrong = |s: &Speller, t: &str| s.checker().check(t, &[]).len();
        assert_eq!(wrong(&s, "A bhaktapurish house"), 0);
        assert_eq!(wrong(&s, "A bhaktapurisch house"), 1);
        let auto = |s: &Speller, t: &str| {
            let c = s.correction(t, ' ', RunLanguage::Auto);
            c.map(|c| c.text)
        };
        assert_eq!(auto(&s, "the hq").as_deref(), Some("Head Office"));
        assert_eq!(auto(&s, "in teh").as_deref(), Some("the"));
        s.never("teh");
        assert_eq!(auto(&s, "in teh"), None);
    }
}
