//! Links of cells and objects: following, writing and removing them.

use ed_model::sheet::{CellLink, CellRange, CellRef, CellValue, SheetPart, Style};
use ed_model::sheet_ops::SheetOp;
use ed_model::slides::LinkTarget;
use ed_slides::safe_url;
use gpui::{Context, SharedString};

use crate::book::{Book, BookError};
use crate::form::{Control, Dialog, Row, choice, chosen, text};
use crate::nav::Rect;
use crate::view::{SheetView, short_message};

/// The color of a link in Excel's own theme.
const LINK_COLOR: u32 = 0x05_63_C1;

/// The address in a text that is nothing but one: what turns into a link as
/// soon as it is typed.
pub(crate) fn address_in(text: &str) -> Option<String> {
    let t = text.trim();
    let end = |c: char| c.is_whitespace() || c.is_control() || matches!(c, '"' | '<' | '>');
    if t.is_empty() || t.len() > 2_000 || t.chars().any(end) {
        return None;
    }
    let start = |s: &str| t.get(..s.len()).is_some_and(|b| b.eq_ignore_ascii_case(s));
    if start("https://") || start("http://") || start("mailto:") {
        return safe_url(t).then(|| t.to_owned());
    }
    if start("www.") && t.len() > 4 && t[4..].contains('.') {
        return Some(format!("https://{t}"));
    }
    let (who, host) = t.split_once('@')?;
    let known = |s: &str, more: &str| {
        !s.is_empty()
            && !s.starts_with('.')
            && !s.ends_with('.')
            && s.chars().all(|c| c.is_alphanumeric() || more.contains(c))
    };
    let mail = known(who, "._%+-") && known(host, ".-") && host.contains('.');
    mail.then(|| format!("mailto:{t}"))
}

/// What the user typed as an address, completed.
fn address(typed: &str) -> Result<String, String> {
    let t = typed.trim();
    if t.is_empty() {
        return Err("Type or paste the address.".into());
    }
    if let Some(known) = address_in(t) {
        return Ok(known);
    }
    if t.starts_with('#') || t.contains("://") || t.contains('\\') || t.contains('/') {
        return Ok(t.to_owned());
    }
    // `example.com`, but `sales.xlsx` is a file beside this one.
    let end = t.rsplit_once('.').map_or("", |(_, end)| end).to_lowercase();
    let files = [
        "xls", "xlsx", "xlsm", "csv", "doc", "docx", "ppt", "pptx", "pdf", "txt", "png", "jpg",
    ];
    Ok(match end.is_empty() || files.contains(&end.as_str()) {
        true => t.to_owned(),
        false => format!("https://{t}"),
    })
}

/// Pressing longer than this selects a cell instead of opening its link.
const HOLD: std::time::Duration = std::time::Duration::from_millis(600);

/// Looks like a link, or no longer.
fn dress(s: &mut Style, link: bool) {
    match link {
        true => (s.underline, s.font_color) = (true, Some(LINK_COLOR)),
        false if s.underline && s.font_color == Some(LINK_COLOR) => {
            (s.underline, s.font_color) = (false, None);
        }
        false => {}
    }
}

fn common(a: Rect, b: Rect) -> Option<Rect> {
    a.intersects(&b).then(|| Rect {
        top: a.top.max(b.top),
        left: a.left.max(b.left),
        bottom: a.bottom.min(b.bottom),
        right: a.right.min(b.right),
    })
}

impl Book {
    pub fn link_at(&self, sheet: usize, at: CellRef) -> Option<&CellLink> {
        // The newest one wins.
        let mut links = self.sheet(sheet)?.links.iter().rev();
        links.find(|l| l.range.contains(at))
    }

    pub(crate) fn links_without(&self, sheet: usize, ranges: &[Rect]) -> Vec<CellLink> {
        let mut list = Vec::new();
        for l in self.sheet(sheet).map_or(&[][..], |s| &s.links) {
            let mut left = vec![Rect::from(l.range)];
            for r in ranges {
                crate::ranges::cut(&mut left, *r);
            }
            list.extend(left.into_iter().map(|r| CellLink {
                range: r.into(),
                ..l.clone()
            }));
        }
        list
    }

