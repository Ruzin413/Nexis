//! Asking GitHub, and getting the program from there.

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use miniz_oxide::inflate::stream::{InflateState, inflate};
use miniz_oxide::{DataFormat, MZError, MZFlush, MZStatus};
use sha2::{Digest, Sha256};
use ureq::http::Uri;

use crate::latest::MAX_FILE;
use crate::{Error, Latest, Packed};

const FILE: &str = "latest.json";
const MAX_REDIRECTS: usize = 5;
/// What `gzip -n` writes before the packed bytes, and after them.
const GZIP_HEAD: usize = 10;

/// Where new versions come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// Ends with a slash.
    base: String,
    page: String,
    is_local: bool,
}

impl Source {
    /// The releases of `repo`, such as `somebody/nexis`, under the tag
    /// `channel`.
    pub fn github(repo: &str, channel: &str) -> Option<Self> {
        let fits = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
        let is_part = |part: &str| !part.is_empty() && part != ".." && part.chars().all(fits);
        let (owner, name) = repo.split_once('/')?;
        if ![owner, name, channel].into_iter().all(is_part) {
            return None;
        }
        Some(Self {
            base: format!("https://github.com/{repo}/releases/download/{channel}/"),
            page: format!("https://github.com/{repo}/releases/tag/{channel}"),
            is_local: false,
        })
    }

    /// For trying: a server on this PC, such as `http://127.0.0.1:8000/`, and
    /// no other.
    pub fn local(address: &str) -> Option<Self> {
        let port = address.strip_prefix("http://127.0.0.1:")?;
        let port: u16 = port.trim_end_matches('/').parse().ok()?;
        let base = format!("http://127.0.0.1:{port}/");
        Some(Self {
            page: base.clone(),
            base,
            is_local: true,
        })
    }

    /// The page to get the installer from by hand.
    pub fn page(&self) -> &str {
        &self.page
    }

    /// Whether an address is GitHub's own. A name such as `github.com.evil.org`
    /// is not, and neither is one with a user or a port.
    fn is_allowed(&self, uri: &Uri) -> bool {
        let Some(authority) = uri.authority() else {
            return false;
        };
        if self.is_local {
            return uri.scheme_str() == Some("http") && authority.host() == "127.0.0.1";
        }
        let host = authority.as_str().to_ascii_lowercase();
        uri.scheme_str() == Some("https")
            && (host == "github.com" || host.ends_with(".githubusercontent.com"))
    }

    fn agent(&self) -> ureq::Agent {
        let wait = Duration::from_secs(if self.is_local { 2 } else { 20 });
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .https_only(!self.is_local)
            .user_agent("Nexis")
            .timeout_resolve(Some(wait))
            .timeout_connect(Some(wait))
            .timeout_recv_response(Some(wait))
            .timeout_per_read(Some(wait))
            .build()
            .into()
    }

    /// Opens a file of the release, following GitHub to where it keeps it.
    fn open(&self, name: &str) -> Result<impl Read + use<>, Error> {
        let agent = self.agent();
        let mut address = format!("{}{name}", self.base);
        for _ in 0..=MAX_REDIRECTS {
            let uri: Uri = address.parse().map_err(|_| Error::Foreign)?;
            if !self.is_allowed(&uri) {
                return Err(Error::Foreign);
            }
            let answer = agent.get(&address).call().map_err(net_error)?;
            let status = answer.status().as_u16();
            match status {
                200 => return Ok(answer.into_body().into_reader()),
                301 | 302 | 303 | 307 | 308 => {
                    let to = answer.headers().get("location");
                    let to = to.and_then(|to| to.to_str().ok());
                    address = to.ok_or(Error::Server(status))?.to_owned();
                }
                404 => return Err(Error::NotThere),
                _ => return Err(Error::Server(status)),
            }
        }
        Err(Error::Server(310))
    }
}

fn net_error(error: ureq::Error) -> Error {
    match error {
        ureq::Error::StatusCode(status) => Error::Server(status),
        _ => Error::NoNetwork,
    }
}

/// The newest build, if it is newer than `own`.
pub fn check(source: &Source, own: u32) -> Result<Option<Latest>, Error> {
    let mut bytes = Vec::new();
    let file = source.open(FILE)?;
    let count = file.take(MAX_FILE + 1).read_to_end(&mut bytes);
    if count.map_err(|_| Error::NoNetwork)? as u64 > MAX_FILE {
        return Err(Error::Damaged);
    }
    let latest = Latest::read(&bytes)?;
    Ok(Some(latest).filter(|latest| latest.build > own))
}

