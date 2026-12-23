//! Links, symbols, sparklines and protection, as the ribbon asks for them.

use ed_grid::{ReviewAsk, SheetView};
use ed_model::sheet::{SparkGroup, SparkKind};
use ed_ui::actions::{
    ProtectCommand, SheetMore, SheetMoreCommand, SheetReview, SheetSpark, SparkCommand, SparkLook,
    SparkPart,
};
use ed_ui::colors::Paint;
use gpui::{App, Context, EntityId};

use super::SheetPane;

fn kind(look: SparkLook) -> SparkKind {
    match look {
        SparkLook::Line => SparkKind::Line,
        SparkLook::Column => SparkKind::Column,
        SparkLook::WinLoss => SparkKind::WinLoss,
    }
}

fn color(g: &mut SparkGroup, part: SparkPart) -> &mut u32 {
    let c = &mut g.colors;
    match part {
        SparkPart::High => &mut c.high,
        SparkPart::Low => &mut c.low,
        SparkPart::Negative => &mut c.negative,
        SparkPart::First => &mut c.first,
        SparkPart::Last => &mut c.last,
        SparkPart::Points => &mut c.markers,
        SparkPart::Series => &mut c.series,
        SparkPart::Axis => &mut c.axis,
    }
}

fn mark(g: &mut SparkGroup, part: SparkPart) -> Option<&mut bool> {
    let m = &mut g.marks;
    Some(match part {
        SparkPart::High => &mut m.high,
        SparkPart::Low => &mut m.low,
        SparkPart::Negative => &mut m.negative,
        SparkPart::First => &mut m.first,
        SparkPart::Last => &mut m.last,
        SparkPart::Points => &mut m.all,
        SparkPart::Series | SparkPart::Axis => return None,
    })
}

fn spark(g: &SparkGroup) -> SheetSpark {
    // Without its sparklines, of which there can be many.
    let mut g = SparkGroup {
        kind: g.kind,
        colors: g.colors,
        marks: g.marks,
        weight: g.weight,
        ..SparkGroup::new(g.kind, Vec::new())
    };
    SheetSpark {
        look: match g.kind {
            SparkKind::Line => SparkLook::Line,
            SparkKind::Column => SparkLook::Column,
            SparkKind::WinLoss => SparkLook::WinLoss,
        },
        marks: SparkPart::MARKS.map(|p| mark(&mut g, p).is_some_and(|m| *m)),
        colors: SparkPart::ALL.map(|p| *color(&mut g, p)),
        weight: (g.weight * 8.0).round().clamp(0.0, 65_535.0) as u16,
    }
}

pub(super) fn state(sheet: &SheetView, id: EntityId, cx: &App) -> SheetMore {
    let book = sheet.book();
    let index = sheet.sheet_index();
    let style = book.cell_style(index, sheet.selection().active);
    SheetMore {
        link: sheet.link().is_some(),
        comment: sheet.has_talk(),
        sheet_protected: book.is_protected(index),
        book_protected: book.workbook().protection.structure,
        spelling: super::spelling::is_open(id, cx),
        accessibility: super::access::is_open(id, cx),
        comments: super::talks::is_open(id, cx),
        all_notes: sheet.shows_all_notes(),
        locked: !style.unlocked,
        formula_hidden: style.formula_hidden,
        spark: sheet.spark_group().map(spark),
        theme: book.object_theme().colors,
    }
}

pub(super) fn run(pane: &mut SheetPane, command: SheetMoreCommand, cx: &mut Context<SheetPane>) {
    use SheetMoreCommand as C;
    pane.sheet.update(cx, |s, cx| match command {
        C::Link => s.ask_link(cx),
        C::RemoveLink => s.remove_link(cx),
        C::Symbol(text) => s.insert_text(&text, cx),
        C::Spark(command) => run_spark(s, command, cx),
        C::WriteComment => s.write_comment(cx),
        C::DeleteComments => s.delete_comments(cx),
        C::NextComment { back } => s.next_comment(back, cx),
        C::Review(what) => match what {
            SheetReview::Spelling => s.ask_review(ReviewAsk::Spelling, cx),
            SheetReview::Thesaurus => s.ask_review(ReviewAsk::Thesaurus, cx),
            SheetReview::Statistics => s.ask_review(ReviewAsk::Statistics, cx),
            SheetReview::Accessibility => s.ask_review(ReviewAsk::Accessibility, cx),
            SheetReview::Comments => s.ask_review(ReviewAsk::Comments, cx),
            SheetReview::AllNotes => s.toggle_all_notes(cx),
        },
        C::Protect(command) => match command {
            ProtectCommand::Sheet => s.toggle_sheet_protection(cx),
            ProtectCommand::Book => s.toggle_book_protection(cx),
            ProtectCommand::EditRanges => s.ask_edit_ranges(cx),
            ProtectCommand::LockCells => s.toggle_locked(cx),
            ProtectCommand::HideFormulas => s.toggle_formula_hidden(cx),
        },
    });
}

fn run_spark(s: &mut SheetView, command: SparkCommand, cx: &mut Context<SheetView>) {
    use SparkCommand as C;
    match command {
        C::Insert(look) => s.insert_sparks(kind(look), cx),
        C::Data => s.edit_spark_data(cx),
        C::Axis => s.edit_spark_axis(cx),
        C::Look(look) => s.change_sparks("Sparkline type", cx, |g| g.kind = kind(look)),
        C::Mark(part, on) => s.change_sparks("Sparkline points", cx, |g| {
            if let Some(m) = mark(g, part) {
                *m = on;
            }
        }),
        C::Color(part, paint) => {
            let theme = s.book().object_theme().colors;
            let Some(to) = Paint::rgb(paint, &theme) else {
                return;
            };
            s.change_sparks("Sparkline color", cx, |g| *color(g, part) = to);
        }
        C::Weight(eighths) => s.change_sparks("Sparkline weight", cx, |g| {
            g.weight = f64::from(eighths) / 8.0;
        }),
        C::Group(on) => s.group_sparks(on, cx),
        C::Clear { groups } => s.clear_sparks(groups, cx),
    }
}
