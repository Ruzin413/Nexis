//! The little that the XML parts have in common: text decoding, attribute
//! lookup and escaping.

use quick_xml::XmlVersion;
use quick_xml::events::BytesStart;

use crate::Error;

/// XML parts are UTF-8 in every package we care about; a part that is not gets
/// an error rather than a guess.
pub(crate) fn text(bytes: &[u8]) -> Result<&str, Error> {
    std::str::from_utf8(bytes).map_err(|e| Error::Xml(format!("not UTF-8: {e}")))
}

/// The length of a byte-order mark at the start of `text`. The XML reader
/// skips it there, also in the middle of a part where reading begins, and
/// does not count it in its positions.
pub fn uncounted_mark(text: &str) -> usize {
    const MARK: char = '\u{FEFF}';
    if text.starts_with(MARK) {
        MARK.len_utf8()
    } else {
        0
    }
}

/// Value of the first attribute whose local name matches, ignoring ASCII case
/// and any namespace prefix. Entities are unescaped.
pub(crate) fn attr(element: &BytesStart<'_>, name: &str) -> Result<Option<String>, Error> {
    for attribute in element.attributes() {
        let attribute = attribute.map_err(|e| Error::Xml(format!("bad attribute: {e}")))?;
        if attribute
            .key
            .local_name()
            .as_ref()
            .eq_ignore_ascii_case(name)
        {
            let value = attribute
                .normalized_value(XmlVersion::Implicit1_0)
                .map_err(|e| Error::Xml(format!("bad attribute value: {e}")))?;
            return Ok(Some(value.into_owned()));
        }
    }
    Ok(None)
}

/// An attribute that the format requires; the `what` names the element so the
/// error says which one was wrong.
pub(crate) fn required(element: &BytesStart<'_>, name: &str, what: &str) -> Result<String, Error> {
    attr(element, name)?.ok_or_else(|| Error::Xml(format!("<{what}> without a {name} attribute")))
}

/// True when the element's local name matches.
pub(crate) fn is(element: &BytesStart<'_>, name: &str) -> bool {
    element.name().local_name().as_ref() == name
}

/// Escapes a value for use between double quotes in an attribute.
pub(crate) fn escape(value: &str) -> String {
    quick_xml::escape::escape(value).into_owned()
}
