//! The standard security handler (PDF 32000-1, 7.6, and PDF 2.0): files that
//! need a password, or that only ask readers to forbid something.

use crate::Error;
use crate::crypt::{Aes, md5, rc4, sha256, sha384, sha512};
use crate::object::{Dict, Object, Source, Stream};

const PADDING: [u8; 32] = *b"\x28\xBF\x4E\x5E\x4E\x75\x8A\x41\x64\x00\x4E\x56\xFF\xFA\x01\x08\
    \x2E\x2E\x00\xB6\xD0\x68\x3E\x80\x2F\x0C\xA9\xFE\x64\x53\x69\x7A";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Method {
    None,
    Rc4,
    Aes128,
    Aes256,
}

pub struct Security {
    key: Vec<u8>,
    strings: Method,
    streams: Method,
    metadata: bool,
    /// The bits of `/P`.
    pub permissions: i32,
    /// Whether the password was the one of the owner, who may do all.
    pub is_owner: bool,
}

struct Check<'a> {
    revision: i64,
    length: usize,
    owner: &'a [u8],
    user: &'a [u8],
    permissions: i32,
    id: &'a [u8],
    metadata: bool,
}

fn padded(password: &[u8]) -> [u8; 32] {
    let mut all = password.iter().chain(&PADDING);
    std::array::from_fn(|_| all.next().copied().unwrap_or(0))
}

fn each_turn(key: &[u8], data: &mut [u8], turns: impl Iterator<Item = u8>) {
    for turn in turns {
        let key: Vec<u8> = key.iter().map(|byte| byte ^ turn).collect();
        rc4(&key, data);
    }
}

impl Check<'_> {
    /// The key of the file if this is the password of the user (algorithms 2,
    /// 4 and 5).
    fn user_key(&self, password: &[u8; 32]) -> Option<Vec<u8>> {
        let mut message = password.to_vec();
        message.extend(self.owner);
        message.extend(self.permissions.to_le_bytes());
        message.extend(self.id);
        if self.revision >= 4 && !self.metadata {
            message.extend([0xff; 4]);
        }
        let mut hash = md5(&message);
        if self.revision >= 3 {
            for _ in 0..50 {
                hash = md5(&hash[..self.length]);
            }
        }
        let key = hash[..self.length].to_vec();
        let matches = if self.revision == 2 {
            let mut expected = PADDING;
            rc4(&key, &mut expected);
            self.user.starts_with(&expected)
        } else {
            let mut expected = md5(&[&PADDING[..], self.id].concat());
            each_turn(&key, &mut expected, 0..20);
            self.user.starts_with(&expected)
        };
        matches.then_some(key)
    }

    /// The password of the user, from that of the owner (algorithm 7).
    fn user_password(&self, owner: &[u8; 32]) -> [u8; 32] {
        let mut hash = md5(owner);
        let mut password: [u8; 32] = padded(self.owner);
        if self.revision == 2 {
            rc4(&hash[..self.length], &mut password);
        } else {
            for _ in 0..50 {
                hash = md5(&hash);
            }
            each_turn(&hash[..self.length], &mut password, (0..20).rev());
        }
        password
    }
}

/// The hash of revisions 5 and 6 (algorithm 2.B).
fn strong_hash(revision: i64, password: &[u8], salt: &[u8], user: &[u8]) -> Vec<u8> {
    let mut hash = sha256(&[password, salt, user].concat());
    if revision < 6 {
        return hash;
    }
    let mut round = 0;
    loop {
        round += 1;
        let block = [password, &hash, user].concat().repeat(64);
        let start = hash[16..32].try_into().unwrap_or_default();
        let Some(aes) = Aes::new(&hash[..16]) else {
            return hash;
        };
        let coded = aes.encrypt(start, &block);
        // The first 16 bytes as one number, divided by 3.
        let kind = coded[..16].iter().map(|v| u32::from(*v)).sum::<u32>() % 3;
        hash = match kind {
            0 => sha256(&coded),
            1 => sha384(&coded),
            _ => sha512(&coded),
        };
        let last = coded.last().copied().unwrap_or(0);
        if round >= 64 && i32::from(last) <= round - 32 {
            hash.truncate(32);
            return hash;
        }
    }
}

