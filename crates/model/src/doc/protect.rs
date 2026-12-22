//! What a protected document still lets people do, and the password that
//! ends the protection. This keeps honest people from changing a document;
//! it does not encrypt it.

use std::hash::{BuildHasher, Hasher, RandomState};

pub mod hash;

/// What can be changed in a protected document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Allowed {
    /// Only reading.
    Nothing,
    Comments,
    /// Everything, but as tracked changes.
    Tracked,
    /// Filling in forms.
    Forms,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Protection {
    pub allowed: Allowed,
    /// Off: the choice is kept in the file, but everything can be changed.
    pub enforced: bool,
    /// Text can have the looks of styles only.
    pub styles_only: bool,
    /// Without one, everybody can end the protection.
    pub password: Option<PasswordHash>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HashKind {
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

/// A password as Word keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PasswordHash {
    /// `None` for one that is not known here: no password fits.
    pub kind: Option<HashKind>,
    pub salt: Vec<u8>,
    pub hash: Vec<u8>,
    pub rounds: u32,
}

/// The most rounds that are tried: a file asks for no more work than this.
const MOST_ROUNDS: u32 = 10_000_000;
const ROUNDS: u32 = 100_000;

/// How each of the last 15 letters goes into the key, by its lower 7 bits.
const LETTERS: [[u16; 7]; 15] = [
    [0xAEFC, 0x4DD9, 0x9BB2, 0x2745, 0x4E8A, 0x9D14, 0x2A09],
    [0x7B61, 0xF6C2, 0xFDA5, 0xEB6B, 0xC6F7, 0x9DCF, 0x2BBF],
    [0x4563, 0x8AC6, 0x05AD, 0x0B5A, 0x16B4, 0x2D68, 0x5AD0],
    [0x0375, 0x06EA, 0x0DD4, 0x1BA8, 0x3750, 0x6EA0, 0xDD40],
    [0xD849, 0xA0B3, 0x5147, 0xA28E, 0x553D, 0xAA7A, 0x44D5],
    [0x6F45, 0xDE8A, 0xAD35, 0x4A4B, 0x9496, 0x390D, 0x721A],
    [0xEB23, 0xC667, 0x9CEF, 0x29FF, 0x53FE, 0xA7FC, 0x5FD9],
    [0x47D3, 0x8FA6, 0x0F6D, 0x1EDA, 0x3DB4, 0x7B68, 0xF6D0],
    [0xB861, 0x60E3, 0xC1C6, 0x93AD, 0x377B, 0x6EF6, 0xDDEC],
    [0x45A0, 0x8B40, 0x06A1, 0x0D42, 0x1A84, 0x3508, 0x6A10],
    [0xAA51, 0x4483, 0x8906, 0x022D, 0x045A, 0x08B4, 0x1168],
    [0x76B4, 0xED68, 0xCAF1, 0x85C3, 0x1BA7, 0x374E, 0x6E9C],
    [0x3730, 0x6E60, 0xDCC0, 0xA9A1, 0x4363, 0x86C6, 0x1DAD],
    [0x3331, 0x6662, 0xCCC4, 0x89A9, 0x0373, 0x06E6, 0x0DCC],
    [0x1021, 0x2042, 0x4084, 0x8108, 0x1231, 0x2462, 0x48C4],
];
/// The start of the key by the length of the password.
const LENGTHS: [u16; 15] = [
    0xE1F0, 0x1D0F, 0xCC9C, 0x84C0, 0x110C, 0x0E10, 0xF1CE, 0x313E, 0x1872, 0xE139, 0xD40F, 0x84F9,
    0x280C, 0xA96A, 0x4EC3,
];

/// The four byte key old versions of Word made of a password. Newer ones
/// hash this and not the password itself (ISO 29500-4, 14.8.1).
fn key(password: &str) -> [u8; 4] {
    let letters: Vec<u8> = password
        .encode_utf16()
        .take(LETTERS.len())
        .map(|c| match c.to_le_bytes() {
            [0, high] => high,
            [low, _] => low,
        })
        .collect();
    let Some(mut high) = letters.len().checked_sub(1).map(|n| LENGTHS[n]) else {
        return [0; 4];
    };
    let rows = &LETTERS[LETTERS.len() - letters.len()..];
    for (letter, row) in letters.iter().zip(rows) {
        for (bit, code) in row.iter().enumerate() {
            if letter >> bit & 1 == 1 {
                high ^= code;
            }
        }
    }
    let turn = |v: u16| v >> 14 & 1 | v << 1 & 0x7FFF;
    let low = letters.iter().rev().fold(0, |v, c| turn(v) ^ u16::from(*c));
    let low = turn(low) ^ letters.len() as u16 ^ 0xCE4B;
    let ([a, b], [c, d]) = (low.to_le_bytes(), high.to_le_bytes());
    [a, b, c, d]
}

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

impl PasswordHash {
    /// The hash of a new password, as Word makes it.
    pub fn new(password: &str) -> Self {
        // As different for every document as the maps of this program are.
        let part = |i: u64| {
            let mut h = RandomState::new().build_hasher();
            h.write_u64(i);
            h.finish().to_le_bytes()
        };
        let salt = [part(0), part(1)].concat();
        Self::with(password, salt, ROUNDS)
    }

    fn with(password: &str, salt: Vec<u8>, rounds: u32) -> Self {
        let kind = HashKind::Sha512;
        let hash = spin(kind, &salt, &old_key(password), rounds);
        PasswordHash {
            kind: Some(kind),
            salt,
            hash,
            rounds,
        }
    }

    /// Whether this is the password.
    pub fn fits(&self, password: &str) -> bool {
        let Some(kind) = self.kind.filter(|_| self.rounds <= MOST_ROUNDS) else {
            return false;
        };
        let is = |key: &[u8]| spin(kind, &self.salt, key, self.rounds) == self.hash;
        // The standard hashes the password itself, Word its old key.
        is(&old_key(password)) || is(&wide(password))
    }
}

fn old_key(password: &str) -> Vec<u8> {
    let key = key(password);
    wide(&key.map(|b| format!("{b:02X}")).concat())
}

/// Hashes the salt and the key, and then the hash again and again.
fn spin(kind: HashKind, salt: &[u8], key: &[u8], rounds: u32) -> Vec<u8> {
    let of = match kind {
        HashKind::Sha1 => hash::sha1,
        HashKind::Sha256 => hash::sha256,
        HashKind::Sha384 => hash::sha384,
        HashKind::Sha512 => hash::sha512,
    };
    let mut out = of(&[salt, key].concat());
    for i in 0..rounds {
        out.extend(i.to_le_bytes());
        out = of(&out);
    }
    out
}

impl Protection {
    pub fn new(allowed: Allowed, password: &str) -> Self {
        Protection {
            allowed,
            enforced: true,
            styles_only: false,
            password: (!password.is_empty()).then(|| PasswordHash::new(password)),
        }
    }

    /// Whether every change has to be tracked.
    pub fn tracks(&self) -> bool {
        self.enforced && self.allowed == Allowed::Tracked
    }

    /// Whether this password, or none, ends the protection.
    pub fn opens(&self, password: &str) -> bool {
        self.password.as_ref().is_none_or(|p| p.fits(password))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against the same steps done with Python's hashlib; that real Word
    /// takes these passwords is checked in the tests of the file writer.
    #[test]
    fn passwords_are_hashed_as_word_does() {
        assert_eq!(key("Example"), [0x7E, 0xED, 0xCE, 0x64]);
        assert_eq!(key("नमस्ते"), [0xF5, 0xDE, 0x91, 0xF5]);
        assert_eq!(key(""), [0; 4]);
        // Only 15 letters count.
        assert_eq!(key("a password that is long"), key("a password that"));
        let salt: Vec<u8> = (0..16).collect();
        let p = PasswordHash::with("Example", salt, 1000);
        assert_eq!(
            p.hash[..8],
            [0x43, 0x1D, 0x49, 0xA8, 0x5D, 0xF5, 0x5A, 0xA5]
        );
        assert!(p.fits("Example") && !p.fits("example") && !p.fits(""));
    }

    #[test]
    fn a_strange_hash_fits_nothing_and_takes_no_time() {
        let mut p = PasswordHash::with("x", vec![1], 2);
        assert!(p.fits("x"));
        p.rounds = u32::MAX;
        assert!(!p.fits("x"));
        p.kind = None;
        assert!(!p.fits("x"));
        let none = Protection {
            password: None,
            ..Protection::new(Allowed::Comments, "")
        };
        assert!(none.opens("") && none.opens("anything"));
    }

    #[test]
    fn every_password_gets_its_own_salt() {
        let [a, b] = [0, 1].map(|_| {
            let mut h = RandomState::new().build_hasher();
            h.write_u64(0);
            h.finish()
        });
        assert_ne!(a, b);
    }
}
