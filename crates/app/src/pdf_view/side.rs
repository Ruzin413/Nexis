//! The view's frame: keys, the pages or the outline at the side, and what
//! lies over the pages.

use std::ops::Range;

use ed_ui::icons::icon;
use ed_ui::theme::{self, rgb};
use ed_ui::{PdfFit, PdfSide};
use gpui::{
    AnyElement, Context, FontWeight, IntoElement, Render, ScrollStrategy, SharedString, Window,
    div, img, prelude::*, px, uniform_list,
};

use super::pane::Pages;
use super::{
    ActualSize, Back, CONTEXT, Copy, Find, FindBefore, FindNext, FirstPage, Forward, GoLeft,
    GoRight, KEY_LINE, Larger, LastPage, LineDown, LineUp, PageAfter, PageBefore, PageWidth,
    PdfCommand, PdfEvent, PdfView, ScreenDown, ScreenUp, SelectAll, Smaller, THUMB, Target,
    Unselect, WholePage,
};

const SIDE_WIDTH: f32 = 216.0;
/// Height of a thumbnail with its number.
const THUMB_ROW: f32 = THUMB + 34.0;
const ENTRY_ROW: f32 = 26.0;

impl PdfView {
    /// The entries of the outline that are not hidden in another.
    fn outline_rows(&self) -> Vec<usize> {
        let Some(open) = &self.open else {
            return Vec::new();
        };
        let mut hidden_below = usize::MAX;
        let mut rows = Vec::new();
        for (i, entry) in open.file.outline.iter().enumerate() {
            if entry.level > hidden_below {
                continue;
            }
            rows.push(i);
            hidden_below = if open.folded.contains(&i) {
                entry.level
            } else {
                usize::MAX
            };
        }
        rows
    }

    /// The entry of the outline that the page belongs to.
    fn outline_place(&self, page: usize) -> Option<usize> {
        let entries = self.open.as_ref()?.file.outline.iter().enumerate();
        let before = entries.filter_map(|(i, entry)| match entry.target {
            Some(Target::Page { index, .. }) if index <= page => Some((index, i)),
            _ => None,
        });
        // The last one of the nearest page before.
        before.max().map(|(_, i)| i)
    }

    fn thumbs(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (dense, current) = (self.dense, self.current_page());
        let Some(open) = &mut self.open else {
            return Vec::new();
        };
        open.listed = range.clone();
        let mut out = Vec::with_capacity(range.len());
        for page in range {
            let (width, height) = open.column.size(page);
            let fit = THUMB / width.max(height);
            let image = open.thumb_key(page, dense);
            let image = image.and_then(|(key, _)| open.thumbs.take(&key));
            let here = page == current;
            out.push(
                div()
                    .id(("pdf-thumb", page))
                    .h(px(THUMB_ROW))
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .cursor_pointer()
                    .child(
                        div()
                            .w(px(width * fit))
                            .h(px(height * fit))
                            .bg(gpui::rgb(0xffffff))
                            .shadow_sm()
                            .when(here, |d| d.border_2().border_color(rgb(theme::FOCUS)))
                            .when_some(image, |d, image| d.child(img(image).size_full())),
                    )
                    .child(
                        div()
                            .text_color(rgb(if here { theme::TEXT } else { theme::MUTED }))
                            .when(here, |d| d.font_weight(FontWeight::SEMIBOLD))
                            .child((page + 1).to_string()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.go_to(page, None, cx);
                        window.focus(&this.focus, cx);
                    }))
                    .into_any_element(),
            );
        }
        // The new ones may not be drawn yet.
        self.schedule(cx);
        out
    }

    fn entries(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let rows = self.outline_rows();
        let here = self.outline_place(self.current_page());
        let Some(open) = &self.open else {
            return Vec::new();
        };
        let outline = &open.file.outline;
        let shown = rows.get(range).unwrap_or_default();
        let row = |&i: &usize| {
            let entry = &outline[i];
            let parent = outline
                .get(i + 1)
                .is_some_and(|next| next.level > entry.level);
            let arrow = if open.folded.contains(&i) {
                "chevron-right"
            } else {
                "chevron-down"
            };
            let title: SharedString = entry.title.clone().into();
            let target = entry.target.clone();
            div()
                .id(("pdf-entry", i))
                .h(px(ENTRY_ROW))
                .w_full()
                .pl(px(6.0 + 12.0 * entry.level.min(8) as f32))
                .pr_2()
                .flex()
                .items_center()
                .gap_1()
                .cursor_pointer()
                .hover(|d| d.bg(rgb(theme::HOVER)))
                .when(here == Some(i), |d| d.bg(rgb(theme::SELECTED)))
                .child(
                    div()
                        .id(("pdf-fold", i))
                        .size(px(16.0))
                        .flex_none()
                        .when(parent, |d| {
                            d.child(icon(arrow, 14.0, theme::MUTED))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(open) = &mut this.open
                                        && !open.folded.remove(&i)
                                    {
                                        open.folded.insert(i);
                                    }
                                    cx.stop_propagation();
                                    cx.notify();
                                }))
                        }),
                )
                .child(div().min_w_0().truncate().child(title))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(target) = target.clone() {
                        this.follow(&target, cx);
                    }
                    window.focus(&this.focus, cx);
                }))
                .into_any_element()
        };
        shown.iter().map(row).collect()
    }

    /// Keeps the page shown in view in the side panel.
    fn follow_page(&mut self, side: PdfSide) {
        let page = self.current_page();
        if self.side_page == page {
            return;
        }
        self.side_page = page;
        let row = match side {
            PdfSide::Pages => Some(page),
            PdfSide::Outline => self
                .outline_place(page)
                .and_then(|i| self.outline_rows().iter().rposition(|row| *row <= i)),
        };
        if let Some(row) = row {
            self.side_scroll.scroll_to_item(row, ScrollStrategy::Center);
        }
    }

    fn side_panel(&mut self, side: PdfSide, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        self.follow_page(side);
        let list = match side {
            PdfSide::Pages => {
                let count = self.open.as_ref().map_or(0, |open| open.column.len());
                uniform_list(
                    "pdf-thumbs",
                    count,
                    cx.processor(|this, range, _, cx| this.thumbs(range, cx)),
                )
            }
            PdfSide::Outline => {
                let count = self.outline_rows().len();
                uniform_list(
                    "pdf-outline",
                    count,
                    cx.processor(|this, range, _, cx| this.entries(range, cx)),
                )
            }
        };
        div()
            .w(px(SIDE_WIDTH))
            .flex_none()
            .h_full()
            .border_r_1()
            .border_color(rgb(theme::BORDER))
            .bg(rgb(theme::PANEL))
            .text_color(rgb(theme::TEXT))
            .text_sm()
            .child(list.track_scroll(&self.side_scroll).size_full())
    }

    fn screen(&self) -> f64 {
        f64::from(self.area.size.height.as_f32()) * 0.9
    }

    fn sideways(&mut self, by: f32, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.open {
            open.x += by;
            open.clamp(&self.area);
            cx.notify();
        }
    }
}

