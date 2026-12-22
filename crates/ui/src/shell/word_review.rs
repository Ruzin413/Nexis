//! The Review tab: proofing, comments and tracked changes.

use super::ribbon::{Button, Choices, Entry, Field, Group, Small};
use super::{FileCommand, Shell};
use crate::actions::{CompareWith, Restrict, ReviewCommand as R, ShowMarkup, WordCommand as C};

fn compare_group() -> Group {
    let with = |name, help, with| Entry::new(name).help(help).does(FileCommand::Compare(with));
    Group::new("compare-group", "Compare", "columns-2").item(
        Button::new("compare", "columns-2", "Compare")
            .big()
            .letters("M")
            .help("See what is different between this document and another file.")
            .drop(move |_, _| {
                Choices::new([
                    with(
                        "With an older version...",
                        "What changed since then, as tracked changes in a new document.",
                        CompareWith::Older,
                    ),
                    with(
                        "With a newer version...",
                        "What the other file changed, as tracked changes in a new document.",
                        CompareWith::Newer,
                    ),
                    with(
                        "Combine with another person's copy...",
                        "The changes and comments of both in one new document.",
                        CompareWith::Combine,
                    ),
                ])
            }),
    )
}

impl Shell {
    pub(super) fn word_review_groups(&self) -> Vec<Group> {
        vec![
            self.proofing_group(),
            self.speech_group(),
            self.access_group(),
            self.comments_group(),
            self.tracking_group(),
            self.changes_group(),
            compare_group(),
            self.protect_group(),
        ]
    }

    fn proofing_group(&self) -> Group {
        let spelling = Button::new("spelling", "spell-check", "Spelling & Grammar")
            .big()
            .keys("F7")
            .letters("S")
            .on(self.word_ribbon.state.review.spelling)
            .help("Go from one mistake to the next, in English and Nepali.")
            .does(C::Review(R::Spelling))
            .drop(|_, _| {
                Choices::new([
                    Entry::new("Check the document").does(C::Review(R::Spelling)),
                    Entry::new("Rules, corrections and dictionary...")
                        .icon("settings")
                        .does(C::Review(R::Proofing)),
                ])
            });
        let thesaurus = Button::new("thesaurus", "book-text", "Thesaurus")
            .keys("Shift+F7")
            .letters("E")
            .help("Other words for the one at the caret.")
            .does(C::Review(R::Thesaurus));
        let language = Button::new("language", "languages", "Language")
            .letters("U")
            .help("Say which language the selected text is in, or that it is not to be checked.")
            .does(C::Review(R::Language));
        let count = Button::new("count", "file-text", "Word Count")
            .letters("W")
            .help("Pages, words, letters and lines.")
            .does(C::Review(R::WordCount));
        Group::new("proofing", "Proofing", "spell-check")
            .item(spelling)
            .rows([
                vec![Small::Button(thesaurus)],
                vec![Small::Button(language)],
                vec![Small::Button(count)],
            ])
    }

    fn speech_group(&self) -> Group {
        Group::new("speech", "Speech", "volume-2").item(
            Button::new("read-aloud", "volume-2", "Read Aloud")
                .big()
                .keys("Ctrl+Alt+Space")
                .letters("R")
                .on(self.word_ribbon.state.review.reading)
                .help(
                    "Listen to the text from the caret on. Each word is marked while it is spoken.",
                )
                .does(C::Review(R::ReadAloud)),
        )
    }

    fn access_group(&self) -> Group {
        Group::new("access", "Accessibility", "accessibility").item(
            Button::new("check-access", "accessibility", "Check Accessibility")
                .big()
                .letters("Y")
                .on(self.word_ribbon.state.review.access)
                .help("Find what is hard to use for people who listen to the document or do not see well, and mend it.")
                .does(C::Review(R::Access)),
        )
    }

    fn comments_group(&self) -> Group {
        let s = self.word_ribbon.state;
        Group::new("comments", "Comments", "message-square")
            .item(
                Button::new("new-comment", "message-square-plus", "New Comment")
                    .big()
                    .keys("Ctrl+Alt+M")
                    .letters("C")
                    .help("Say something about the selected text.")
                    .enabled(s.can_comment)
                    .does(C::Review(R::NewComment)),
            )
            .item(
                Button::new("delete-comment", "trash-2", "Delete")
                    .letters("D")
                    .help("Delete the comment the caret is in.")
                    .does(C::Review(R::DeleteComment))
                    .enabled(s.in_comment)
                    .drop(|shell, _| {
                        let here = shell.word_ribbon.state.in_comment;
                        Choices::new([
                            Entry::new("Delete this comment")
                                .enabled(here)
                                .does(C::Review(R::DeleteComment)),
                            Entry::new("Delete all resolved comments")
                                .does(C::Review(R::DeleteResolved)),
                            Entry::new("Delete all comments").does(C::Review(R::DeleteAllComments)),
                        ])
                    }),
            )
            .item(
                Button::new("previous-comment", "arrow-left", "Previous")
                    .letters("V")
                    .help("Go to the comment before.")
                    .does(C::Review(R::PreviousComment)),
            )
            .item(
                Button::new("next-comment", "arrow-right", "Next")
                    .letters("N")
                    .help("Go to the comment after.")
                    .does(C::Review(R::NextComment)),
            )
            .item(
                Button::new("show-comments", "message-square", "Show Comments")
                    .letters("PC")
                    .help("Show or hide the comments beside the page.")
                    .on(s.review.comments)
                    .does(C::Review(R::ToggleComments)),
            )
    }

