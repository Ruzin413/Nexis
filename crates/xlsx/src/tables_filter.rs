//! Lists filtered in place by conditions in other cells. The file has the
//! hidden rows, a mark on the sheet and a hidden name for the list; only with
//! the mark does the name say something, as Excel leaves old names behind.

use ed_model::sheet::{DefinedName, Sheet};

use crate::workbook::{FILTER_NAME, FileName};
use crate::{Error, xml};

/// Where the opening tag `local` is, looking no further than the cells.
fn find_tag(text: &str, local: &str) -> Option<std::ops::Range<usize>> {
    let head = &text[..text.find("sheetData").unwrap_or(text.len())];
    let bytes = head.as_bytes();
    let mut from = 0;
    while let Some(at) = head[from..].find(local).map(|i| i + from) {
        from = at + local.len();
        let start = head[..at].rfind('<')?;
        let prefix = &head[start + 1..at];
        let alone = bytes
            .get(from)
            .is_some_and(|b| matches!(b, b' ' | b'/' | b'>' | b'\t' | b'\r' | b'\n'));
        if !alone || !(prefix.is_empty() || prefix.ends_with(':') && !prefix.contains(' ')) {
            continue;
        }
        let mut quote = None;
        for (i, b) in bytes.iter().enumerate().skip(from) {
            match (quote, b) {
                (Some(q), b) if q == b => quote = None,
                (None, b'"' | b'\'') => quote = Some(b),
                (None, b'>') => return Some(start..i + 1),
                _ => {}
            }
        }
        return None;
    }
    None
}

/// Whether some rows are left out.
fn is_on(text: &str, part: &str) -> Result<bool, Error> {
    let Some(tag) = find_tag(text, "sheetPr") else {
        return Ok(false);
    };
    let attrs = xml::tag_attrs(&text[tag], part)?;
    Ok(matches!(xml::get(&attrs, "filterMode"), Some("1" | "true")))
}

/// The name of the list on the sheet, if it is filtered in place now.
pub(crate) fn name_of(
    text: &str,
    part: &str,
    index: usize,
    sheet: &Sheet,
    names: &[FileName],
) -> Result<Option<DefinedName>, Error> {
    // A filter with buttons has the same mark and name.
    let leaves_out = |t: &ed_model::sheet::Table| {
        let filter = t.filter.as_ref();
        filter.is_some_and(|f| !f.columns.is_empty())
    };
    let buttons = sheet.filter.is_some() || sheet.tables.iter().any(leaves_out);
    if buttons || !is_on(text, part)? {
        return Ok(None);
    }
    let mut names = names.iter().map(|n| &n.name);
    Ok(names
        .find(|n| n.sheet == Some(index) && n.name == FILTER_NAME)
        .cloned())
}

/// The text of a sheet with the mark set or taken away; `None` if it says
/// so already.
pub(crate) fn mark(text: &str, part: &str, on: bool) -> Result<Option<String>, Error> {
    if is_on(text, part)? == on {
        return Ok(None);
    }
    if let Some(tag) = find_tag(text, "sheetPr") {
        let new = xml::set_attrs(
            &text[tag.clone()],
            &[("filterMode", on.then_some("1"))],
            part,
        )?;
        return Ok(Some(xml::splice(text, vec![(tag, new)])));
    }
    let root = find_tag(text, "worksheet").ok_or(Error::Missing("worksheet"))?;
    let prefix = text[root.start + 1..root.end]
        .split_once("worksheet")
        .map_or("", |(p, _)| p);
    let new = format!("<{prefix}sheetPr filterMode=\"1\"/>");
    Ok(Some(xml::splice(text, vec![(root.end..root.end, new)])))
}

pub(crate) fn is_marked(names: &[DefinedName], sheet: usize) -> bool {
    let mut names = names.iter();
    names.any(|n| n.sheet == Some(sheet) && n.name == FILTER_NAME)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_is_set_and_taken_away() {
        let set = |text: &str, on| mark(text, "s", on).unwrap();
        let bare = "<worksheet xmlns=\"a>b\"><sheetData/></worksheet>";
        let marked = "<worksheet xmlns=\"a>b\"><sheetPr filterMode=\"1\"/><sheetData/></worksheet>";
        assert_eq!(set(bare, true).as_deref(), Some(marked));
        assert_eq!(set(marked, true), None);
        assert_eq!(set(bare, false), None);
        let off = "<worksheet xmlns=\"a>b\"><sheetPr/><sheetData/></worksheet>";
        assert_eq!(set(marked, false).as_deref(), Some(off));
        let own = "<x:worksheet><x:sheetPr codeName=\"sheetPr\"><x:tabColor/></x:sheetPr>";
        let new = set(own, true).unwrap();
        assert!(
            new.starts_with("<x:worksheet><x:sheetPr codeName=\"sheetPr\" filterMode=\"1\">"),
            "{new}"
        );
        let new = set("<x:worksheet><x:sheetData/>", true).unwrap();
        assert_eq!(
            new,
            "<x:worksheet><x:sheetPr filterMode=\"1\"/><x:sheetData/>"
        );
    }
}
