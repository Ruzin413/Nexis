//! The Mailings tab: from the list of people to the finished letters.

use gpui::Context;

use super::ribbon::{Button, Choices, Entry, Group};
use super::word::MAIL_TAB;
use super::{Kind, Shell, ShellEvent};
use crate::actions::{MAIL_KINDS, MailColumns, MailCommand as M, WordCommand as C};

/// Why a button is grey.
const NO_LIST: &str = "Choose the people first, with Select Recipients.";

fn help(there: bool, text: &'static str) -> &'static str {
    match there {
        true => text,
        false => NO_LIST,
    }
}

impl Shell {
    /// The people of a document are read when its Mailings tab is opened,
    /// not before.
    pub(super) fn tab_opened(&mut self, tab: usize, cx: &mut Context<Self>) {
        if tab == MAIL_TAB && self.kind == Kind::Word {
            cx.emit(ShellEvent::Word(C::Mail(M::Show)));
        }
    }

    /// The names of the columns for Insert Merge Field.
    pub fn set_mail_columns(&mut self, columns: MailColumns, cx: &mut Context<Self>) {
        if self.word_ribbon.mail_columns != columns {
            self.word_ribbon.mail_columns = columns;
            cx.notify();
        }
    }

    pub(super) fn word_mail_groups(&self) -> Vec<Group> {
        let s = self.word_ribbon.state.mail;
        let some = s.count > 0;
        let place = match (s.list, s.count) {
            (true, 0) => "Nobody".to_string(),
            (true, n) => format!("{} of {n}", s.at),
            _ => "No list".to_string(),
        };
        vec![
            Group::new("mail-create", "Create", "mail")
                .item(
                    Button::new("mail-envelope", "mail", "Envelopes")
                        .big()
                        .letters("E")
                        .help("One envelope with the address you type.")
                        .does(C::Mail(M::Envelope)),
                )
                .item(
                    Button::new("mail-labels", "tag", "Labels")
                        .big()
                        .letters("L")
                        .help("A sheet of labels that all say the same.")
                        .does(C::Mail(M::Labels)),
                ),
            Group::new("mail-start", "Start Mail Merge", "users")
                .item(
                    Button::new("mail-kind", "file-text", "Start Mail Merge")
                        .big()
                        .letters("S")
                        .help("The same text for many people, each with their own name and address.")
                        .drop(move |_, _| {
                            let kinds = MAIL_KINDS.into_iter().enumerate();
                            let mut all: Vec<Entry> = kinds
                                .map(|(i, (name, icon, help))| {
                                    Entry::new(name)
                                        .icon(icon)
                                        .help(help)
                                        .on(s.kind == Some(i))
                                        .does(C::Mail(M::Kind(Some(i))))
                                })
                                .collect();
                            all.push(Entry::line());
                            all.push(
                                Entry::new("Normal Document")
                                    .icon("x")
                                    .help("End the mail merge. The text stays.")
                                    .on(s.kind.is_none())
                                    .does(C::Mail(M::Kind(None))),
                            );
                            Choices::new(all)
                        }),
                )
                .item(
                    Button::new("mail-people", "users", "Select Recipients")
                        .big()
                        .letters("R")
                        .help("The people that get it: an Excel or CSV file, or a list you type.")
                        .drop(move |_, _| {
                            Choices::new([
                                Entry::new("Use an Existing List...")
                                    .icon("folder-open")
                                    .help("An Excel or CSV file with the names of the columns in its first row.")
                                    .does(C::Mail(M::OpenList)),
                                Entry::new("Type a New List...")
                                    .icon("pen-line")
                                    .help("Type names and addresses here. Nexis keeps them in an Excel file.")
                                    .does(C::Mail(M::TypeList)),
                                Entry::line(),
                                Entry::new("Read the List Again")
                                    .icon("refresh")
                                    .help("After the file was changed.")
                                    .enabled(s.list)
                                    .does(C::Mail(M::Reload)),
                            ])
                        }),
                )
                .item(
                    Button::new("mail-edit", "list-checks", "Edit Recipient List")
                        .big()
                        .letters("D")
                        .help(help(s.list, "See everybody beside the page: sort, filter, leave out."))
                        .on(s.pane)
                        .enabled(s.list || s.pane)
                        .does(C::Mail(M::People)),
                ),
            Group::new("mail-fields", "Write & Insert Fields", "at-sign")
                .item(
                    Button::new("mail-shade", "highlighter", "Highlight Merge Fields")
                        .big()
                        .letters("H")
                        .help("A grey ground shows which words change from person to person. It is not printed.")
                        .on(s.shade)
                        .does(C::Mail(M::Shade)),
                )
                .item(
                    Button::new("mail-address", "square", "Address Block")
                        .big()
                        .letters("A")
                        .help(help(s.list, "Name and address, without empty lines."))
                        .enabled(s.list)
                        .does(C::Mail(M::Address)),
                )
                .item(
                    Button::new("mail-greeting", "message-square", "Greeting Line")
                        .big()
                        .letters("G")
                        .help(help(s.list, "Such as \"Dear Asha Rai,\", with other words where the name is missing."))
                        .enabled(s.list)
                        .does(C::Mail(M::Greeting)),
                )
                .item(
                    Button::new("mail-field", "at-sign", "Insert Merge Field")
                        .big()
                        .letters("I")
                        .help(help(s.list, "A place that is filled from the list."))
                        .enabled(s.list)
                        .drop(|shell, _| {
                            let names = shell.word_ribbon.mail_columns.0.iter().enumerate();
                            Choices::new(names.map(|(i, name)| {
                                Entry::new(name.clone()).does(C::Mail(M::Field(i)))
                            }))
                        }),
                )
                .item(
                    Button::new("mail-rules", "book-logic", "Rules")
                        .letters("U")
                        .help(help(s.list, "Other words for some people, or nothing for them."))
                        .enabled(s.list)
                        .drop(|_, _| {
                            Choices::new([
                                Entry::new("If ... Then ... Else...")
                                    .help("Other words where something is so. With the caret in such a rule: change it.")
                                    .does(C::Mail(M::If)),
                                Entry::new("Merge Record #")
                                    .help("The number of the person: 1, 2, 3.")
                                    .does(C::Mail(M::Number)),
                                Entry::new("Next Record")
                                    .help("What follows is for the next person, on the same page.")
                                    .does(C::Mail(M::NextPerson)),
                                Entry::new("Next Record If...")
                                    .help("Go on with the next person where something is so.")
                                    .does(C::Mail(M::NextIf)),
                                Entry::new("Skip Record If...")
                                    .help("No letter for people of whom something is so.")
                                    .does(C::Mail(M::SkipIf)),
                            ])
                        }),
                )
                .item(
                    Button::new("mail-match", "link", "Match Fields")
                        .letters("T")
                        .help(help(s.list, "Say which column has the first name, the city and so on."))
                        .enabled(s.list)
                        .does(C::Mail(M::Match)),
                )
                .item(
                    Button::new("mail-update", "refresh", "Update Labels")
                        .letters("B")
                        .help("Make all labels like the first one.")
                        .enabled(s.labels)
                        .does(C::Mail(M::UpdateLabels)),
                ),
            Group::new("mail-preview", "Preview Results", "eye")
                .item(
                    Button::new("mail-show", "eye", "Preview Results")
                        .big()
                        .letters("P")
                        .help(help(s.list, "See the text as one person gets it."))
                        .on(s.preview)
                        .enabled(s.list)
                        .does(C::Mail(M::Preview)),
                )
                // Only signs, as in Word: the words beside have room then.
                .rows([vec![
                    Button::new("mail-first", "chevrons-left", "First Record")
                        .letters("Q")
                        .help("The first person.")
                        .enabled(some && s.at > 1)
                        .does(C::Mail(M::First))
                        .into(),
                    Button::new("mail-back", "chevron-left", "Previous Record")
                        .letters("V")
                        .help("The person before.")
                        .enabled(some && s.at > 1)
                        .does(C::Mail(M::Previous))
                        .into(),
                    Button::new("mail-next", "chevron-right", "Next Record")
                        .letters("X")
                        .help("The next person.")
                        .enabled(some && s.at < s.count)
                        .does(C::Mail(M::Next))
                        .into(),
                    Button::new("mail-last", "chevrons-right", "Last Record")
                        .letters("Y")
                        .help("The last person.")
                        .enabled(some && s.at < s.count)
                        .does(C::Mail(M::Last))
                        .into(),
                ]])
                .item(
                    Button::new("mail-place", "users", place)
                        .letters("O")
                        .help(help(s.list, "Who is shown. Press to see everybody."))
                        .enabled(s.list)
                        .does(C::Mail(M::People)),
                )
                .item(
                    Button::new("mail-find", "search", "Find Recipient")
                        .letters("N")
                        .help(help(s.list, "Go to a person by any word of the list."))
                        .enabled(some)
                        .does(C::Mail(M::Find)),
                )
                .item(
                    Button::new("mail-check", "check-errors", "Check for Errors")
                        .letters("K")
                        .help("What is missing or empty, before anything is printed.")
                        .does(C::Mail(M::Check)),
                ),
            Group::new("mail-finish", "Finish", "check").item(
                Button::new("mail-done", "check", "Finish & Merge")
                    .big()
                    .letters("F")
                    .help(help(s.list, "Make the letters for everybody. Nothing is sent by e-mail."))
                    .enabled(some)
                    .drop(|_, _| {
                        Choices::new([
                            Entry::new("One Document with Everybody...")
                                .icon("file-text")
                                .help("A new document that you can still change, letter by letter.")
                                .does(C::Mail(M::Finish)),
                            Entry::new("Print...")
                                .icon("printer")
                                .help("See the pages first, then print them.")
                                .does(C::Mail(M::Print)),
                        ])
                    }),
            ),
        ]
    }
}
