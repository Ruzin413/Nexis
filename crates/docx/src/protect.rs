//! `w:documentProtection` and `w:trackRevisions` in `word/settings.xml`.

use ed_model::doc::{Allowed, Doc, HashKind, PasswordHash, Protection};

use crate::Error;
use crate::props::{self, Edit, W};
use crate::xml;

/// The most bytes of a hash or its salt that are kept.
const MOST: usize = 1024;

/// What the settings said when the file was read.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Protect {
    protection: Option<Protection>,
    tracking: bool,
}

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub(crate) fn encode(bytes: &[u8]) -> String {
    let mut out = String::new();
    for part in bytes.chunks(3) {
        let n = (0..3).fold(0, |n, i| {
            n << 8 | u32::from(part.get(i).copied().unwrap_or(0))
        });
        for i in 0..4 {
            out.push(match i <= part.len() {
                true => char::from(LETTERS[(n >> (18 - 6 * i) & 63) as usize]),
                false => '=',
            });
        }
    }
    out
}

pub(crate) fn decode(text: &str) -> Option<Vec<u8>> {
    let (mut out, mut n, mut bits) = (Vec::new(), 0u32, 0);
    for b in text.bytes().filter(|b| !b.is_ascii_whitespace()) {
        if b == b'=' {
            break;
        }
        let v = LETTERS.iter().position(|l| *l == b)?;
        n = n << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits) as u8);
            n &= (1 << bits) - 1;
        }
        if out.len() > MOST {
            return None;
        }
    }
    Some(out)
}

/// Kinds of hashes: the name in the strict format and the number in the
/// other one.
const KINDS: [(HashKind, &str, &str); 4] = [
    (HashKind::Sha1, "SHA-1", "4"),
    (HashKind::Sha256, "SHA-256", "12"),
    (HashKind::Sha384, "SHA-384", "13"),
    (HashKind::Sha512, "SHA-512", "14"),
];

fn protection(text: &str, node: &xml::Node) -> Option<Protection> {
    let get = |name: &str| xml::attr(text, node, name);
    let on = |name: &str| get(name).is_some_and(|v| props::toggle(Some(&v)));
    let allowed = match get("edit").as_deref() {
        Some("readOnly") => Allowed::Nothing,
        Some("comments") => Allowed::Comments,
        Some("trackedChanges") => Allowed::Tracked,
        Some("forms") => Allowed::Forms,
        // Only the looks are limited, which this program leaves in the file.
        _ => return None,
    };
    let hash = get("hash").or_else(|| get("hashValue"));
    let password = hash.filter(|h| !h.is_empty()).map(|hash| {
        let name = get("algorithmName");
        let sid = get("cryptAlgorithmSid");
        let kind = KINDS.iter().find(|k| match (&name, &sid) {
            (Some(name), _) => name.eq_ignore_ascii_case(k.1),
            (None, Some(sid)) => sid.trim() == k.2,
            (None, None) => false,
        });
        let salt = get("salt").or_else(|| get("saltValue")).unwrap_or_default();
        let rounds = get("cryptSpinCount").or_else(|| get("spinCount"));
        let (hash, salt) = (decode(&hash), decode(&salt));
        PasswordHash {
            // What cannot be read fits no password, but is one.
            kind: kind
                .filter(|_| hash.is_some() && salt.is_some())
                .map(|k| k.0),
            salt: salt.unwrap_or_default(),
            hash: hash.unwrap_or_default(),
            rounds: props::uint(rounds.as_deref()).unwrap_or(0),
        }
    });
    Some(Protection {
        allowed,
        enforced: on("enforcement"),
        styles_only: on("formatting"),
        password,
    })
}

/// Reads both into `doc`.
pub(crate) fn read(text: &str, w: &W, part: &str, doc: &mut Doc) -> Result<Protect, Error> {
    let root = xml::root(text, part)?;
    for k in xml::children(text, &root, part)? {
        if k.is(w.p(), "trackRevisions") {
            doc.tracking = props::toggle(xml::attr(text, &k, "val").as_deref());
        } else if k.is(w.p(), "documentProtection") {
            doc.protection = protection(text, &k);
        }
    }
    Ok(Protect::of(doc))
}

fn element(p: &Protection, w: &W) -> String {
    let mut out = format!("<{}", w.q("documentProtection"));
    let mut add = |name: &str, value: &str| {
        out.push_str(&format!(" {}=\"{value}\"", w.q(name)));
    };
    add(
        "edit",
        match p.allowed {
            Allowed::Nothing => "readOnly",
            Allowed::Comments => "comments",
            Allowed::Tracked => "trackedChanges",
            Allowed::Forms => "forms",
        },
    );
    if p.styles_only {
        add("formatting", "1");
    }
    if p.enforced {
        add("enforcement", "1");
    }
    if let Some(h) = &p.password {
        let kind = KINDS.iter().find(|k| Some(k.0) == h.kind);
        if let Some((_, _, sid)) = kind {
            add("cryptProviderType", "rsaAES");
            add("cryptAlgorithmClass", "hash");
            add("cryptAlgorithmType", "typeAny");
            add("cryptAlgorithmSid", sid);
        }
        add("cryptSpinCount", &h.rounds.to_string());
        add("hash", &encode(&h.hash));
        add("salt", &encode(&h.salt));
    }
    out + "/>"
}

impl Protect {
    fn of(doc: &Doc) -> Self {
        Protect {
            protection: doc.protection.clone(),
            tracking: doc.tracking,
        }
    }

    /// What to change in the settings for `doc`.
    pub fn edits(&self, doc: &Doc, w: &W) -> Vec<(&'static str, Edit)> {
        let mut out = Vec::new();
        if doc.tracking != self.tracking {
            out.push((
                "trackRevisions",
                match doc.tracking {
                    true => Edit::Element(format!("<{}/>", w.q("trackRevisions"))),
                    false => Edit::Remove,
                },
            ));
        }
        if doc.protection != self.protection {
            out.push((
                "documentProtection",
                match &doc.protection {
                    Some(p) => Edit::Element(element(p, w)),
                    None => Edit::Remove,
                },
            ));
        }
        out
    }

    pub fn same(&self, doc: &Doc) -> bool {
        (&self.protection, self.tracking) == (&doc.protection, doc.tracking)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_as_text_are_those_of_rfc_4648() {
        let all: [(&[u8], &str); 5] = [
            (b"", ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foobar", "Zm9vYmFy"),
        ];
        for (bytes, text) in all {
            assert_eq!(encode(bytes), text);
            assert_eq!(decode(text).as_deref(), Some(bytes));
        }
        assert_eq!(decode("Zm9\n v").as_deref(), Some(&b"foo"[..]));
        assert_eq!(decode("Zm9!"), None);
        assert_eq!(decode(&"A".repeat(10_000)), None);
    }
}
