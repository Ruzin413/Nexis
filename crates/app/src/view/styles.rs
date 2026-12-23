//! The styles of a Word document: what the ribbon offers of them, and the
//! pane with all of them beside the page.

use std::rc::Rc;

use ed_editor::rich::{PARA_SPACINGS, StyleLook};
use ed_model::doc::{COLOR_SETS, EFFECT_SETS, FONT_SETS, THEMES, effects};
use ed_ui::actions::{ThemeEffects, WordCatalog, WordStyle, WordTheme};
use ed_ui::readable::readable;
use ed_ui::theme::{self, rgb};
use gpui::{Context, Div, FontWeight, Window, div, prelude::*, px};

use super::DocumentView;
use super::bar::{BarKind, button};

pub(super) const PANE_WIDTH: f32 = 230.0;

/// The styles as they were at a version of the document's.
#[derive(Default)]
pub(super) struct Styles {
    version: Option<u64>,
    looks: Rc<Vec<StyleLook>>,
    catalog: Rc<WordCatalog>,
    pub(super) pane: bool,
}

impl DocumentView {
    /// The styles and themes for the ribbon; the same one until they change.
    pub fn word_catalog(&mut self) -> Rc<WordCatalog> {
        if let Some(e) = self.word()
            && self.styles.version != Some(e.styles_version())
        {
            let looks = e.styles();
            let version = e.styles_version();
            let style = |s: &StyleLook| WordStyle {
                name: s.name.clone().into(),
                font: s.font.clone().into(),
                size: s.size,
                color: s.color,
                bold: s.bold,
                italic: s.italic,
                underline: s.underline,
                in_gallery: s.in_gallery,
            };
            let colors = COLOR_SETS.iter().map(|(n, c)| ((*n).into(), *c));
            let fonts = FONT_SETS
                .iter()
                .map(|(n, h, t)| ((*n).into(), (*h).into(), (*t).into()));
            let themes = THEMES.iter().map(|t| WordTheme {
                name: t.name.into(),
                colors: t.colors,
                headings: t.headings.into(),
                text: t.text.into(),
            });
            let points = |v: i64| v as f32 / 12_700.0;
            let effects = (0..EFFECT_SETS.len()).map(effects).map(|e| ThemeEffects {
                line: points(e.lines[1]),
                shadow: e.shadows[2].as_ref().map(|s| {
                    let (y, x) = (s.direction as f32 / 60_000.0).to_radians().sin_cos();
                    let far = points(s.distance);
                    [x * far, y * far, points(s.blur), s.alpha as f32 / 1e5]
                }),
                name: e.name.into(),
            });
            let fancy = crate::deck::fancy::pictures(|c| e.doc().color_rgb(c));
            self.styles.catalog = Rc::new(WordCatalog {
                styles: looks.iter().map(style).collect(),
                fancy: Rc::new(fancy),
                themes: themes.collect(),
                effects: effects.collect(),
                colors: colors.collect(),
                fonts: fonts.collect(),
                style_sets: ed_editor::rich::style_sets().map(Into::into).collect(),
                para_spacings: PARA_SPACINGS.map(|s| s.0.into()).to_vec(),
            });
            self.styles.looks = Rc::new(looks);
            self.styles.version = Some(version);
        }
        self.styles.catalog.clone()
    }

    /// The place of the caret's paragraph style in the catalog.
    pub(super) fn style_here(&self) -> Option<usize> {
        let (id, _) = self.word()?.para_state().style?;
        self.styles.looks.iter().position(|s| s.id == id)
    }

    pub(super) fn style_named(&mut self, name: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.word_catalog();
        if let Some(i) = self.styles.looks.iter().position(|s| s.name == name) {
            self.use_style(i, w, cx);
        }
    }

    pub(super) fn use_style(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let looks = self.styles.looks.clone();
        if let Some(s) = looks.get(i) {
            self.word_edit(w, cx, |e| {
                e.use_style(&s.id);
            });
        }
    }