impl Security {
    /// `dict` is the `/Encrypt` dictionary without references, `id` the first
    /// part of the file identifier.
    pub fn open(dict: &Dict, id: &[u8], password: &str) -> Result<Self, Error> {
        const DAMAGED: Error = Error::Damaged("wrong encryption dictionary");
        const UNKNOWN: Error = Error::UnknownEncryption;
        let int = |key: &str| dict.get(key).and_then(Object::as_int);
        let string = |key: &str| dict.get(key).and_then(Object::as_string);
        if !dict.get("Filter").is_some_and(|v| v.is_name("Standard")) {
            return Err(UNKNOWN);
        }
        let version = int("V").unwrap_or(0);
        let revision = int("R").ok_or(DAMAGED)?;
        let metadata = dict.get("EncryptMetadata") != Some(&Object::Bool(false));
        let method = |filter: &str| -> Result<Method, Error> {
            let Some(name) = dict.get(filter).and_then(Object::as_name) else {
                return Ok(Method::None);
            };
            if name == b"Identity" {
                return Ok(Method::None);
            }
            let filters = dict.get("CF").and_then(Object::as_dict);
            let filter = filters.and_then(|filters| filters.get_bytes(name)?.as_dict());
            let method = filter.and_then(|filter| filter.get("CFM")?.as_name());
            match method {
                None | Some(b"None") => Ok(Method::None),
                Some(b"V2") => Ok(Method::Rc4),
                Some(b"AESV2") => Ok(Method::Aes128),
                Some(b"AESV3") => Ok(Method::Aes256),
                Some(_) => Err(UNKNOWN),
            }
        };
        let (strings, streams) = match version {
            1 | 2 => (Method::Rc4, Method::Rc4),
            4 | 5 => (method("StrF")?, method("StmF")?),
            _ => return Err(UNKNOWN),
        };
        let (owner, user) = (string("O").ok_or(DAMAGED)?, string("U").ok_or(DAMAGED)?);
        // Some files have it without its sign.
        let permissions = int("P").ok_or(DAMAGED)? as i32;
        let made = |key, is_owner| Self {
            key,
            strings,
            streams,
            metadata,
            permissions,
            is_owner,
        };
        match revision {
            2..=4 => {
                let bits = match version {
                    1 => 40,
                    4 => 128,
                    _ => int("Length").unwrap_or(40),
                };
                let check = Check {
                    revision,
                    length: (bits / 8).clamp(5, 16) as usize,
                    owner: owner.get(..32).ok_or(DAMAGED)?,
                    user,
                    permissions,
                    id,
                    metadata,
                };
                let typed: Vec<u8> = password
                    .chars()
                    .map(|c| u8::try_from(c).unwrap_or(b'?'))
                    .collect();
                let typed = padded(&typed);
                if let Some(key) = check.user_key(&typed) {
                    return Ok(made(key, false));
                }
                let key = check.user_key(&check.user_password(&typed));
                key.map(|key| made(key, true)).ok_or(Error::Encrypted)
            }
            5 | 6 => {
                let (owner, user) = (owner.get(..48), user.get(..48));
                let (Some(owner), Some(user)) = (owner, user) else {
                    return Err(DAMAGED);
                };
                let password = &password.as_bytes()[..password.len().min(127)];
                for (stored, more, coded, is_owner) in [
                    (user, &[][..], string("UE"), false),
                    (owner, user, string("OE"), true),
                ] {
                    let (hash, salts) = stored.split_at(32);
                    if strong_hash(revision, password, &salts[..8], more) == hash {
                        let key = strong_hash(revision, password, &salts[8..], more);
                        let aes = Aes::new(&key).ok_or(DAMAGED)?;
                        let coded = coded.and_then(|v| v.get(..32)).ok_or(DAMAGED)?;
                        return Ok(made(aes.decrypt([0; 16], coded), is_owner));
                    }
                }
                Err(Error::Encrypted)
            }
            _ => Err(UNKNOWN),
        }
    }