impl Render for PdfView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let side = self.side.filter(|_| self.open.is_some());
        if side != Some(PdfSide::Pages)
            && let Some(open) = &mut self.open
        {
            open.listed = 0..0;
        }
        let panel = side.map(|side| self.side_panel(side, cx));
        let link = self.link_text();
        let notice = self.notice();
        let tag = |text: SharedString| {
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .max_w(px(720.0))
                .px_2()
                .py_1()
                .rounded_tr_md()
                .bg(rgb(theme::PANEL))
                .border_1()
                .border_color(rgb(theme::BORDER))
                .text_color(rgb(theme::TEXT))
                .text_sm()
                .truncate()
                .child(text)
        };
        let pages = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .on_scroll(cx.listener(Self::wheel))
            .child(Pages { view: cx.entity() })
            .when_some(notice, |d, text| d.child(tag(text.into())))
            .when_some(link, |d, text| d.child(tag(text.into())));
        div()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .on_action(cx.listener(|this, _: &LineUp, _, cx| this.scroll_by(-KEY_LINE, true, cx)))
            .on_action(cx.listener(|this, _: &LineDown, _, cx| this.scroll_by(KEY_LINE, true, cx)))
            .on_action(cx.listener(|this, _: &GoLeft, _, cx| this.sideways(-KEY_LINE as f32, cx)))
            .on_action(cx.listener(|this, _: &GoRight, _, cx| this.sideways(KEY_LINE as f32, cx)))
            .on_action(
                cx.listener(|this, _: &ScreenUp, _, cx| this.scroll_by(-this.screen(), true, cx)),
            )
            .on_action(
                cx.listener(|this, _: &ScreenDown, _, cx| this.scroll_by(this.screen(), true, cx)),
            )
            .on_action(cx.listener(|this, _: &FirstPage, _, cx| this.go_to(0, None, cx)))
            .on_action(cx.listener(|this, _: &LastPage, _, cx| {
                this.go_to(usize::MAX, None, cx);
                // Its end, which may be below its top.
                this.scroll_by(f64::MAX, false, cx);
            }))
            .on_action(cx.listener(|this, _: &PageBefore, _, cx| this.turn(false, cx)))
            .on_action(cx.listener(|this, _: &PageAfter, _, cx| this.turn(true, cx)))
            .on_action(
                cx.listener(|this, _: &Larger, _, cx| this.command(PdfCommand::ZoomStep(true), cx)),
            )
            .on_action(
                cx.listener(|this, _: &Smaller, _, cx| {
                    this.command(PdfCommand::ZoomStep(false), cx)
                }),
            )
            .on_action(cx.listener(|this, _: &ActualSize, _, cx| this.zoom_to(1.0, cx)))
            .on_action(cx.listener(|this, _: &WholePage, _, cx| {
                this.command(PdfCommand::Fit(PdfFit::Page), cx)
            }))
            .on_action(cx.listener(|this, _: &PageWidth, _, cx| {
                this.command(PdfCommand::Fit(PdfFit::Width), cx)
            }))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_all(cx)))
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy(cx)))
            .on_action(cx.listener(|this, _: &Unselect, _, cx| {
                if let Some(open) = &mut this.open {
                    open.select = None;
                }
                cx.notify();
            }))
            .on_action(cx.listener(|_, _: &Find, _, cx| cx.emit(PdfEvent::Find)))
            .on_action(
                cx.listener(|this, _: &FindNext, _, cx| {
                    this.command(PdfCommand::FindNext(true), cx)
                }),
            )
            .on_action(cx.listener(|this, _: &FindBefore, _, cx| {
                this.command(PdfCommand::FindNext(false), cx)
            }))
            .on_action(cx.listener(|this, _: &Back, _, cx| this.step_back(true, cx)))
            .on_action(cx.listener(|this, _: &Forward, _, cx| this.step_back(false, cx)))
            .children(panel)
            .child(pages)
    }
}