    pub(super) fn render_styles(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        if !self.styles.pane {
            return None;
        }
        self.word()?;
        self.word_catalog();
        let here = self.style_here();
        let looks = self.styles.looks.clone();
        let rows = looks.iter().enumerate().map(|(i, s)| {
            let on = here == Some(i);
            let kind = if s.characters { "a" } else { "\u{b6}" };
            let ground = if on { theme::PRESSED } else { theme::HOVER };
            let row = div()
                .id(("style-row", i))
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .cursor_pointer()
                .when(on, |d| d.bg(rgb(theme::PRESSED)))
                .hover(|d| d.bg(rgb(theme::HOVER)))
                .on_mouse_down(gpui::MouseButton::Left, |_, w, _| w.prevent_default())
                .on_click(cx.listener(move |v, _, w, cx| v.use_style(i, w, cx)))
                .child(ed_ui::fonts::lettered(
                    s.font.clone(),
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px((s.size * 1.1).clamp(12.0, 20.0)))
                        .text_color(readable(s.color.unwrap_or(theme::TEXT), ground))
                        .when(s.bold, |d| d.font_weight(FontWeight::BOLD))
                        .when(s.italic, |d| d.italic())
                        .when(s.underline, |d| d.underline())
                        .child(s.name.clone()),
                ))
                .child(div().flex_none().text_color(rgb(theme::MUTED)).child(kind));
            // What can be done with the style at the caret.
            let tools = on.then(|| self.style_tools(s, cx));
            div()
                .flex()
                .flex_col()
                .flex_none()
                .child(row)
                .children(tools)
        });
        let rows: Vec<_> = rows.collect();
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .px_2()
            .py_1p5()
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .child(div().font_weight(FontWeight::BOLD).child("Styles"))
            .child(
                button("close-styles", "Close", false).on_click(cx.listener(|v, _, _, cx| {
                    v.styles.pane = false;
                    cx.notify();
                })),
            );
        let foot = div()
            .flex_none()
            .p_2()
            .border_t_1()
            .border_color(rgb(theme::BORDER))
            .child(
                button("new-style", "New style...", false)
                    .on_click(cx.listener(|v, _, w, cx| v.open_bar(BarKind::NewStyle, w, cx))),
            );
        Some(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .w(px(PANE_WIDTH))
                .h_full()
                .min_h_0()
                .bg(rgb(theme::SURFACE))
                .border_l_1()
                .border_color(rgb(theme::BORDER))
                .text_size(px(13.))
                .text_color(rgb(theme::TEXT))
                .child(head)
                .child(
                    div()
                        .id("style-rows")
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .children(rows),
                )
                .child(foot),
        )
    }

    fn style_tools(&self, s: &StyleLook, cx: &mut Context<Self>) -> Div {
        let ids = [s.id.clone(), s.id.clone()];
        let [next, gone] = ids;
        div()
            .flex()
            .flex_wrap()
            .gap_1()
            .px_2()
            .pb_1p5()
            .bg(rgb(theme::PRESSED))
            .child(
                button("style-update", "Update to match", false).on_click(cx.listener(
                    |v, _, w, cx| {
                        v.word_edit(w, cx, |e| {
                            e.update_style();
                        });
                    },
                )),
            )
            .child(
                button("style-next", "Next place", false).on_click(cx.listener(
                    move |v, _, w, cx| {
                        if v.word_mut().is_some_and(|e| e.next_with_style(&next)) {
                            v.selection_changed(w, cx);
                        }
                    },
                )),
            )
            .when(s.own, |d| {
                d.child(
                    button("style-rename", "Rename...", false).on_click(
                        cx.listener(|v, _, w, cx| v.open_bar(BarKind::RenameStyle, w, cx)),
                    ),
                )
            })
            .when(s.can_delete, |d| {
                d.child(
                    button("style-delete", "Delete", false).on_click(cx.listener(
                        move |v, _, w, cx| {
                            v.word_edit(w, cx, |e| {
                                e.delete_style(&gone);
                            });
                        },
                    )),
                )
            })
    }

    /// Makes a style with the name in the bar, or gives the caret's style
    /// that name. False when it cannot have it.
    pub(super) fn name_style(
        &mut self,
        kind: BarKind,
        name: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut done = false;
        self.word_edit(w, cx, |e| {
            done = match kind {
                BarKind::RenameStyle => {
                    let style = e.para_state().style;
                    style.is_some_and(|(id, _)| e.rename_style(&id, name))
                }
                _ => e.create_style(name),
            };
        });
        done
    }
}
