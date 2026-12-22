//! The protection of sheets and of the workbook, and their passwords.

use ed_model::doc::{HashKind, PasswordHash};
use ed_model::sheet::{BookProtection, EditRange, Password, Permission, SheetProtection};

use crate::Error;
use crate::parts::is_true;
use crate::rules::{ranges, sqref};
use crate::xml::{self, Node};

type Attrs = [(String, String)];

/// The attribute of each permission. It says what is locked, and some are
/// locked unless the file says otherwise.
fn attribute(what: Permission) -> (&'static str, bool) {
    match what {
        Permission::SelectLocked => ("selectLockedCells", false),
        Permission::SelectUnlocked => ("selectUnlockedCells", false),
        Permission::FormatCells => ("formatCells", true),
        Permission::FormatColumns => ("formatColumns", true),
        Permission::FormatRows => ("formatRows", true),
        Permission::InsertColumns => ("insertColumns", true),
        Permission::InsertRows => ("insertRows", true),
        Permission::InsertLinks => ("insertHyperlinks", true),
        Permission::DeleteColumns => ("deleteColumns", true),
        Permission::DeleteRows => ("deleteRows", true),
        Permission::Sort => ("sort", true),
        Permission::Filter => ("autoFilter", true),
        Permission::Pivots => ("pivotTables", true),
        Permission::Objects => ("objects", false),
        Permission::Scenarios => ("scenarios", false),
    }
}

/// The names of the attributes a password is kept in.
struct Names {
    old: &'static str,
    kind: &'static str,
    hash: &'static str,
    salt: &'static str,
    rounds: &'static str,
}

const SHEET: Names = Names {
    old: "password",
    kind: "algorithmName",
    hash: "hashValue",
    salt: "saltValue",
    rounds: "spinCount",
};
const BOOK: Names = Names {
    old: "workbookPassword",
    kind: "workbookAlgorithmName",
    hash: "workbookHashValue",
    salt: "workbookSaltValue",
    rounds: "workbookSpinCount",
};

const KINDS: [(HashKind, &str); 4] = [
    (HashKind::Sha1, "SHA-1"),
    (HashKind::Sha256, "SHA-256"),
    (HashKind::Sha384, "SHA-384"),
    (HashKind::Sha512, "SHA-512"),
];

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn to_base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let bits = (0..3).fold(0, |v, i| {
            v << 8 | u32::from(three.get(i).copied().unwrap_or(0))
        });
        for i in 0..4 {
            out.push(match i <= three.len() {
                true => LETTERS[(bits >> (18 - 6 * i) & 63) as usize] as char,
                false => '=',
            });
        }
    }
    out
}

fn from_base64(text: &str) -> Option<Vec<u8>> {
    let (mut out, mut bits, mut have) = (Vec::with_capacity(text.len() / 4 * 3), 0u32, 0);
    for c in text
        .bytes()
        .filter(|c| !c.is_ascii_whitespace() && *c != b'=')
    {
        let value = LETTERS.iter().position(|l| *l == c)?;
        bits = bits << 6 | value as u32;
        have += 6;
        if have >= 8 {
            have -= 8;
            out.push((bits >> have) as u8);
        }
    }
    Some(out)
}

fn password(attrs: &Attrs, names: &Names) -> Option<Password> {
    let get = |name| xml::get(attrs, name);
    if let Some(hash) = get(names.hash) {
        let kind = get(names.kind).unwrap_or_default();
        let bytes = |v: Option<&str>| v.and_then(from_base64);
        return Some(Password::Hash(PasswordHash {
            kind: KINDS.iter().find(|(_, n)| *n == kind).map(|(k, _)| *k),
            salt: bytes(get(names.salt)).unwrap_or_default(),
            hash: bytes(Some(hash)).unwrap_or_default(),
            rounds: get(names.rounds)
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(0),
        }));
    }
    let old = u16::from_str_radix(get(names.old)?.trim(), 16).ok()?;
    // Excel takes a zero for no password.
    (old != 0).then_some(Password::Old(old))
}

type Changes = Vec<(&'static str, Option<String>)>;

/// The attributes for a password that is not the one in the file.
fn password_changes(old: Option<&Password>, new: Option<&Password>, names: &Names) -> Changes {
    if old == new {
        return Vec::new();
    }
    let mut out: Changes = [names.old, names.kind, names.hash, names.salt, names.rounds]
        .map(|n| (n, None))
        .into();
    match new {
        Some(Password::Old(v)) => out[0].1 = Some(format!("{v:04X}")),
        Some(Password::Hash(h)) => {
            let name = KINDS.iter().find(|(k, _)| Some(*k) == h.kind);
            out[1].1 = Some(name.map_or("SHA-512", |(_, n)| n).to_owned());
            out[2].1 = Some(to_base64(&h.hash));
            out[3].1 = Some(to_base64(&h.salt));
            out[4].1 = Some(h.rounds.to_string());
        }
        None => {}
    }
    out
}

fn with(tag: &str, changes: &Changes, part: &str) -> Result<String, Error> {
    let changes: Vec<_> = changes.iter().map(|(k, v)| (*k, v.as_deref())).collect();
    let tag = xml::set_attrs(tag, &changes, part)?;
    let open = tag.trim_end_matches('>').trim_end_matches('/');
    Ok(format!("{open}/>"))
}

fn find<'a>(top: &'a [Node], name: &str) -> Option<&'a Node> {
    top.iter().find(|n| n.local == name)
}

