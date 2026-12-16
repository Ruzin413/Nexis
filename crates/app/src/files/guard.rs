//! When the user must be asked before work is thrown away.

/// Something that closes the spreadsheet, the Word page or both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leave {
    /// Closing the window ends both.
    CloseWindow,
    /// The start page starts over with both.
    GoHome,
    /// Opening a workbook, a new spreadsheet or a recovered copy replaces
    /// the spreadsheet; the Word page stays.
    ReplaceSheet,
    /// A new document replaces the Word page; the spreadsheet stays.
    ReplaceWord,
}

/// What is open now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// The spreadsheet differs from its file, or was never saved and has
    /// changes.
    pub sheet_modified: bool,
    /// The Word page holds text. It cannot be saved yet.
    pub word_text: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Question {
    /// Save, Don't save or Cancel.
    SaveSheet,
    /// The Word page's text will be lost: copy it, drop it, or cancel.
    WordText,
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
    if word && work.word_text {
        q.push(Question::WordText);
    }
    q
}

/// The answer buttons of each question, in the order shown.
pub const SAVE_ANSWERS: [&str; 3] = ["Save", "Don't save", "Cancel"];
pub const WORD_ANSWERS: [&str; 3] = ["Copy text and continue", "Continue without it", "Cancel"];

/// What to do after an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    /// Save the spreadsheet, then go on if that worked.
    Save,
    /// Drop the spreadsheet's changes and its recovery copy.
    Discard,
    CopyWordText,
    /// Go on with nothing more to do for this question.
    GoOn,
    Cancel,
}

/// The meaning of button `index` of `question`. A dialog closed with
/// Escape or the window's X counts as Cancel.
pub fn answer(question: Question, index: Option<usize>) -> Then {
    match (question, index) {
        (Question::SaveSheet, Some(0)) => Then::Save,
        (Question::SaveSheet, Some(1)) => Then::Discard,
        (Question::WordText, Some(0)) => Then::CopyWordText,
        (Question::WordText, Some(1)) => Then::GoOn,
        _ => Then::Cancel,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: Work = Work {
        sheet_modified: true,
        word_text: true,
    };

    #[test]
    fn each_way_out_asks_about_what_it_closes() {
        use Question::*;
        assert_eq!(questions(Leave::CloseWindow, BOTH), [SaveSheet, WordText]);
        assert_eq!(questions(Leave::GoHome, BOTH), [SaveSheet, WordText]);
        assert_eq!(questions(Leave::ReplaceSheet, BOTH), [SaveSheet]);
        assert_eq!(questions(Leave::ReplaceWord, BOTH), [WordText]);
        for leave in [
            Leave::CloseWindow,
            Leave::GoHome,
            Leave::ReplaceSheet,
            Leave::ReplaceWord,
        ] {
            assert!(questions(leave, Work::default()).is_empty());
        }
        let text_only = Work {
            sheet_modified: false,
            word_text: true,
        };
        assert_eq!(questions(Leave::ReplaceSheet, text_only), []);
        assert_eq!(questions(Leave::CloseWindow, text_only), [WordText]);
    }

    #[test]
    fn answers_follow_the_buttons_and_escape_cancels() {
        assert_eq!(SAVE_ANSWERS[2], "Cancel");
        assert_eq!(WORD_ANSWERS[2], "Cancel");
        assert_eq!(answer(Question::SaveSheet, Some(0)), Then::Save);
        assert_eq!(answer(Question::SaveSheet, Some(1)), Then::Discard);
        assert_eq!(answer(Question::SaveSheet, Some(2)), Then::Cancel);
        assert_eq!(answer(Question::SaveSheet, None), Then::Cancel);
        assert_eq!(answer(Question::WordText, Some(0)), Then::CopyWordText);
        assert_eq!(answer(Question::WordText, Some(1)), Then::GoOn);
        assert_eq!(answer(Question::WordText, Some(7)), Then::Cancel);
    }
}
