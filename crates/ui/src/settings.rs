//! The settings of the whole app, on one page.
//!
//! The page shows [`Preferences`] and reports every change at once as
//! [`SettingsEvent::Changed`]; the app keeps them and puts them into effect.
//! The AI part is [`AiSettings`], with its own events.

use std::ops::Range;
use std::path::PathBuf;

use gpui::{
    App, Context, DismissEvent, Div, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    KeyBinding, MouseButton, SharedString, Stateful, Subscription, Window, actions, anchored,
    deferred, div, img, prelude::*, px, uniform_list,
};

use crate::ai_settings::{AiSettings, ServiceEvent};
use crate::controls::{check, choice, heading, icon_button, label, muted, small_button};
use crate::fonts::{FontPicker, Picked};
use crate::icons::{LOGO, icon};
use crate::names::Named;
use crate::theme::{self, Look, rgb};
use crate::units::{self, Unit};

actions!(settings, [OpenSettings, CloseSettings]);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-,", OpenSettings, None),
        KeyBinding::new("escape", CloseSettings, Some("Settings")),
    ]);
}

/// Font sizes offered for new documents, in points.
pub const NEW_SIZES: [f32; 8] = [9.0, 10.0, 10.5, 11.0, 12.0, 13.0, 14.0, 16.0];

/// How often recovery copies are written: seconds, and the words for it.
/// 0 is a moment after typing stops.
pub const COPY_TIMES: [(u32, &str); 4] = [
    (0, "When I pause typing"),
    (60, "Every minute"),
    (300, "Every 5 minutes"),
    (600, "Every 10 minutes"),
];

/// Units that lengths are shown in. Every box takes the others too.
pub const LENGTHS: [(Unit, &str); 4] = [
    (Unit::Cm, "Centimeters"),
    (Unit::Mm, "Millimeters"),
    (Unit::Inch, "Inches"),
    (Unit::Point, "Points"),
];

/// What the user chose.
#[derive(Clone, Debug, PartialEq)]
pub struct Preferences {
    /// Open the last file at the start instead of the start page.
    pub open_last: bool,
    pub look: Look,
    /// Word pages are dark too while the look is.
    pub dark_pages: bool,
    /// Of new Word documents.
    pub font: SharedString,
    /// In points.
    pub size: f32,
    /// One of [`LENGTHS`].
    pub unit: Unit,
    /// Keep recovery copies of unsaved work.
    pub copies: bool,
    /// One of [`COPY_TIMES`].
    pub copy_secs: u32,
    /// Where a file saved for the first time goes; `None` is Documents.
    pub folder: Option<PathBuf>,
    /// Where the user's own templates are; `None` is where Office has them.
    pub templates: Option<PathBuf>,
    /// Whether Nexis looks for new versions by itself; `None` until the user
    /// has said it.
    pub look_for_updates: Option<bool>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            open_last: false,
            look: Look::Light,
            dark_pages: false,
            font: "Calibri".into(),
            size: 11.0,
            unit: Unit::Cm,
            copies: true,
            copy_secs: 0,
            folder: None,
            templates: None,
            look_for_updates: None,
        }
    }
}

/// What the About part shows.
#[derive(Clone, Debug, Default)]
pub struct About {
    pub version: SharedString,
    /// Such as "build 1234, 24 December 2026"; empty for one made by hand.
    pub build: SharedString,
    /// There is a place to look for newer ones.
    pub can_update: bool,
    /// The software inside, one line each: name, version and licence.
    pub licences: Vec<SharedString>,
    /// The full texts are there to open.
    pub has_texts: bool,
}

pub enum SettingsEvent {
    Changed(Preferences),
    /// Ask for the folder new files are saved in.
    PickFolder,
    /// Open the full licence texts.
    LicenceTexts,
    /// Look for a new version now.
    LookForUpdate,
    /// Open what is set for spelling and corrections.
    Spelling,
    Close,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    General,
    Editing,
    Saving,
    Ai,
    About,
}

const SECTIONS: [(Section, &str, &str); 5] = [
    (Section::General, "General", "house"),
    (Section::Editing, "Editing", "type"),
    (Section::Saving, "Saving", "save"),
    (Section::Ai, "AI", "sparkles"),
    (Section::About, "About", "file-text"),
];

