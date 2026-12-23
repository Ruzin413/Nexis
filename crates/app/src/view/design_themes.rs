//! Themes in files of their own, and the look for new documents.

use std::path::PathBuf;

use ed_model::doc::{Theme, ThemeFonts};
use ed_ui::dialog::{Dialog, Input, Row};
use gpui::{AsyncWindowContext, Context, PathPromptOptions, PromptLevel, Window};

use super::{DocumentView, design_default};
use crate::files::disk;

/// Fonts of another theme; the one for Devanagari stays when the other
/// names none.
fn kept(new: &mut ThemeFonts, old: &ThemeFonts) {
    if new.cs.is_empty() && !new.scripts.contains_key("Deva") {
        new.cs = old.cs.clone();
    }
}

/// The fonts for Devanagari of the old theme when the new one names none.
pub(crate) fn kept_fonts(mut new: Theme, old: &Theme) -> Theme {
    kept(&mut new.major, &old.major);
    kept(&mut new.minor, &old.minor);
    new
}

async fn tell(cx: &mut AsyncWindowContext, title: &str, why: &str) {
    let level = PromptLevel::Warning;
    let shown = cx.update(|window, cx| window.prompt(level, title, Some(why), &["OK"], cx));
    if let Ok(answer) = shown {
        let _ = answer.await;
    }
}

impl DocumentView {
    /// Takes the theme of a file: one for themes, or any document.
    pub(super) fn browse_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Use the Theme".into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let read = cx.background_executor().spawn(async move {
                let bytes = disk::read(&path).map_err(|e| e.to_string())?;
                ed_docx::read_theme(&bytes).map_err(|e| e.to_string())
            });
            match read.await {
                Ok(theme) => {
                    let _ = view.update_in(cx, |v, window, cx| v.use_theme(theme, window, cx));
                }
                Err(why) => tell(cx, "There is no theme in this file", &why).await,
            }
        })
        .detach();
    }

    fn use_theme(&mut self, mut theme: Theme, window: &mut Window, cx: &mut Context<Self>) {
        self.word_edit(window, cx, |e| {
            kept(&mut theme.major, &e.theme().major);
            kept(&mut theme.minor, &e.theme().minor);
            e.set_theme(theme);
        });
    }

    pub(super) fn save_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.word() else { return };
        let theme = e.theme().clone();
        let home = std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Documents"));
        let path = cx.prompt_for_new_path(&home.unwrap_or_default(), Some("Theme.thmx"));
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Ok(Some(path))) = path.await else {
                return;
            };
            let write = cx.background_executor().spawn(async move {
                let path = disk::with_ext(path, "thmx");
                let bytes = ed_docx::write_theme(&theme).map_err(|e| e.to_string())?;
                disk::replace_safely(&path, &bytes, &mut disk::RealIo)
                    .map(drop)
                    .map_err(|e| e.to_string())
            });
            if let Err(why) = write.await {
                tell(cx, "The theme was not saved", &why).await;
            }
        })
        .detach();
    }

    pub(super) fn ask_default(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.word().is_none() {
            return;
        }
        let view = cx.entity();
        let was_chosen = design_default::is_chosen();
        let rows = if was_chosen {
            let looks = ["The look of this document", "The look Nexis comes with"];
            vec![
                Row::new("New documents have", Input::choice("look", looks, 0)),
                Row::note("Colors, fonts, effects, styles and the space between paragraphs."),
            ]
        } else {
            vec![
                Row::note("New documents will have the look of this one: its colors, fonts,"),
                Row::note("effects, styles and the space between paragraphs."),
            ]
        };
        Dialog::new("Set as Default")
            .rows(rows)
            .on_ok(move |form, _, cx| {
                let this = !was_chosen || form.chosen("look") == Some(0);
                let v = view.read(cx);
                let doc = v.word().map(|e| e.doc()).filter(|_| this);
                design_default::choose(doc)
                    .map_err(|why| format!("It could not be kept: {why}").into())
            })
            .open(window, cx);
    }
}