    /// Links cells to `target`; `text` goes into the first one if given.
    pub fn set_link(
        &mut self,
        sheet: usize,
        ranges: &[Rect],
        target: &str,
        tip: &str,
        text: Option<&str>,
    ) -> Result<(), BookError> {
        let mut list = self.links_without(sheet, ranges);
        list.extend(ranges.iter().map(|r| CellLink {
            range: CellRange::from(*r),
            target: target.to_owned(),
            tip: tip.to_owned(),
        }));
        if !list.iter().all(CellLink::is_valid) {
            return Err(BookError::Refused("This address is too long or not one."));
        }
        self.as_one("Link", |book| {
            if let (Some(text), Some(r)) = (text, ranges.first()) {
                let cell = ed_model::sheet::Cell {
                    value: CellValue::Text(text.to_owned()),
                    formula: None,
                    style: book
                        .sheet(sheet)
                        .map_or_else(Default::default, |s| s.style_at(r.top_left())),
                    spill: None,
                };
                let at = r.top_left();
                book.apply("Link", &[SheetOp::set_cell(sheet, at, cell)])?;
            }
            book.set_part("Link", sheet, SheetPart::Links(list))?;
            book.format_ranges(sheet, ranges, "Link", |s| dress(s, true))
        })
    }

    pub fn remove_links(&mut self, sheet: usize, ranges: &[Rect]) -> Result<(), BookError> {
        let list = self.links_without(sheet, ranges);
        let old = self.sheet(sheet).map_or(&[][..], |s| &s.links);
        if list == old {
            return Ok(());
        }
        // Only what was a link loses its looks.
        let mut dressed: Vec<Rect> = Vec::new();
        for l in old {
            for r in ranges {
                dressed.extend(common(l.range.into(), *r));
            }
        }
        self.as_one("Remove link", |book| {
            book.set_part("Remove link", sheet, SheetPart::Links(list))?;
            for r in dressed {
                book.format_ranges(sheet, &[r], "Remove link", |s| dress(s, false))?;
            }
            Ok(())
        })
    }
}

const WEB: usize = 0;
const PLACE: usize = 1;
const MAIL: usize = 2;

/// The controls of the dialog, in order.
mod at {
    pub const KIND: usize = 0;
    pub const TEXT: usize = 1;
    pub const ADDRESS: usize = 2;
    pub const SHEET: usize = 3;
    pub const CELL: usize = 4;
    pub const MAIL: usize = 5;
    pub const SUBJECT: usize = 6;
    pub const TIP: usize = 7;
}

struct EditLink {
    /// The cells; none for the selected objects.
    cells: Option<Vec<Rect>>,
    /// What the cell shows, if other text can take its place.
    text: Option<String>,
    is_new: bool,
    /// Names of the workbook that lead to cells, after the sheets.
    names: Vec<String>,
}

impl Dialog for EditLink {
    fn title(&self) -> SharedString {
        match self.is_new {
            true => "Insert link",
            false => "Edit link",
        }
        .into()
    }

    /// The address, not the text before it.
    fn first(&self) -> usize {
        usize::from(self.text.is_some())
    }

    fn rows(&self, controls: &[Control]) -> Vec<Row> {
        let mut rows = vec![Row::new("Link to", [at::KIND])];
        if self.text.is_some() {
            rows.push(Row::new("Text to show", [at::TEXT]));
        }
        match chosen(controls, at::KIND) {
            WEB => rows.push(Row::new("Address", [at::ADDRESS])),
            MAIL => {
                rows.push(Row::new("E-mail address", [at::MAIL]));
                rows.push(Row::new("Subject", [at::SUBJECT]));
            }
            _ => {
                rows.push(Row::new("Sheet or name", [at::SHEET]));
                let options = match controls.get(at::SHEET) {
                    Some(Control::Choice { options, .. }) => options.len(),
                    _ => 0,
                };
                if chosen(controls, at::SHEET) < options - self.names.len().min(options) {
                    rows.push(Row::new("Cell", [at::CELL]));
                }
            }
        }
        if self.cells.is_some() {
            rows.push(Row::new("Tip", [at::TIP]));
        }
        rows
    }