    fn object_key(&self, method: Method, number: u32, generation: u32) -> Vec<u8> {
        if method == Method::Aes256 {
            return self.key.clone();
        }
        let mut message = self.key.clone();
        message.extend(&number.to_le_bytes()[..3]);
        message.extend(&generation.to_le_bytes()[..2]);
        if method == Method::Aes128 {
            message.extend(b"sAlT");
        }
        let length = (self.key.len() + 5).min(16);
        md5(&message)[..length].to_vec()
    }

    fn decrypt(&self, method: Method, number: u32, generation: u32, data: &[u8]) -> Vec<u8> {
        let key = self.object_key(method, number, generation);
        match method {
            Method::None => data.to_vec(),
            Method::Rc4 => {
                let mut out = data.to_vec();
                rc4(&key, &mut out);
                out
            }
            Method::Aes128 | Method::Aes256 => {
                let (Some((start, data)), Some(aes)) =
                    (data.split_first_chunk(), Aes::new(&key))
                else {
                    return Vec::new();
                };
                let mut out = aes.decrypt(*start, data);
                // The last byte says how many were added.
                let added = out.last().map_or(0, |last| usize::from(*last));
                if (1..=16).contains(&added) {
                    out.truncate(out.len().saturating_sub(added));
                }
                out
            }
        }
    }

    fn encrypt(&self, method: Method, number: u32, generation: u32, data: &[u8]) -> Vec<u8> {
        let key = self.object_key(method, number, generation);
        match method {
            Method::None => data.to_vec(),
            Method::Rc4 => {
                let mut out = data.to_vec();
                rc4(&key, &mut out);
                out
            }
            Method::Aes128 | Method::Aes256 => {
                let Some(aes) = Aes::new(&key) else {
                    return Vec::new();
                };
                // Must differ from one piece of data to the next.
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
                let now = now.map_or(0, |now| now.as_nanos()).to_le_bytes();
                let start = md5(&[&key, &number.to_le_bytes()[..], &now, &md5(data)].concat());
                let added = 16 - data.len() % 16;
                let mut padded = data.to_vec();
                padded.resize(data.len() + added, added as u8);
                [start.to_vec(), aes.encrypt(start, &padded)].concat()
            }
        }
    }

    fn stream_method(&self, dict: &Dict) -> Method {
        let own_filter = |filter: &Object| filter.is_name("Crypt");
        let has_own = match dict.get("Filter") {
            Some(Object::Array(filters)) => filters.iter().any(own_filter),
            Some(filter) => own_filter(filter),
            None => false,
        };
        let open = dict.is_type("XRef") || dict.is_type("Metadata") && !self.metadata;
        if has_own || open {
            Method::None
        } else {
            self.streams
        }
    }

    pub fn decrypt_stream(&self, stream: &Stream, data: &[u8]) -> Vec<u8> {
        match stream.source {
            Source::Protected { number, generation } => {
                self.decrypt(self.stream_method(&stream.dict), number, generation, data)
            }
            _ => data.to_vec(),
        }
    }

    pub fn encrypt_stream(
        &self,
        dict: &Dict,
        number: u32,
        generation: u32,
        data: &[u8],
    ) -> Vec<u8> {
        self.encrypt(self.stream_method(dict), number, generation, data)
    }

    /// Changes all strings of an object from the file, and marks its stream.
    pub fn open_object(&self, object: &mut Object, number: u32, generation: u32) {
        let strings = &|data: &[u8]| self.decrypt(self.strings, number, generation, data);
        change_strings(object, strings);
        if let Object::Stream(stream) = object {
            stream.source = Source::Protected { number, generation };
        }
    }

    pub fn close_object(&self, object: &mut Object, number: u32, generation: u32) {
        let strings = &|data: &[u8]| self.encrypt(self.strings, number, generation, data);
        change_strings(object, strings);
    }
}

fn change_strings(object: &mut Object, change: &dyn Fn(&[u8]) -> Vec<u8>) {
    match object {
        Object::String(bytes) => *bytes = change(bytes),
        Object::Array(items) => {
            for item in items {
                change_strings(item, change);
            }
        }
        Object::Dict(dict) | Object::Stream(Stream { dict, .. }) => {
            for (_, value) in &mut dict.entries {
                change_strings(value, change);
            }
        }
        _ => {}
    }
}
