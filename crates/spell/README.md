# How to use ed-spell

Spelling, grammar, AutoCorrect, thesaurus: everything below is in the tree and compiles (`ed_spell::…`).

**One checker per app**: `Checker::new(Settings { english: Language::EnglishUs | EnglishUk, off: vec![], strict_nepali: false })`. `Send + Sync`, clone is cheap: clone it into a background task.
**Problems of one paragraph**: `checker.check(text, &runs) -> Vec<Problem>`, call again only for the changed paragraph. `Run { range: bytes, language: RunLanguage }`; `RunLanguage::from_tag("ne-NP")` takes the w:lang value (`Is`, or `Other` = not checked), `Auto` or no run = by script. `Problem { range (bytes), kind, language, message, suggestions }`; `kind.is_spelling()` = red line, otherwise blue; `kind.name()` for the settings, `Settings.off` switches kinds off.
**Suggestions**: `checker.suggest(word, language) -> Vec<String>` (up to 8, likeliest first), only when the menu or pane opens: `Spelling` problems come with an empty list, all other kinds bring theirs. A few ms: do it in the background or on opening, never per word.
**Add to dictionary / Ignore all**: both `checker.add_words(["word"])`, then check the visible paragraphs again; `remove_word`. You store the words (per user, or per document for Ignore all) and add them at start. **Ignore once**: keep it yourself (paragraph + word) and drop that problem. `with_settings(..)` keeps the words.
**AutoCorrect while typing**: one `AutoCorrect::new()`; on each typed char, `auto.correct(before, typed, RunLanguage) -> Option<Correction>`, `before` = paragraph text before the caret. Insert the typed char first, then replace `correction.range` (bytes in before+typed) by `correction.text` as its own undo step, so Ctrl+Z gives back what was typed; `superscript` = range for 1st, `turn_off_caps_lock` = hint. Not in code or cell formulas. Settings: `Rule::ALL`, `name()`, `is_on`, `set(rule, on)`, `add_pair`, `remove_pair`, `built_in_pairs()`, `never(word)`.
**Thesaurus**: `synonyms(word, Language) -> Vec<Meaning { part, about, synonyms, related, opposites }>`, English only, loads at the first call (background).
**Hyphenation**: `hyphenate(word, Language, Hyphenation { before, after, capitals }) -> Vec<usize>`.
Licence texts for the About page: crates/spell/data/LICENSES.md.