    fn extras(&self) -> Vec<(&'static str, usize)> {
        match self.is_new {
            true => Vec::new(),
            false => vec![("Remove link", 0)],
        }
    }

    fn press(
        &mut self,
        view: &mut SheetView,
        _: &mut Vec<Control>,
        _: usize,
        cx: &mut Context<SheetView>,
    ) -> bool {
        view.remove_link(cx);
        true
    }

    fn apply(
        &self,
        view: &mut SheetView,
        controls: &[Control],
        cx: &mut Context<SheetView>,
    ) -> Result<(), String> {
        let read = |i| text(controls, i, cx);
        let target = match chosen(controls, at::KIND) {
            WEB => address(&read(at::ADDRESS))?,
            MAIL => {
                let who = read(at::MAIL);
                let who = who.trim().trim_start_matches("mailto:");
                let link = address_in(who).filter(|a| a.starts_with("mailto:"));
                let link = link.ok_or("Type an e-mail address, such as name@example.com.")?;
                let subject = read(at::SUBJECT);
                match subject.trim() {
                    "" => link,
                    s => format!("{link}?subject={}", escaped(s)),
                }
            }
            _ => {
                let which = chosen(controls, at::SHEET);
                let sheets: Vec<usize> = view.linkable_sheets();
                match sheets.get(which) {
                    None => {
                        let name = self.names.get(which - sheets.len());
                        format!("#{}", name.ok_or("Choose a sheet or a name.")?)
                    }
                    Some(&sheet) => {
                        let cell = read(at::CELL);
                        let cell = match cell.trim() {
                            "" => "A1",
                            c => c,
                        };
                        let place = view.book().cells_named(sheet, cell);
                        let (_, r) = place.ok_or("Type a cell, such as B2.")?;
                        let sheet = view.book().sheet(sheet).map(|s| s.name.clone());
                        let sheet = sheet.unwrap_or_default().replace('\'', "''");
                        format!("#'{sheet}'!{}", r.name())
                    }
                }
            }
        };
        let Some(ranges) = &self.cells else {
            let link = Some(LinkTarget::Url(target));
            view.change_objects("Link", cx, |stage| stage.set_link(link));
            return Ok(());
        };
        let tip = read(at::TIP);
        let shown = self.text.as_ref().and_then(|old| {
            let new = read(at::TEXT);
            let new = match new.trim() {
                "" => target
                    .trim_start_matches(['#'])
                    .trim_start_matches("mailto:"),
                t => t,
            };
            (new != old).then(|| new.to_owned())
        });
        let sheet = view.sheet_index();
        let done = view.update_book(cx, |book| {
            book.set_link(sheet, ranges, &target, tip.trim(), shown.as_deref())
        });
        done.map_err(|e| short_message(&e))
    }
}

/// A text as part of an address.
fn escaped(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out += &format!("%{b:02X}"),
        }
    }
    out
}

/// The text of a part of an address; `None` if it is not UTF-8.
fn unescaped(s: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut bytes = s.bytes();
    while let Some(b) = bytes.next() {
        let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
        out.push(match b {
            b'%' => hex(bytes.next()?)? << 4 | hex(bytes.next()?)?,
            b => b,
        });
    }
    String::from_utf8(out).ok()
}

impl SheetView {
    fn linkable_sheets(&self) -> Vec<usize> {
        let sheets = self.book().workbook().sheets.iter().enumerate();
        let shown = sheets.filter(|(_, s)| s.tab.is_shown());
        shown.map(|(i, _)| i).collect()
    }

    /// The address of the active cell or the selected object.
    pub fn link(&self) -> Option<String> {
        if self.has_drawing() {
            return self.object_link();
        }
        let link = self
            .book()
            .link_at(self.sheet_index(), self.selection().active);
        Some(link?.target.clone())
    }