    fn tracking_group(&self) -> Group {
        let s = self.word_ribbon.state;
        let shown = Field::new("show-markup", "Show Changes", s.review.show.name(), 124.)
            .letters("TD")
            .help("How changes show on the page. The document stays the same.")
            .drop(|shell, _| {
                let now = shell.word_ribbon.state.review.show;
                Choices::new(ShowMarkup::ALL.map(|(show, name, help)| {
                    Entry::new(name)
                        .help(help)
                        .on(show == now)
                        .does(C::Review(R::Show(show)))
                }))
            });
        let kinds = Button::new("markup-kinds", "eye", "What to Show")
            .letters("TM")
            .on(s.review.some_hidden())
            .help("Which kinds of changes show, and whose.")
            .drop(|shell, _| {
                let r = shell.word_ribbon.state.review;
                Choices::new([
                    Entry::new("Insertions and deletions")
                        .on(r.text)
                        .does(C::Review(R::ToggleText)),
                    Entry::new("Formatting")
                        .on(r.formatting)
                        .does(C::Review(R::ToggleFormatting)),
                    Entry::new("Comments")
                        .on(r.comments)
                        .does(C::Review(R::ToggleComments)),
                    Entry::line(),
                    Entry::new("Choose people in the list of changes...")
                        .icon("users")
                        .does(C::Review(R::Pane)),
                ])
            });
        let pane = Button::new("review-pane", "panel-right", "List of Changes")
            .letters("TP")
            .on(s.review.pane)
            .help("Every change and comment in a list beside the page.")
            .does(C::Review(R::Pane));
        Group::new("tracking", "Tracking", "pen-line")
            .item(
                Button::new("track-changes", "pen-line", "Track Changes")
                    .big()
                    .keys("Ctrl+Shift+E")
                    .letters("G")
                    .help(
                        "Mark what is changed from now on, so that it can be accepted or rejected.",
                    )
                    .on(s.tracking)
                    .does(C::Review(R::ToggleTracking)),
            )
            .rows([
                vec![Small::Field(shown)],
                vec![Small::Button(kinds)],
                vec![Small::Button(pane)],
            ])
    }

    fn protect_group(&self) -> Group {
        let now = self.word_ribbon.state.review.protected;
        let entry = move |name, to| {
            Entry::new(name)
                .on(now == Some(to))
                .does(C::Review(R::Protect(Some(to))))
        };
        let button = Button::new("restrict", "lock", "Restrict Editing")
            .big()
            .letters("PE")
            .on(now.is_some())
            .help(
                "Choose what other people can do with this document, with or without a password.",
            );
        Group::new("protect", "Protect", "lock").item(match now {
            Some(_) => button.does(C::Review(R::Protect(None))),
            None => button.drop(move |_, _| {
                Choices::new([
                    entry("Allow only reading", Restrict::Reading),
                    entry("Allow only comments", Restrict::Comments),
                    entry("Allow only tracked changes", Restrict::Tracked),
                    entry("Allow only filling in forms", Restrict::Forms),
                ])
            }),
        })
    }

    fn changes_group(&self) -> Group {
        let settle = |id, icon, name, letters, accept: bool| {
            let (here, all, some) = match accept {
                true => (R::Accept, R::AcceptAll, R::AcceptShown),
                false => (R::Reject, R::RejectAll, R::RejectShown),
            };
            Button::new(id, icon, name)
                .big()
                .letters(letters)
                .help(match accept {
                    true => "Keep the change and go to the next one.",
                    false => "Undo the change and go to the next one.",
                })
                .does(C::Review(here))
                .drop(move |shell, _| {
                    let some_hidden = shell.word_ribbon.state.review.some_hidden();
                    let word = if accept { "Accept" } else { "Reject" };
                    Choices::new([
                        Entry::new(format!("{word} and go to the next")).does(C::Review(here)),
                        Entry::new(format!("{word} all changes shown"))
                            .enabled(some_hidden)
                            .does(C::Review(some)),
                        Entry::new(format!("{word} all changes")).does(C::Review(all)),
                    ])
                })
        };
        Group::new("changes", "Changes", "check")
            .item(settle("accept", "check", "Accept", "A", true))
            .item(settle("reject", "x", "Reject", "J", false))
            .item(
                Button::new("previous-change", "arrow-left", "Previous")
                    .letters("F")
                    .help("Go to the change before.")
                    .does(C::Review(R::PreviousChange)),
            )
            .item(
                Button::new("next-change", "arrow-right", "Next")
                    .letters("H")
                    .help("Go to the change after.")
                    .does(C::Review(R::NextChange)),
            )
    }
}
