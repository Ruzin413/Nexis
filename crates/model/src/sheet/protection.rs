//! What can still be changed in a protected sheet or workbook. This keeps
//! people from changing something by mistake; it does not encrypt it.

use std::hash::{BuildHasher, Hasher, RandomState};

use super::{CellRange, CellRef};
use crate::doc::{HashKind, PasswordHash, hash::sha512};

/// A password as the file keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Password {
    Hash(PasswordHash),
    /// The 16 bits old versions of Excel made of it.
    Old(u16),
}

const ROUNDS: u32 = 100_000;

impl Password {
    /// `None` for an empty password, which is none.
    pub fn new(password: &str) -> Option<Self> {
        if password.is_empty() {
            return None;
        }
        // As different for every sheet as the maps of this program are.
        let part = |i: u64| {
            let mut h = RandomState::new().build_hasher();
            h.write_u64(i);
            h.finish().to_le_bytes()
        };
        Some(Self::with(password, [part(0), part(1)].concat(), ROUNDS))
    }

    /// Hashes the salt and the password, then the hash again and again (ISO
    /// 29500-1, 18.2.29).
    fn with(password: &str, salt: Vec<u8>, rounds: u32) -> Self {
        let mut text = salt.clone();
        text.extend(password.encode_utf16().flat_map(u16::to_le_bytes));
        let mut hash = sha512(&text);
        for i in 0..rounds {
            hash.extend(i.to_le_bytes());
            hash = sha512(&hash);
        }
        Password::Hash(PasswordHash {
            kind: Some(HashKind::Sha512),
            salt,
            hash,
            rounds,
        })
    }

    pub fn fits(&self, password: &str) -> bool {
        match self {
            Password::Hash(h) => h.fits(password),
            Password::Old(v) => *v == old_hash(password),
        }
    }
}

/// The 16 bit hash of a password (ISO 29500-4, 14.7.1).
fn old_hash(password: &str) -> u16 {
    let letters: Vec<u16> = password.encode_utf16().collect();
    let turn = |v: u16| v >> 14 & 1 | v << 1 & 0x7FFF;
    let mixed = letters.iter().rev().fold(0, |v, c| turn(v ^ c));
    mixed ^ letters.len() as u16 ^ 0xCE4B
}

/// What people may do in a protected sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Permission {
    SelectLocked,
    SelectUnlocked,
    FormatCells,
    FormatColumns,
    FormatRows,
    InsertColumns,
    InsertRows,
    InsertLinks,
    DeleteColumns,
    DeleteRows,
    Sort,
    Filter,
    Pivots,
    Objects,
    Scenarios,
}

impl Permission {
    /// In the order of the list the user chooses from.
    pub const ALL: [Permission; 15] = [
        Permission::SelectLocked,
        Permission::SelectUnlocked,
        Permission::FormatCells,
        Permission::FormatColumns,
        Permission::FormatRows,
        Permission::InsertColumns,
        Permission::InsertRows,
        Permission::InsertLinks,
        Permission::DeleteColumns,
        Permission::DeleteRows,
        Permission::Sort,
        Permission::Filter,
        Permission::Pivots,
        Permission::Objects,
        Permission::Scenarios,
    ];
}

/// Cells that people who know its password may change in a protected sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditRange {
    pub name: String,
    pub ranges: Vec<CellRange>,
    /// Without one, everybody may change them.
    pub password: Option<Password>,
}

/// The protection of a sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetProtection {
    pub on: bool,
    pub password: Option<Password>,
    pub allowed: u16,
    /// Kept while the sheet is not protected.
    pub edit_ranges: Vec<EditRange>,
}

impl Default for SheetProtection {
    fn default() -> Self {
        SheetProtection {
            on: false,
            password: None,
            allowed: 1 << Permission::SelectLocked as u16 | 1 << Permission::SelectUnlocked as u16,
            edit_ranges: Vec::new(),
        }
    }
}

impl SheetProtection {
    /// Whether the list of permissions has this one, protected or not.
    pub fn permits(&self, what: Permission) -> bool {
        self.allowed & 1 << what as u16 != 0
    }

    /// Whether people may do this now.
    pub fn lets(&self, what: Permission) -> bool {
        !self.on || self.permits(what)
    }

    pub fn permit(&mut self, what: Permission, yes: bool) {
        let bit = 1 << what as u16;
        self.allowed = if yes {
            self.allowed | bit
        } else {
            self.allowed & !bit
        };
    }

    /// Whether this password, or none, ends the protection.
    pub fn opens(&self, password: &str) -> bool {
        self.password.as_ref().is_none_or(|p| p.fits(password))
    }

    /// The range for editing around a cell; one without a password first.
    pub fn edit_range(&self, at: CellRef) -> Option<&EditRange> {
        let around = |r: &&EditRange| r.ranges.iter().any(|r| r.contains(at));
        let free = self.edit_ranges.iter().filter(|r| r.password.is_none());
        free.chain(self.edit_ranges.iter()).find(around)
    }

    pub(crate) fn is_valid(&self) -> bool {
        self.edit_ranges.iter().all(|r| {
            !r.name.is_empty() && !r.ranges.is_empty() && r.ranges.iter().all(CellRange::is_valid)
        })
    }
}

/// The protection of a workbook: with it on, no sheet is added, removed,
/// renamed, moved, hidden or shown.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct BookProtection {
    pub structure: bool,
    /// Its windows keep their place and size. Kept in the file only.
    pub windows: bool,
    pub password: Option<Password>,
}

impl BookProtection {
    pub fn opens(&self, password: &str) -> bool {
        self.password.as_ref().is_none_or(|p| p.fits(password))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `old_hash` against the values in ECMA-376 and those real Excel wrote;
    /// the long one against the same steps done with Python's hashlib.
    #[test]
    fn passwords_are_hashed_as_excel_does() {
        assert_eq!(old_hash("test"), 0xCBEB);
        assert_eq!(old_hash("password"), 0x83AF);
        let Password::Hash(h) = Password::with("नमस्ते", (0..16).collect(), 1000)
        else {
            unreachable!()
        };
        assert_eq!(
            h.hash[..8],
            [0x5A, 0x8C, 0x3A, 0x9A, 0xE7, 0x3F, 0x48, 0xBD]
        );
        assert!(Password::Hash(h.clone()).fits("नमस्ते"));
        assert!(!Password::Hash(h).fits("नमस्त"));
        assert_eq!(Password::new(""), None);
    }

    #[test]
    fn permissions_count_only_while_protected() {
        let mut p = SheetProtection::default();
        assert!(p.lets(Permission::Sort) && !p.permits(Permission::Sort));
        p.on = true;
        assert!(!p.lets(Permission::Sort) && p.lets(Permission::SelectLocked));
        p.permit(Permission::Sort, true);
        p.permit(Permission::SelectLocked, false);
        assert!(p.lets(Permission::Sort) && !p.lets(Permission::SelectLocked));
    }
}