pub struct Settings {
    focus: FocusHandle,
    section: Section,
    now: Preferences,
    about: About,
    /// What came of looking for a new version.
    update_line: SharedString,
    ai: Entity<AiSettings>,
    /// The list of fonts, while it is open.
    fonts: Option<(Entity<FontPicker>, [Subscription; 2])>,
}

impl EventEmitter<SettingsEvent> for Settings {}

impl Focusable for Settings {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Settings {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            section: Section::General,
            now: Preferences::default(),
            about: About::default(),
            update_line: SharedString::default(),
            ai: cx.new(AiSettings::new),
            fonts: None,
        }
    }

    pub fn ai(&self) -> Entity<AiSettings> {
        self.ai.clone()
    }

    pub fn preferences(&self) -> &Preferences {
        &self.now
    }

    pub fn set_preferences(&mut self, now: Preferences, cx: &mut Context<Self>) {
        units::set_lengths(now.unit);
        self.now = now;
        cx.notify();
    }

    pub fn set_update_line(&mut self, line: SharedString, cx: &mut Context<Self>) {
        self.update_line = line;
        cx.notify();
    }

    pub fn set_about(&mut self, about: About, cx: &mut Context<Self>) {
        self.about = about;
        cx.notify();
    }

    /// Goes to a part, and puts the keyboard where that part takes it.
    pub fn show(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        self.section = section;
        self.fonts = None;
        let focus = match section {
            Section::Ai => self.ai.focus_handle(cx),
            _ => self.focus.clone(),
        };
        window.focus(&focus, cx);
        cx.notify();
    }

    fn change(&mut self, change: impl FnOnce(&mut Preferences), cx: &mut Context<Self>) {
        let mut next = self.now.clone();
        change(&mut next);
        if next != self.now {
            units::set_lengths(next.unit);
            self.now = next.clone();
            cx.emit(SettingsEvent::Changed(next));
            cx.notify();
        }
    }

    /// A row of choices; `set` puts the one clicked into the preferences.
    fn choices<T: Clone + PartialEq + 'static>(
        &self,
        id: &'static str,
        options: impl IntoIterator<Item = (T, SharedString)>,
        chosen: &T,
        set: fn(&mut Preferences, T),
        cx: &mut Context<Self>,
    ) -> Div {
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .children(options.into_iter().enumerate().map(|(i, (value, text))| {
                choice((id, i), text, value == *chosen).on_click(cx.listener(
                    move |this, _, _, cx| {
                        let value = value.clone();
                        this.change(|p| set(p, value), cx)
                    },
                ))
            }))
    }

    fn general(&self, cx: &mut Context<Self>) -> Div {
        let p = &self.now;
        part("General")
            .child(
                setting("When Nexis starts, open")
                    .child(self.choices(
                        "open-last",
                        [(false, "The start page".into()), (true, "The last file".into())],
                        &p.open_last,
                        |p, v| p.open_last = v,
                        cx,
                    ))
                    .when(p.open_last, |d| {
                        d.child(muted(
                            "After a crash, or when the file is not there any more, the start page opens instead.",
                        ))
                    }),
            )
            .child(
                setting("Look")
                    .child(self.choices(
                        "look",
                        [
                            (Look::Light, "Light".into()),
                            (Look::Dark, "Dark".into()),
                            (
                                Look::System,
                                if cfg!(windows) {
                                    "As Windows is set".into()
                                } else {
                                    "As the desktop is set".into()
                                },
                            ),
                        ],
                        &p.look,
                        |p, v| p.look = v,
                        cx,
                    ))
                    .when(p.look != Look::Light, |d| {
                        d.child(
                            check("dark-pages", "Dark pages in Word", p.dark_pages).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.change(|p| p.dark_pages = !p.dark_pages, cx)
                                }),
                            ),
                        )
                        .child(muted(
                            "Without this, pages stay white like paper. Dark pages change only what you see: files, prints and PDFs keep their colors. Spreadsheets and slides stay light for now.",
                        ))
                    }),
            )
            .when(self.about.can_update, |d| d.child(self.updates(cx)))
    }

    /// New versions of Nexis.
    fn updates(&self, cx: &mut Context<Self>) -> Div {
        let on = self.now.look_for_updates == Some(true);
        setting("New versions")
            .child(
                check("look-for-updates", "Look for new versions by itself", on).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.change(|p| p.look_for_updates = Some(!on), cx)
                    }),
                ),
            )
            .child(muted(crate::updates::SENT))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        small_button("look-now", "Look now", false).on_click(
                            cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::LookForUpdate)),
                        ),
                    )
                    .child(muted(self.update_line.clone())),
            )
    }

    fn editing(&self, cx: &mut Context<Self>) -> Div {
        let p = &self.now;
        part("Editing")
            .child(setting("Font of new Word documents").child(self.font(cx)))
            .child(
                setting("Size of new Word documents, in points")
                    .child(self.choices(
                        "size",
                        NEW_SIZES.map(|s| (s, s.to_string().into())),
                        &p.size,
                        |p, v| p.size = v,
                        cx,
                    ))
                    .child(muted(
                        "Documents you already have keep their own font and size.",
                    )),
            )
            .child(
                setting("Show lengths in")
                    .child(self.choices(
                        "unit",
                        LENGTHS.map(|(unit, name)| (unit, name.into())),
                        &p.unit,
                        |p, v| p.unit = v,
                        cx,
                    ))
                    .child(muted(
                        "For margins, indents and sizes. You can type any unit in a box, such as 2 cm or 0.5 in.",
                    )),
            )
            .child(
                setting("Spelling and corrections while typing").child(
                    div().flex().child(
                        small_button("spelling", "Spelling and corrections...", false)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Spelling))),
                    ),
                ),
            )
    }

    /// The font with the list of all fonts below it.
    fn font(&self, cx: &mut Context<Self>) -> Div {
        let name = self.now.font.clone();
        let button = div()
            .id("font")
            .flex()
            .items_center()
            .justify_between()
            .w(px(320.))
            .h(px(32.))
            .px_3()
            .rounded_md()
            .border_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::SURFACE))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::HOVER)))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(16.))
                    .font_family(name.clone())
                    .child(name),
            )
            .child(icon("chevron-down", 14., theme::MUTED))
            .on_click(cx.listener(|this, _, window, cx| this.open_fonts(window, cx)));
        div()
            .child(button)
            .when_some(self.fonts.as_ref(), |d, (picker, _)| {
                d.child(
                    deferred(
                        anchored().snap_to_window_with_margin(px(8.)).child(
                            div()
                                .mt_1()
                                .rounded_md()
                                .border_1()
                                .border_color(rgb(theme::BORDER))
                                .bg(rgb(theme::PANEL))
                                .shadow_lg()
                                .occlude()
                                .child(picker.clone())
                                .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                                    this.close_fonts(window, cx);
                                })),
                        ),
                    )
                    .with_priority(1),
                )
            })
    }

    fn open_fonts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.now.font.clone();
        let picker = cx.new(|cx| FontPicker::new(now, None, window, cx));
        let watch = [
            cx.subscribe(&picker, |this, _, picked: &Picked, cx| {
                if let Picked::Choose(font) = picked {
                    let font = font.clone();
                    this.change(|p| p.font = font, cx);
                }
            }),
            cx.subscribe_in(&picker, window, |this, _, _: &DismissEvent, window, cx| {
                this.close_fonts(window, cx);
            }),
        ];
        window.focus(&picker.focus_handle(cx), cx);
        self.fonts = Some((picker, watch));
        cx.notify();
    }

    fn close_fonts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fonts = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn saving(&self, cx: &mut Context<Self>) -> Div {
        let p = &self.now;
        let folder = match &p.folder {
            Some(folder) => folder.to_string_lossy().into_owned(),
            None => "Documents".to_owned(),
        };
        part("Saving")
            .child(
                setting("Autosave")
                    .child(
                        div().flex().child(
                            check(
                                "copies",
                                "Keep recovery copies of unsaved work",
                                p.copies,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.change(|p| p.copies = !p.copies, cx)
                            })),
                        ),
                    )
                    .when(p.copies, |d| {
                        d.child(self.choices(
                            "copy-secs",
                            COPY_TIMES.map(|(secs, text)| (secs, text.into())),
                            &p.copy_secs,
                            |p, v| p.copy_secs = v,
                            cx,
                        ))
                    })
                    .child(muted(if p.copies {
                        "If Nexis or the PC stops, the start page offers the copy. Your file itself changes only when you save it."
                    } else {
                        "Without copies, a crash or a power cut loses everything since you last saved."
                    })),
            )
            .child(
                setting("Folder for new files")
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon("folder-open", 16., theme::MUTED))
                            .child(div().min_w_0().truncate().child(folder))
                            .child(
                                small_button("pick-folder", "Choose\u{2026}", false).on_click(
                                    cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::PickFolder)),
                                ),
                            )
                            .when(p.folder.is_some(), |d| {
                                d.child(
                                    small_button("reset-folder", "Use Documents", false).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.change(|p| p.folder = None, cx)
                                        }),
                                    ),
                                )
                            }),
                    )
                    .child(muted(
                        "Where the Save dialog starts for a file that has never been saved.",
                    )),
            )
    }

    fn about(&self, cx: &mut Context<Self>) -> Div {
        let about = &self.about;
        part("About")
            .size_full()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_3()
                    .child(img(LOGO).size(px(48.)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(heading("Nexis").text_size(px(20.)))
                            .child(muted(match about.build.is_empty() {
                                true => format!("Version {}", about.version),
                                false => format!("Version {}, {}", about.version, about.build),
                            })),
                    ),
            )
            .child(
                setting("Software, fonts and icons inside Nexis")
                    .flex_1()
                    .min_h_0()
                    .child(muted(format!(
                        "{} parts by other people, with their licenses.",
                        about.licences.len()
                    )))
                    .when(about.has_texts, |d| {
                        d.child(
                            div().flex().child(
                                small_button("licence-texts", "Open the full license texts", false)
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(SettingsEvent::LicenceTexts)
                                    })),
                            ),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_h_0()
                            .p_2()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(theme::BORDER))
                            .bg(rgb(theme::SURFACE))
                            .child(
                                uniform_list(
                                    "licenses",
                                    about.licences.len(),
                                    cx.processor(|this, range: Range<usize>, _, _| {
                                        this.about.licences[range]
                                            .iter()
                                            .map(|line| {
                                                div()
                                                    .truncate()
                                                    .text_size(px(12.))
                                                    .child(line.clone())
                                            })
                                            .collect()
                                    }),
                                )
                                .size_full(),
                            ),
                    ),
            )
    }

    fn sections(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(200.))
            .p_3()
            .gap_0p5()
            .border_r_1()
            .border_color(rgb(theme::BORDER))
            .children(
                SECTIONS
                    .iter()
                    .enumerate()
                    .map(|(i, &(section, name, image))| {
                        let here = section == self.section;
                        section_row(i, name, image, here).on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.show(section, window, cx);
                                if section == Section::Ai {
                                    this.ai.update(cx, |_, cx| cx.emit(ServiceEvent::Shown));
                                }
                            },
                        ))
                    }),
            )
    }
}