fn hex(hash: impl IntoIterator<Item = u8>) -> String {
    hash.into_iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Gets the program and unpacks it into `folder`; returns its place there.
/// `progress` hears how many of the bytes to load are here, and says whether
/// to go on. Of a download that fails nothing is left.
pub fn download(
    source: &Source,
    program: &Packed,
    folder: &Path,
    progress: impl FnMut(u64) -> bool,
) -> Result<PathBuf, Error> {
    let to = folder.join(crate::exchange::NEW);
    let done = File::create(&to)
        .map_err(Error::from)
        .and_then(|file| fetch(source, program, file, progress));
    if let Err(error) = done {
        let _ = std::fs::remove_file(&to);
        return Err(error);
    }
    Ok(to)
}

fn fetch(
    source: &Source,
    program: &Packed,
    mut to: File,
    mut progress: impl FnMut(u64) -> bool,
) -> Result<(), Error> {
    let mut from = source.open(&program.name)?;
    let (mut packed, mut unpacked) = (Sha256::new(), Sha256::new());
    let (mut loaded, mut written) = (0u64, 0u64);
    let mut state = InflateState::new_boxed(DataFormat::Raw);
    let mut head: Vec<u8> = Vec::with_capacity(GZIP_HEAD);
    let mut is_done = false;
    let mut input = vec![0; 64 * 1024];
    let mut output = vec![0; 256 * 1024];
    loop {
        let count = from.read(&mut input).map_err(|_| Error::NoNetwork)?;
        if count == 0 {
            break;
        }
        loaded += count as u64;
        if loaded > program.size {
            return Err(Error::Damaged);
        }
        if !progress(loaded) {
            return Err(Error::Stopped);
        }
        let mut bytes = &input[..count];
        packed.update(bytes);
        if head.len() < GZIP_HEAD {
            let (own, rest) = bytes.split_at(bytes.len().min(GZIP_HEAD - head.len()));
            head.extend(own);
            bytes = rest;
            // Packed by "deflate", and no name or remark follows.
            if head.len() == GZIP_HEAD && head[..4] != [0x1F, 0x8B, 8, 0] {
                return Err(Error::Damaged);
            }
        }
        // What follows the end is a checksum of gzip; ours is better.
        while !is_done {
            let step = inflate(&mut state, bytes, &mut output, MZFlush::None);
            bytes = &bytes[step.bytes_consumed..];
            written += step.bytes_written as u64;
            if written > program.unpacked_size {
                return Err(Error::Damaged);
            }
            let part = &output[..step.bytes_written];
            unpacked.update(part);
            to.write_all(part)?;
            match step.status {
                Ok(MZStatus::StreamEnd) => is_done = true,
                // It asks for more bytes.
                Err(MZError::Buf) => break,
                Ok(_) if step.bytes_consumed == 0 && step.bytes_written == 0 => break,
                Ok(_) => {}
                Err(_) => return Err(Error::Damaged),
            }
        }
    }
    let is_whole = is_done
        && loaded == program.size
        && written == program.unpacked_size
        && hex(packed.finalize()) == program.sha256
        && hex(unpacked.finalize()) == program.unpacked_sha256;
    if !is_whole {
        return Err(Error::Damaged);
    }
    to.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_addresses_of_github_are_followed() {
        let own = Source::github("somebody/nexis", "nexis-main").unwrap();
        let asked = "https://github.com/somebody/nexis/releases/download/nexis-main/";
        assert_eq!(own.base, asked);
        let is_allowed = |address: &str| own.is_allowed(&address.parse().unwrap());
        assert!(is_allowed(asked));
        assert!(is_allowed(
            "https://release-assets.githubusercontent.com/a?b=c"
        ));
        assert!(is_allowed("https://objects.githubusercontent.com/a"));
        for foreign in [
            "http://github.com/a",
            "https://github.com.evil.org/a",
            "https://evil-githubusercontent.com/a",
            "https://github.com@evil.org/a",
            "https://github.com:8443/a",
            "https://evil.org/github.com",
            "http://127.0.0.1:80/a",
            "/a",
        ] {
            assert!(!is_allowed(foreign), "{foreign}");
        }
    }

    #[test]
    fn a_source_is_github_or_this_pc() {
        for odd in ["nexis", "a/b/c", "../x", "a/", "a b/c"] {
            assert_eq!(Source::github(odd, "nexis-main"), None, "{odd}");
        }
        assert_eq!(Source::github("a/b", ""), None);
        assert!(Source::local("http://127.0.0.1:8000/").is_some());
        for odd in [
            "http://127.0.0.1/",
            "http://127.0.0.1:99999/",
            "http://127.0.0.1:80@evil.org/",
            "http://localhost:80/",
            "https://evil.org/",
        ] {
            assert_eq!(Source::local(odd), None, "{odd}");
        }
    }
}
