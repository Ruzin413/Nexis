//! When the user must be asked before work is thrown away.

/// Something that closes the spreadsheet, the Word document or both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leave {
    /// Closing the window ends both.
    CloseWindow,
    /// The start page starts over with both.
    GoHome,
    /// Opening a workbook, a new spreadsheet or a recovered copy replaces
    /// the spreadsheet; the Word page stays.
    ReplaceSheet,
    /// Opening a document, a new one or a recovered copy replaces the
    /// Word document; the spreadsheet stays.
    ReplaceWord,
}

/// What is open now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// The spreadsheet differs from its file, or was never saved and has
    /// changes.
    pub sheet_modified: bool,
    /// The same for the Word document.
    pub word_modified: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Question {
    /// Save, Don't save or Cancel, for the workbook.
    SaveSheet,
    /// The same for the Word document.
    SaveWord,
}

/// The questions to ask, in order, before `leave`. Asking stops at the
/// first Cancel.
pub fn questions(leave: Leave, work: Work) -> Vec<Question> {
    let (sheet, word) = match leave {
        Leave::CloseWindow | Leave::GoHome => (true, true),
        Leave::ReplaceSheet => (true, false),
        Leave::ReplaceWord => (false, true),
    };
    let mut q = Vec::new();
    if sheet && work.sheet_modified {
        q.push(Question::SaveSheet);
    }
    if word && work.word_modified {
        q.push(Question::SaveWord);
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

    const BOTH: Work = Work {
        sheet_modified: true,
        word_modified: true,
    };

    #[test]
    fn each_way_out_asks_about_what_it_closes() {
        use Question::*;
        assert_eq!(questions(Leave::CloseWindow, BOTH), [SaveSheet, SaveWord]);
        assert_eq!(questions(Leave::GoHome, BOTH), [SaveSheet, SaveWord]);
        assert_eq!(questions(Leave::ReplaceSheet, BOTH), [SaveSheet]);
        assert_eq!(questions(Leave::ReplaceWord, BOTH), [SaveWord]);
        for leave in [
            Leave::CloseWindow,
            Leave::GoHome,
            Leave::ReplaceSheet,
            Leave::ReplaceWord,
        ] {
            assert!(questions(leave, Work::default()).is_empty());
        }
        let word_only = Work {
            sheet_modified: false,
            word_modified: true,
        };
        assert_eq!(questions(Leave::ReplaceSheet, word_only), []);
        assert_eq!(questions(Leave::CloseWindow, word_only), [SaveWord]);
    }

    #[test]
    fn answers_follow_the_buttons_and_escape_cancels() {
        assert_eq!(SAVE_ANSWERS[2], "Cancel");
        for q in [Question::SaveSheet, Question::SaveWord] {
            assert_eq!(answer(q, Some(0)), Then::Save);
            assert_eq!(answer(q, Some(1)), Then::Discard);
            assert_eq!(answer(q, Some(2)), Then::Cancel);
            assert_eq!(answer(q, None), Then::Cancel);
            assert_eq!(answer(q, Some(7)), Then::Cancel);
        }
    }
}