    /// Asks where the selected cells or objects lead.
    pub fn ask_link(&mut self, cx: &mut Context<Self>) {
        if !self.finish_edit(cx) {
            return;
        }
        let on_object = self.has_drawing();
        let sheet = self.sheet_index();
        let at = self.selection().active;
        let old = self.link();
        let link = self.book().link_at(sheet, at).filter(|_| !on_object);
        let tip = link.map(|l| l.tip.clone()).unwrap_or_default();
        // The whole link changes, not one of its cells.
        let cells = match link {
            Some(l) if self.is_single() => vec![Rect::from(l.range)],
            _ => self.rects(),
        };
        let shown = match self.book().cell(sheet, at) {
            _ if on_object || cells.len() > 1 => None,
            None => Some(String::new()),
            Some(c) if c.formula.is_some() => None,
            Some(c) => match &c.value {
                CellValue::Text(t) => Some(t.clone()),
                CellValue::Empty => Some(String::new()),
                _ => None,
            },
        };
        let sheets = self.linkable_sheets();
        let mut options: Vec<&str> = sheets
            .iter()
            .filter_map(|i| Some(self.book().sheet(*i)?.name.as_str()))
            .collect();
        let known = self.book().workbook().names.iter();
        let known = known.filter(|n| {
            !n.hidden && n.sheet.is_none() && self.book().cells_named(sheet, &n.name).is_some()
        });
        let names: Vec<String> = known.map(|n| n.name.clone()).collect();
        options.extend(names.iter().map(String::as_str));

        let target = old.clone().unwrap_or_default();
        let place = target.strip_prefix('#');
        let mail = target.strip_prefix("mailto:");
        let (mut which, mut cell) = (0, "A1".to_owned());
        if let Some(place) = place {
            let named = names.iter().position(|n| n == place);
            match (named, self.book().cells_named(sheet, place)) {
                (Some(i), _) => which = sheets.len() + i,
                (None, Some((to, r))) => {
                    which = sheets.iter().position(|s| *s == to).unwrap_or(0);
                    cell = r.name();
                }
                _ => {}
            }
        } else if let Some(here) = sheets.iter().position(|s| *s == sheet) {
            which = here;
        }
        let kind = match (place, mail) {
            (Some(_), _) => PLACE,
            (_, Some(_)) => MAIL,
            _ => WEB,
        };
        let (who, subject) = mail
            .unwrap_or("")
            .split_once('?')
            .unwrap_or((mail.unwrap_or(""), ""));
        let subject = subject.strip_prefix("subject=").and_then(unescaped);
        // An address that waits on the clipboard is most likely the one.
        let web = match (&old, kind) {
            (Some(t), WEB) => t.clone(),
            (None, _) => cx
                .read_from_clipboard()
                .and_then(|c| address_in(&c.text()?))
                .filter(|a| !a.starts_with("mailto:"))
                .unwrap_or_default(),
            _ => String::new(),
        };
        let kinds = [
            "Web page or file",
            "Place in this workbook",
            "E-mail address",
        ];
        let controls = vec![
            choice(&kinds, kind),
            self.new_field(shown.as_deref().unwrap_or(""), "The address itself", cx),
            self.new_field(&web, "https://example.com", cx),
            choice(&options, which),
            self.new_field(&cell, "A1", cx),
            self.new_field(who, "name@example.com", cx),
            self.new_field(&subject.unwrap_or_default(), "Not needed", cx),
            self.new_field(&tip, "Shown when the mouse rests on the link", cx),
        ];
        let dialog = EditLink {
            cells: (!on_object).then_some(cells),
            text: shown,
            is_new: old.is_none(),
            names,
        };
        self.open_form(dialog, controls, cx);
    }

    /// Takes the links off the selected cells or objects.
    pub fn remove_link(&mut self, cx: &mut Context<Self>) {
        if self.has_drawing() {
            return self.change_objects("Remove link", cx, |stage| stage.set_link(None));
        }
        let ranges = self.rects();
        self.formatting(cx, |book, sheet, _| book.remove_links(sheet, &ranges));
    }

    /// Goes where the link of the active cell or selected object leads.
    pub fn open_link(&mut self, cx: &mut Context<Self>) {
        let Some(target) = self.link() else {
            return;
        };
        let Some(place) = target.strip_prefix('#') else {
            if safe_url(&target) {
                return cx.open_url(&target);
            }
            // A program or file a stranger's workbook names is not started.
            return self.warn(format!("Open this file yourself: {target}"), cx);
        };
        let place = place.to_owned();
        let Some((sheet, r)) = self.book().cells_named(self.sheet_index(), &place) else {
            return self.warn(format!("{place} is not there any more."), cx);
        };
        if sheet != self.sheet_index() {
            self.set_sheet(sheet, cx);
        }
        self.select(r, cx);
    }