fn section_row(i: usize, name: &'static str, image: &str, here: bool) -> Stateful<Div> {
    div()
        .id(("section", i))
        .named_as(gpui::Role::Tab, name)
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .rounded_md()
        .cursor_pointer()
        .text_size(px(14.))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .map(|d| {
            if here {
                d.bg(rgb(theme::SELECTED)).font_weight(FontWeight::SEMIBOLD)
            } else {
                d.hover(|s| s.bg(rgb(theme::HOVER)))
            }
        })
        .child(icon(
            image,
            16.,
            if here { theme::FOCUS } else { theme::TEXT },
        ))
        .child(name)
}

fn part(name: &'static str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_6()
        .max_w(px(720.))
        .child(heading(name).text_size(px(20.)))
}

fn setting(name: &'static str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(label(name).text_size(px(13.)))
}

impl Render for Settings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = div()
            .id("settings-content")
            .flex_1()
            .min_w_0()
            .h_full()
            .p_6();
        let content = match self.section {
            Section::General => content.overflow_y_scroll().child(self.general(cx)),
            Section::Editing => content.overflow_y_scroll().child(self.editing(cx)),
            Section::Saving => content.overflow_y_scroll().child(self.saving(cx)),
            Section::Ai => content.child(self.ai.clone()),
            Section::About => content.child(self.about(cx)),
        };
        div()
            .id("settings-page")
            .key_context("Settings")
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &CloseSettings, _, cx| cx.emit(SettingsEvent::Close)))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::PANEL))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .h(px(44.))
                    .px_3()
                    .border_b_1()
                    .border_color(rgb(theme::BORDER))
                    .child(
                        icon_button("settings-back", "arrow-left")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Close))),
                    )
                    .child(heading("Settings").text_size(px(15.))),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.sections(cx))
                    .child(content),
            )
    }
}
