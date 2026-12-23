//! Some templates on the start page and under File > New, those of the
//! program in use first, and the way to all of them.

use ed_ui::controls::{heading, small_button};
use ed_ui::names::Named;
use ed_ui::theme::{self, rgb};
use gpui::{Context, Entity, Focusable, Window, div, prelude::*, px};

use super::Gallery;
use super::page::{CARD, sign};

/// Two rows on a usual window.
const MOST: usize = 8;

pub struct Strip {
    gallery: Entity<Gallery>,
}

impl Strip {
    pub fn new(gallery: Entity<Gallery>, cx: &mut Context<Self>) -> Strip {
        cx.observe(&gallery, |_, _, cx| cx.notify()).detach();
        Strip { gallery }
    }
}

impl Render for Strip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let place = self.gallery.clone();
        let cards = self.gallery.update(cx, |g, cx| {
            g.need(cx);
            let first = g.first(cx);
            let mut all = g.entries.clone();
            all.sort_by_key(|e| (Some(e.kind) != first, !e.is_own()));
            all.truncate(MOST);
            let mut cards = Vec::new();
            for (i, e) in all.iter().enumerate() {
                let (place, id) = (place.clone(), e.id.clone());
                let color = sign(e.kind).1;
                cards.push(
                    div()
                        .id(("template-card", i))
                        .named(e.about.name.clone())
                        .flex()
                        .flex_col()
                        .w(px(CARD.0 * 0.8 + 2.))
                        .rounded_md()
                        .overflow_hidden()
                        .border_1()
                        .border_color(rgb(theme::BORDER))
                        .bg(rgb(theme::SURFACE))
                        .cursor_pointer()
                        .hover(move |s| s.border_color(rgb(color)).shadow_md())
                        .child(g.thumb(e, (0, 0), (CARD.0 * 0.8, CARD.1 * 0.8), window, cx))
                        .child(
                            div()
                                .px_2()
                                .py_1()
                                .border_t_1()
                                .border_color(rgb(theme::BORDER))
                                .truncate()
                                .child(e.about.name.clone()),
                        )
                        .on_click(move |_, window, cx| {
                            place.update(cx, |g, cx| g.choose(id.clone(), window, cx));
                        }),
                );
            }
            cards
        });
        let place = self.gallery.clone();
        let all =
            small_button("all-templates", "All templates", false).on_click(move |_, window, cx| {
                place.update(cx, |g, cx| {
                    g.chosen = None;
                    // The folder may have changed since.
                    g.reload(cx);
                    let _ = g.shell.update(cx, |s, cx| s.show_templates(window, cx));
                    window.focus(&g.search.focus_handle(cx), cx);
                });
            });
        div()
            .flex()
            .flex_col()
            .gap_3()
            // Its height is known before the templates are.
            .min_h(px(CARD.1 * 0.8 * 2. + 120.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(heading("Templates"))
                    .child(all),
            )
            .child(div().flex().flex_wrap().gap_3().children(cards))
    }
}
