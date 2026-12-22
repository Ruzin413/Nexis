//! When the user must be asked before work is thrown away.

/// Something that closes the spreadsheet, the Word document, the
/// presentation or all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leave {
    /// Closing the window ends all three.
    CloseWindow,
    /// The start page starts over with all three.
    GoHome,
    /// Opening a workbook, a new spreadsheet or a recovered copy replaces
    /// the spreadsheet; the others stay.
    ReplaceSheet,
    /// Opening a document, a new one or a recovered copy replaces the
    /// Word document; the others stay.
    ReplaceWord,
    /// The same for the presentation.
    ReplaceSlides,
    /// Opening a PDF file replaces the one shown, which has no changes.
    ReplacePdf,
}

/// What is open now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// The spreadsheet differs from its file, or was never saved and has
    /// changes.
    pub sheet_modified: bool,
    /// The same for the Word document.
    pub word_modified: bool,
    /// The same for the presentation.
    pub slides_modified: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::enum_variant_names)]
pub enum Question {
    /// Save, Don't save or Cancel, for the workbook.
    SaveSheet,
    /// The same for the Word document.
    SaveWord,
    /// The same for the presentation.
    SaveSlides,
}

/// The questions to ask, in order, before `leave`. Asking stops at the
/// first Cancel.
pub fn questions(leave: Leave, work: Work) -> Vec<Question> {
    let (sheet, word, slides) = match leave {
        Leave::CloseWindow | Leave::GoHome => (true, true, true),
        Leave::ReplaceSheet => (true, false, false),
        Leave::ReplaceWord => (false, true, false),
        Leave::ReplaceSlides => (false, false, true),
        Leave::ReplacePdf => (false, false, false),
    };
    let mut q = Vec::new();
    if sheet && work.sheet_modified {
        q.push(Question::SaveSheet);
    }
    if word && work.word_modified {
        q.push(Question::SaveWord);
    }
    if slides && work.slides_modified {
        q.push(Question::SaveSlides);
    }
    q
}

/// The answer buttons of each question, in the order shown.
pub const SAVE_ANSWERS: [&str; 3] = ["Save", "Don't save", "Cancel"];

/// What to do after an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    /// Save the document asked about, then go on if that worked.
    Save,
    /// Drop its changes and its recovery copy.
    Discard,
    Cancel,
}

/// The meaning of button `index` of `question`. A dialog closed with
/// Escape or the window's X counts as Cancel.
pub fn answer(question: Question, index: Option<usize>) -> Then {
    let _ = question;
    match index {
        Some(0) => Then::Save,
        Some(1) => Then::Discard,
        _ => Then::Cancel,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Work = Work {
        sheet_modified: true,
        word_modified: true,
        slides_modified: true,
    };

    #[test]
    fn each_way_out_asks_about_what_it_closes() {
        use Question::*;
        assert_eq!(
            questions(Leave::CloseWindow, ALL),
            [SaveSheet, SaveWord, SaveSlides]
        );
        assert_eq!(
            questions(Leave::GoHome, ALL),
            [SaveSheet, SaveWord, SaveSlides]
        );
        assert_eq!(questions(Leave::ReplaceSheet, ALL), [SaveSheet]);
        assert_eq!(questions(Leave::ReplaceWord, ALL), [SaveWord]);
        assert_eq!(questions(Leave::ReplaceSlides, ALL), [SaveSlides]);
        for leave in [
            Leave::CloseWindow,
            Leave::GoHome,
            Leave::ReplaceSheet,
            Leave::ReplaceWord,
            Leave::ReplaceSlides,
        ] {
            assert!(questions(leave, Work::default()).is_empty());
        }
        let word_only = Work {
            word_modified: true,
            ..Work::default()
        };
        assert_eq!(questions(Leave::ReplaceSheet, word_only), []);
        assert_eq!(questions(Leave::CloseWindow, word_only), [SaveWord]);
        let slides_only = Work {
            slides_modified: true,
            ..Work::default()
        };
        assert_eq!(questions(Leave::ReplaceWord, slides_only), []);
        assert_eq!(questions(Leave::GoHome, slides_only), [SaveSlides]);
    }

    #[test]
    fn answers_follow_the_buttons_and_escape_cancels() {
        assert_eq!(SAVE_ANSWERS[2], "Cancel");
        for q in [
            Question::SaveSheet,
            Question::SaveWord,
            Question::SaveSlides,
        ] {
            assert_eq!(answer(q, Some(0)), Then::Save);
            assert_eq!(answer(q, Some(1)), Then::Discard);
            assert_eq!(answer(q, Some(2)), Then::Cancel);
            assert_eq!(answer(q, None), Then::Cancel);
            assert_eq!(answer(q, Some(7)), Then::Cancel);
        }
    }
}