pub(crate) fn read(text: &str, top: &[Node], part: &str) -> Result<SheetProtection, Error> {
    let mut out = SheetProtection::default();
    if let Some(node) = find(top, "sheetProtection") {
        let attrs = xml::tag_attrs(node.tag(text), part)?;
        out.on = is_true(xml::get(&attrs, "sheet"));
        out.password = password(&attrs, &SHEET);
        for what in Permission::ALL {
            let (name, locked) = attribute(what);
            let locked = xml::get(&attrs, name).map_or(locked, |v| is_true(Some(v)));
            out.permit(what, !locked);
        }
    }
    if let Some(node) = find(top, "protectedRanges") {
        for n in xml::children(text, node, part)? {
            let attrs = xml::tag_attrs(n.tag(text), part)?;
            let range = EditRange {
                name: xml::get(&attrs, "name").unwrap_or_default().to_owned(),
                ranges: ranges(xml::get(&attrs, "sqref").unwrap_or_default()),
                password: password(&attrs, &SHEET),
            };
            if !range.name.is_empty() && !range.ranges.is_empty() {
                out.edit_ranges.push(range);
            }
        }
    }
    Ok(out)
}

/// Replaces the elements that differ from `old`; `p` is the prefix of a new
/// element.
pub(crate) fn write(
    text: &str,
    top: &[Node],
    p: &str,
    old: &SheetProtection,
    new: &SheetProtection,
    part: &str,
    put: &mut dyn FnMut(&str, String),
) -> Result<(), Error> {
    let bare = SheetProtection::default();
    let own = |s: &SheetProtection| {
        let mut own = s.clone();
        own.edit_ranges.clear();
        own
    };
    if own(old) != own(new) {
        let mut element = String::new();
        if own(new) != bare {
            let mut set = password_changes(old.password.as_ref(), new.password.as_ref(), &SHEET);
            set.push(("sheet", new.on.then(|| "1".into())));
            for what in Permission::ALL {
                let (name, usual) = attribute(what);
                let locked = !new.permits(what);
                let value = if locked { "1" } else { "0" };
                set.push((name, (locked != usual).then(|| value.into())));
            }
            let start = format!("<{p}sheetProtection/>");
            let node = find(top, "sheetProtection");
            element = with(node.map_or(&start, |n| n.tag(text)), &set, part)?;
        }
        put("sheetProtection", element);
    }
    if old.edit_ranges != new.edit_ranges {
        let mut tags = Vec::new();
        if let Some(node) = find(top, "protectedRanges") {
            for n in xml::children(text, node, part)? {
                let attrs = xml::tag_attrs(n.tag(text), part)?;
                let name = xml::get(&attrs, "name").unwrap_or_default().to_owned();
                tags.push((name, n.tag(text), password(&attrs, &SHEET)));
            }
        }
        let mut body = String::new();
        for r in &new.edit_ranges {
            // One that was there keeps who may change it without a password.
            let was = tags.iter().find(|(name, ..)| *name == r.name);
            let start = format!("<{p}protectedRange/>");
            let before = was.and_then(|(.., p)| p.as_ref());
            let mut set = password_changes(before, r.password.as_ref(), &SHEET);
            set.push(("sqref", Some(sqref(&r.ranges))));
            set.push(("name", Some(r.name.clone())));
            body += &with(was.map_or(&start, |(_, tag, _)| tag), &set, part)?;
        }
        if !body.is_empty() {
            body = format!("<{p}protectedRanges>{body}</{p}protectedRanges>");
        }
        put("protectedRanges", body);
    }
    Ok(())
}

pub(crate) fn read_book(attrs: &Attrs) -> BookProtection {
    BookProtection {
        structure: is_true(xml::get(attrs, "lockStructure")),
        windows: is_true(xml::get(attrs, "lockWindows")),
        password: password(attrs, &BOOK),
    }
}

/// The `<workbookProtection>` that says `new`, from the `tag` in the file;
/// empty for none.
pub(crate) fn book_xml(
    tag: Option<&str>,
    p: &str,
    new: &BookProtection,
    part: &str,
) -> Result<String, Error> {
    if *new == BookProtection::default() {
        return Ok(String::new());
    }
    let old = match tag {
        Some(tag) => read_book(&xml::tag_attrs(tag, part)?),
        None => BookProtection::default(),
    };
    let mut set = password_changes(old.password.as_ref(), new.password.as_ref(), &BOOK);
    set.push(("lockStructure", new.structure.then(|| "1".into())));
    set.push(("lockWindows", new.windows.then(|| "1".into())));
    let bare = format!("<{p}workbookProtection/>");
    with(tag.unwrap_or(&bare), &set, part)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The examples of RFC 4648.
    #[test]
    fn base64_there_and_back() {
        for (bytes, text) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(to_base64(bytes.as_bytes()), text);
            assert_eq!(from_base64(text).as_deref(), Some(bytes.as_bytes()));
        }
        assert_eq!(from_base64("a*b"), None);
    }
}
