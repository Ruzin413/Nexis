//! Password protection with AES-256 (PDF 2.0, 7.6; revision 6 of the
//! standard security handler).

use crate::Error;
use crate::crypt::{Aes, password_hash, random, sha256};
use crate::object::Object;

/// What someone may do who has only the password for opening the file. PDF
/// readers keep to it of their own accord.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Allowed {
    pub print: bool,
    pub change: bool,
    pub copy: bool,
    /// Add notes and other annotations.
    pub annotate: bool,
    pub fill_forms: bool,
    /// Insert, delete and turn pages.
    pub assemble: bool,
}

impl Default for Allowed {
    fn default() -> Self {
        Self {
            print: true,
            change: true,
            copy: true,
            annotate: true,
            fill_forms: true,
            assemble: true,
        }
    }
}

/// Encrypts the file with AES-256.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Protection {
    /// Opens the file. Empty: it opens without asking.
    pub user_password: String,
    /// Opens the file with all rights. Empty: nobody has more rights than
    /// `allowed` gives.
    pub owner_password: String,
    pub allowed: Allowed,
}

/// The key of a file and its `/Encrypt` dictionary.
pub(crate) struct Lock {
    aes: Aes,
    seed: [u8; 32],
    drawn: u64,
    pub dict: Object,
}

const NO_KEY: Error = Error::InvalidOptions("the file cannot be encrypted");

impl Lock {
    pub fn new(protection: &Protection) -> Result<Self, Error> {
        let Protection {
            user_password: user,
            owner_password: owner,
            allowed,
        } = protection;
        if user.len().max(owner.len()) > 127 {
            return Err(Error::InvalidOptions("the password is too long"));
        }
        let key = random();
        let mut lock = Self {
            aes: Aes::new(&key).ok_or(NO_KEY)?,
            seed: random(),
            drawn: 0,
            dict: Object::Null,
        };
        // Nobody can type a random one.
        let owner = if owner.is_empty() {
            lock.draw().to_vec()
        } else {
            owner.as_bytes().to_vec()
        };
        // The check value of a password and the key of the file, which only
        // the password opens.
        let mut hide = |password: &[u8], user: &[u8]| -> Result<(Vec<u8>, Vec<u8>), Error> {
            let salts = lock.draw();
            let mut check = password_hash(6, password, &salts[..8], user);
            check.extend(&salts[..16]);
            let own = password_hash(6, password, &salts[8..16], user);
            let hidden = Aes::new(&own).ok_or(NO_KEY)?.encrypt([0; 16], &key);
            Ok((check, hidden))
        };
        let (u, ue) = hide(user.as_bytes(), &[])?;
        let (o, oe) = hide(&owner, &u)?;

        let mut bits: u32 = 0xffff_f0c0;
        for (bit, is_allowed) in [
            (3, allowed.print),
            (4, allowed.change),
            (5, allowed.copy),
            (6, allowed.annotate),
            (9, allowed.fill_forms),
            // Reading aloud is always allowed.
            (10, true),
            (11, allowed.assemble),
            (12, allowed.print),
        ] {
            bits |= u32::from(is_allowed) << (bit - 1);
        }
        let mut perms = [0; 16];
        perms[..4].copy_from_slice(&bits.to_le_bytes());
        perms[4..12].copy_from_slice(b"\xff\xff\xff\xffTadb");
        perms[12..].copy_from_slice(&lock.draw()[..4]);
        // One block, chained to zeros: the same as no chaining.
        let perms = lock.aes.encrypt([0; 16], &perms);

        let name = |name: &str| Object::Name(name.to_string());
        let entry = |key: &str, value: Object| (key.to_string(), value);
        let filter = Object::Dict(vec![
            entry("CFM", name("AESV3")),
            entry("AuthEvent", name("DocOpen")),
            entry("Length", Object::Int(32)),
        ]);
        lock.dict = Object::Dict(vec![
            entry("Filter", name("Standard")),
            entry("V", Object::Int(5)),
            entry("R", Object::Int(6)),
            entry("Length", Object::Int(256)),
            entry("CF", Object::Dict(vec![entry("StdCF", filter)])),
            entry("StmF", name("StdCF")),
            entry("StrF", name("StdCF")),
            entry("P", Object::Int(i64::from(bits as i32))),
            entry("O", Object::HexString(o)),
            entry("OE", Object::HexString(oe)),
            entry("U", Object::HexString(u)),
            entry("UE", Object::HexString(ue)),
            entry("Perms", Object::HexString(perms)),
        ]);
        Ok(lock)
    }

    /// Different random bytes each time.
    fn draw(&mut self) -> [u8; 32] {
        self.drawn += 1;
        let mut out = [0; 32];
        out.copy_from_slice(&sha256(
            &[&self.seed[..], &self.drawn.to_le_bytes()].concat(),
        ));
        out
    }

    pub fn encrypt(&mut self, data: &[u8]) -> Vec<u8> {
        let mut start = [0; 16];
        start.copy_from_slice(&self.draw()[..16]);
        let added = 16 - data.len() % 16;
        let mut padded = data.to_vec();
        padded.resize(data.len() + added, added as u8);
        let mut out = start.to_vec();
        out.extend(self.aes.encrypt(start, &padded));
        out
    }

    pub fn encrypt_strings(&mut self, object: &mut Object) {
        match object {
            Object::String(bytes) | Object::HexString(bytes) => {
                *object = Object::HexString(self.encrypt(bytes));
            }
            Object::Array(items) => items.iter_mut().for_each(|item| self.encrypt_strings(item)),
            Object::Dict(entries) => {
                for (_, value) in entries {
                    self.encrypt_strings(value);
                }
            }
            _ => {}
        }
    }
}
