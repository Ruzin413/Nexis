//! `latest.json`: what the newest release is.

use serde::Deserialize;

use crate::Error;

/// The file is a few hundred bytes.
pub(crate) const MAX_FILE: u64 = 64 * 1024;
/// No program is as large as this.
const MAX_PROGRAM: u64 = 600 * 1024 * 1024;
const MAX_NEWS: usize = 3;
const MAX_LINE: usize = 160;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Latest {
    pub build: u32,
    #[serde(default)]
    pub commit: String,
    #[serde(default)]
    pub date: String,
    /// What is new, in at most three lines.
    #[serde(default)]
    pub news: Vec<String>,
    /// The program for Windows.
    pub program: Packed,
}

/// The program as gzip packed it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Packed {
    pub name: String,
    pub size: u64,
    pub sha256: String,
    pub unpacked_size: u64,
    pub unpacked_sha256: String,
}

/// A name of a file in the release, and nothing that leads elsewhere.
fn is_name(name: &str) -> bool {
    let fits = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
    (1..=80).contains(&name.len()) && !name.starts_with('.') && name.chars().all(fits)
}

fn is_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Latest {
    pub(crate) fn read(bytes: &[u8]) -> Result<Self, Error> {
        let mut own: Self = serde_json::from_slice(bytes).map_err(|_| Error::Damaged)?;
        let program = &mut own.program;
        let sizes = [program.size, program.unpacked_size];
        let is_good = own.build > 0
            && is_name(&program.name)
            && is_hash(&program.sha256)
            && is_hash(&program.unpacked_sha256)
            && sizes.iter().all(|size| (1..=MAX_PROGRAM).contains(size));
        if !is_good {
            return Err(Error::Damaged);
        }
        program.sha256.make_ascii_lowercase();
        program.unpacked_sha256.make_ascii_lowercase();
        // They are shown: one line each, and not without end.
        own.news.truncate(MAX_NEWS);
        for line in own.news.iter_mut().chain([&mut own.commit, &mut own.date]) {
            let shown = line.chars().filter(|c| !c.is_control());
            *line = shown.take(MAX_LINE).collect::<String>().trim().to_owned();
        }
        own.news.retain(|line| !line.is_empty());
        Ok(own)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn file(build: &str, name: &str, hash: &str) -> String {
        format!(
            r#"{{"build":{build},"commit":"c87e8f5b","date":"2026-12-24","news":["One\u0007","","Two","Three","Four"],
            "program":{{"name":"{name}","size":10,"sha256":"{hash}","unpacked_size":20,"unpacked_sha256":"{hash}"}},"later":1}}"#
        )
    }

    #[test]
    fn a_good_file_is_read_and_a_wrong_one_is_not() {
        let hash = "AB".repeat(32);
        let own = Latest::read(file("1234", "nexis.exe.gz", &hash).as_bytes()).unwrap();
        assert_eq!((own.build, own.commit.as_str()), (1234, "c87e8f5b"));
        assert_eq!(own.news, ["One", "Two"]);
        assert_eq!(own.program.sha256, "ab".repeat(32));
        for (build, name, hash) in [
            ("0", "nexis.exe.gz", hash.as_str()),
            ("-1", "nexis.exe.gz", &hash),
            ("1", "../nexis.exe", &hash),
            ("1", "a/b", &hash),
            ("1", "", &hash),
            ("1", "nexis.exe.gz", "abc"),
        ] {
            let read = Latest::read(file(build, name, hash).as_bytes());
            assert!(matches!(read, Err(Error::Damaged)), "{build} {name}");
        }
        assert!(Latest::read(b"").is_err());
        assert!(Latest::read(b"<html>Not found</html>").is_err());
    }

    proptest! {
        #[test]
        fn any_bytes_are_no_reason_to_panic(bytes in proptest::collection::vec(any::<u8>(), 0..400)) {
            let _ = Latest::read(&bytes);
        }
    }
}