    /// The card beside a cell with a link.
    pub(crate) fn link_card(&self, at: CellRef) -> Option<(String, String)> {
        let link = self.book().link_at(self.sheet_index(), at)?;
        let title = match link.tip.is_empty() {
            true => link.target.trim_start_matches('#').to_owned(),
            false => link.tip.clone(),
        };
        let mut short: String = title.chars().take(200).collect();
        if short.len() < title.len() {
            short.push('…');
        }
        let how = "Click to open it. Hold the button down to select the cell.";
        Some((short, how.to_owned()))
    }

    /// Makes a link of the address that was just typed into a cell, as an
    /// undo step of its own.
    pub(crate) fn link_typed(&mut self, at: CellRef) {
        let sheet = self.sheet_index();
        let typed = match self.book().cell(sheet, at) {
            Some(c) if c.formula.is_none() => match &c.value {
                CellValue::Text(t) => address_in(t),
                _ => None,
            },
            _ => None,
        };
        let Some(target) = typed else { return };
        if self
            .book()
            .link_at(sheet, at)
            .is_none_or(|l| l.target != target)
        {
            // On a protected sheet it stays text.
            let cells = [Rect::cell(at)];
            let _ = self.book.set_link(sheet, &cells, &target, "", None);
        }
    }

    fn object_link(&self) -> Option<String> {
        let first = *self.chosen().first()?;
        match &self.known_now(first)?.shape.link.as_ref()?.target {
            LinkTarget::Url(u) | LinkTarget::File(u) => Some(u.clone()),
            _ => None,
        }
    }

    /// A click on a cell with a link opens it; holding the button down, or
    /// Ctrl, only selects the cell.
    pub(crate) fn click_link(&mut self, ctrl: bool, cx: &mut Context<Self>) {
        let Some((at, when)) = self.pressed.take() else {
            return;
        };
        let still = self.selection().active == at && self.others().is_empty();
        let quick = when.elapsed() < HOLD;
        let single = self.is_single() && !self.is_painting();
        if still && quick && single && !ctrl && self.link().is_some() {
            self.open_link(cx);
        }
    }

    fn type_here(&mut self, text: &str, cx: &mut Context<Self>) {
        match &mut self.edit {
            Some(e) => {
                e.line.insert(text);
                e.point = None;
                self.done(cx);
            }
            None => self.typed(cx, |stage| stage.replace_utf16(None, text)),
        }
    }

    /// Puts a letter or sign where the caret is, or into the active cell.
    pub fn insert_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.is_editing() {
            return self.type_here(text, cx);
        }
        self.start_editing(None, cx);
        if self.is_editing() {
            self.type_here(text, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_addresses_become_links() {
        let of = |t: &str| address_in(t);
        assert_eq!(
            of("https://example.com/a?b=1").as_deref(),
            Some("https://example.com/a?b=1")
        );
        assert_eq!(
            of("www.example.com").as_deref(),
            Some("https://www.example.com")
        );
        assert_eq!(
            of(" name@example.com ").as_deref(),
            Some("mailto:name@example.com")
        );
        for t in [
            "",
            "hello",
            "a.b",
            "@home",
            "me@home",
            "http://",
            "see https://example.com now",
            "www.",
            "नमस्ते",
            "1.5",
            "javascript:alert(1)",
            "a@b@c.d",
        ] {
            assert_eq!(of(t), None, "{t}");
        }
    }

    #[test]
    fn typed_addresses_are_completed() {
        assert_eq!(address("example.com").unwrap(), "https://example.com");
        assert_eq!(address("sales.xlsx").unwrap(), "sales.xlsx");
        assert_eq!(address("C:\\files\\a.pdf").unwrap(), "C:\\files\\a.pdf");
        assert!(address("  ").is_err());
    }

    #[test]
    fn subjects_survive_the_address() {
        let s = "नमस्ते & 50%";
        assert_eq!(unescaped(&escaped(s)).as_deref(), Some(s));
        assert_eq!(unescaped("%zz"), None);
        assert_eq!(unescaped("%f"), None);
    }
}
