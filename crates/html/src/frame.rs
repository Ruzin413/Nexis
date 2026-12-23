//! `HTML Format`, in which Windows programs hand HTML to each other: a head
//! in ASCII that says at which bytes the page and the copied part of it are.

pub const START: &str = "<!--StartFragment-->";
pub const END: &str = "<!--EndFragment-->";

/// The page in the bytes of the clipboard. What the head says is not
/// trusted: where it cannot be right, the page begins at the first `<`.
pub fn unwrap(bytes: &[u8]) -> Option<String> {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    let bytes = &bytes[..end];
    let first = bytes.iter().position(|b| *b == b'<').unwrap_or(0);
    let head = String::from_utf8_lossy(&bytes[..first]);
    let place = |name: &str| -> Option<usize> {
        let line = head.lines().find_map(|l| l.strip_prefix(name))?;
        line.trim().parse().ok()
    };
    let from = place("StartHTML:").filter(|f| bytes.get(*f) == Some(&b'<'));
    let from = from.unwrap_or(first);
    let to = place("EndHTML:").filter(|t| (from..=bytes.len()).contains(t));
    let page = &bytes[from..to.unwrap_or(bytes.len())];
    (!page.is_empty()).then(|| String::from_utf8_lossy(page).into_owned())
}

/// The bytes for the clipboard. `page` has the marks [`START`] and [`END`].
pub fn wrap(page: &str) -> Vec<u8> {
    let head = |a: usize, b: usize, c: usize, d: usize| {
        format!(
            "Version:0.9\r\nStartHTML:{a:010}\r\nEndHTML:{b:010}\r\n\
             StartFragment:{c:010}\r\nEndFragment:{d:010}\r\n"
        )
    };
    let size = head(0, 0, 0, 0).len();
    let start = page.find(START).map_or(0, |i| i + START.len());
    let end = page.rfind(END).unwrap_or(page.len());
    let mut out = head(size, size + page.len(), size + start, size + end).into_bytes();
    out.extend_from_slice(page.as_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_places_are_counted_in_bytes() {
        let page = "<html><body><!--StartFragment-->नेपाली<!--EndFragment--></body></html>";
        let bytes = wrap(page);
        let text = String::from_utf8(bytes.clone()).unwrap();
        let place = |name: &str| -> usize {
            let i = text.find(name).unwrap() + name.len();
            text[i..i + 10].parse().unwrap()
        };
        let part = &bytes[place("StartFragment:")..place("EndFragment:")];
        assert_eq!(part, "नेपाली".as_bytes());
        assert_eq!(
            &bytes[place("StartHTML:")..place("EndHTML:")],
            page.as_bytes()
        );
        assert_eq!(unwrap(&bytes).unwrap(), page);
    }

    #[test]
    fn a_wrong_head_does_no_harm() {
        let odd = b"Version:0.9\r\nStartHTML:999999999999\r\nEndHTML:-5\r\n<p>a</p>\0rest";
        assert_eq!(unwrap(odd).unwrap(), "<p>a</p>");
        assert_eq!(
            unwrap(b"StartHTML:0\r\nEndHTML:3\r\n<b>"),
            Some("<b>".into())
        );
        assert_eq!(unwrap(b""), None);
        // Bytes that are no text are longer when they are shown.
        assert_eq!(unwrap(b"\xff\xff\xff<b>"), Some("<b>".into()));
    }
}
