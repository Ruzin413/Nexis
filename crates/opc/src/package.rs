//! The package itself: parts in their original order, their types, and the
//! zip they came from.

use std::collections::HashMap;
use std::io::{Cursor, Read, Seek, Write};
use std::sync::Arc;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

use crate::Error;
use crate::content_types::{self, ContentTypes};
use crate::rels::{self, Relationship, RelsFile};

/// Size limits applied while opening a package, so that a hostile file cannot
/// exhaust memory. Limits count bytes that actually decompress, not the sizes
/// the zip headers claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Uncompressed bytes over all parts.
    pub max_total_size: u64,
    /// Uncompressed bytes in one part.
    pub max_part_size: u64,
    /// Entries in the archive, including directories.
    pub max_entries: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_total_size: 1 << 30,
            max_part_size: 256 << 20,
            max_entries: 10_000,
        }
    }
}

#[derive(Clone, Debug)]
struct Part {
    /// Absolute, with the leading `/`, in the case the file used.
    name: String,
    data: Vec<u8>,
    compression: CompressionMethod,
    modified: DateTime,
    /// Index of the entry in the original zip while the part is unchanged.
    /// Such a part is copied raw on save: same compressed bytes, same header.
    source: Option<usize>,
}

/// An Open Packaging Convention package.
#[derive(Clone, Debug)]
pub struct Package {
    parts: Vec<Part>,
    /// [`key`] of the name to index in `parts`.
    index: HashMap<String, usize>,
    content_types: ContentTypes,
    /// The zip the package was opened from.
    original: Option<Arc<[u8]>>,
}

impl Default for Package {
    fn default() -> Self {
        Package::new()
    }
}

impl Package {
    /// An empty package with only `/[Content_Types].xml`, which maps `rels`
    /// and `xml` by default.
    pub fn new() -> Package {
        let content_types = ContentTypes::new();
        let mut package = Package {
            parts: Vec::new(),
            index: HashMap::new(),
            content_types,
            original: None,
        };
        package.push_part(Part {
            name: content_types::PART_NAME.to_string(),
            data: package.content_types.to_xml().into_bytes(),
            compression: CompressionMethod::Deflated,
            modified: DateTime::default(),
            source: None,
        });
        package
    }

    /// Opens a package with [`Limits::default`].
    pub fn open(bytes: &[u8]) -> Result<Package, Error> {
        Package::open_with_limits(bytes, Limits::default())
    }

    /// Opens a package, refusing one that breaks `limits`.
    pub fn open_with_limits(bytes: &[u8], limits: Limits) -> Result<Package, Error> {
        let mut archive = ZipArchive::new(Cursor::new(bytes))?;
        if archive.len() > limits.max_entries {
            return Err(Error::TooManyEntries {
                limit: limits.max_entries,
            });
        }

        let mut parts = Vec::with_capacity(archive.len());
        let mut index = HashMap::with_capacity(archive.len());
        let mut total: u64 = 0;

        for number in 0..archive.len() {
            let mut file = archive.by_index(number)?;
            let raw = file.name()?.into_owned();
            if file.is_dir() || raw.ends_with('/') {
                continue;
            }
            let name = checked_name(raw.strip_prefix('/').unwrap_or(&raw))?;
            let key = key(&name);
            if index.contains_key(&key) {
                return Err(Error::DuplicatePart(name));
            }

            let data = read_part(&mut file, &name, limits, total)?;
            total += data.len() as u64;

            index.insert(key, parts.len());
            parts.push(Part {
                name,
                data,
                compression: compression(file.compression()),
                modified: file.last_modified().unwrap_or_default(),
                source: Some(number),
            });
        }

        let Some(content_types_index) = index.get(&key(content_types::PART_NAME)).copied() else {
            return Err(Error::MissingContentTypes);
        };
        let content_types = ContentTypes::parse(&parts[content_types_index].data)?;

        Ok(Package {
            parts,
            index,
            content_types,
            original: Some(Arc::from(bytes)),
        })
    }

    /// The bytes of a part, or `None` if it does not exist. Names compare
    /// ignoring case and percent-encoding; the leading `/` is optional.
    pub fn part(&self, name: &str) -> Option<&[u8]> {
        let index = self.index.get(&key(name))?;
        Some(&self.parts[*index].data)
    }

    /// Every part name, with the leading `/`, in the order the file had them.
    /// Parts added later come last.
    pub fn part_names(&self) -> Vec<&str> {
        self.parts.iter().map(|part| part.name.as_str()).collect()
    }

    /// The MIME type of a part, from `Override` or from `Default`.
    pub fn content_type(&self, name: &str) -> Option<&str> {
        self.content_types.get(&key(name))
    }

    /// Adds a part or replaces its bytes and its type. A replaced part keeps
    /// its place, its name's spelling and its compression.
    pub fn set_part(
        &mut self,
        name: &str,
        content_type: &str,
        bytes: impl Into<Vec<u8>>,
    ) -> Result<(), Error> {
        let name = checked_name(name.strip_prefix('/').unwrap_or(name))?;
        let bytes = bytes.into();
        if key(&name) == key(content_types::PART_NAME) {
            self.content_types = ContentTypes::parse(&bytes)?;
            self.replace_data(&name, bytes);
            return Ok(());
        }

        self.replace_data(&name, bytes);
        if self.content_types.set(&key(&name), &name, content_type) {
            self.sync_content_types();
        }
        Ok(())
    }

    /// Removes a part and its content-type override. Returns whether it was
    /// there. `[Content_Types].xml` cannot be removed. The part's own
    /// relationship part and relationships pointing at it are the caller's
    /// business.
    pub fn remove_part(&mut self, name: &str) -> bool {
        let part_key = key(name);
        if part_key == key(content_types::PART_NAME) {
            return false;
        }
        let Some(index) = self.index.remove(&part_key) else {
            return false;
        };
        self.parts.remove(index);
        self.reindex();
        if self.content_types.remove(&part_key) {
            self.sync_content_types();
        }
        true
    }

    /// The relationships of a part, or of the package when `source` is `None`.
    /// A source without a relationship file has none.
    pub fn relationships(&self, source: Option<&str>) -> Result<Vec<Relationship>, Error> {
        let part_name = rels::rels_part_name(source);
        match self.part(&part_name) {
            Some(bytes) => Ok(RelsFile::parse(bytes, &part_name)?.relationships()),
            None => Ok(Vec::new()),
        }
    }

    /// An Id of the form `rIdN` that `source` does not use yet.
    pub fn unused_relationship_id(&self, source: Option<&str>) -> Result<String, Error> {
        let used = self.relationships(source)?;
        let mut n = used.len() + 1;
        loop {
            let id = format!("rId{n}");
            if !used.iter().any(|r| r.id == id) {
                return Ok(id);
            }
            n += 1;
        }
    }

    /// Adds a relationship, creating its relationship part when needed.
    pub fn add_relationship(
        &mut self,
        source: Option<&str>,
        relationship: Relationship,
    ) -> Result<(), Error> {
        let part_name = rels::rels_part_name(source);
        let mut file = match self.part(&part_name) {
            Some(bytes) => RelsFile::parse(bytes, &part_name)?,
            None => RelsFile::default(),
        };
        file.push(relationship)?;
        self.set_part(&part_name, rels::CONTENT_TYPE, file.to_xml().into_bytes())
    }

    /// Removes a relationship by Id. Returns whether it was there.
    pub fn remove_relationship(&mut self, source: Option<&str>, id: &str) -> Result<bool, Error> {
        let part_name = rels::rels_part_name(source);
        let Some(bytes) = self.part(&part_name) else {
            return Ok(false);
        };
        let mut file = RelsFile::parse(bytes, &part_name)?;
        if !file.remove(id) {
            return Ok(false);
        }
        self.set_part(&part_name, rels::CONTENT_TYPE, file.to_xml().into_bytes())?;
        Ok(true)
    }

    /// Writes the package as a zip, every part in its place. Unchanged parts
    /// are copied from the original zip without recompressing them.
    pub fn save(&self) -> Result<Vec<u8>, Error> {
        let mut original = match &self.original {
            Some(bytes) => Some(ZipArchive::new(Cursor::new(&bytes[..]))?),
            None => None,
        };
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for part in &self.parts {
            if let (Some(number), Some(archive)) = (part.source, original.as_mut()) {
                writer.raw_copy_file(archive.by_index_raw(number)?)?;
            } else {
                write_part(&mut writer, part)?;
            }
        }
        Ok(writer.finish()?.into_inner())
    }

    fn replace_data(&mut self, name: &str, data: Vec<u8>) {
        match self.index.get(&key(name)).copied() {
            Some(index) => {
                let part = &mut self.parts[index];
                part.data = data;
                part.source = None;
            }
            None => self.push_part(Part {
                name: name.to_string(),
                data,
                compression: CompressionMethod::Deflated,
                modified: DateTime::default(),
                source: None,
            }),
        }
    }

    fn push_part(&mut self, part: Part) {
        self.index.insert(key(&part.name), self.parts.len());
        self.parts.push(part);
    }

    /// Writes the content-type model into its part after it changed.
    fn sync_content_types(&mut self) {
        let xml = self.content_types.to_xml().into_bytes();
        self.replace_data(content_types::PART_NAME, xml);
    }

    fn reindex(&mut self) {
        self.index.clear();
        for (index, part) in self.parts.iter().enumerate() {
            self.index.insert(key(&part.name), index);
        }
    }
}

fn write_part<W: Write + Seek>(writer: &mut ZipWriter<W>, part: &Part) -> Result<(), Error> {
    let options = SimpleFileOptions::default()
        .compression_method(part.compression)
        .last_modified_time(part.modified);
    writer.start_file(part.name.trim_start_matches('/'), options)?;
    writer.write_all(&part.data)?;
    Ok(())
}

/// How part names compare: OPC names are equal ignoring case, and `%XX`
/// escapes name the same characters as the characters themselves.
pub(crate) fn key(name: &str) -> String {
    let name = name.strip_prefix('/').unwrap_or(name);
    let decoded = rels::percent_decode(name).unwrap_or_else(|_| name.to_string());
    format!("/{}", decoded.to_lowercase())
}

/// Checks a part name without its leading `/` and returns it absolute.
/// Empty, `.` and `..` segments, backslashes and control characters are
/// refused rather than repaired, so the name is kept as the file spelled it.
fn checked_name(raw: &str) -> Result<String, Error> {
    let bad = || Error::BadPartName(raw.to_string());
    if raw.contains('\\') || raw.chars().any(char::is_control) {
        return Err(bad());
    }
    if raw
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
    {
        return Err(bad());
    }
    Ok(format!("/{raw}"))
}

/// Reads until the end of the entry, counting the bytes that really come
/// out, whatever the header claims.
fn read_part<R: Read>(
    reader: &mut R,
    name: &str,
    limits: Limits,
    total_before: u64,
) -> Result<Vec<u8>, Error> {
    let mut data = Vec::new();
    let mut buffer = [0u8; 32 * 1024];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            return Ok(data);
        }
        let size = data.len() as u64 + read as u64;
        if size > limits.max_part_size {
            return Err(Error::PartTooLarge {
                name: name.to_string(),
                limit: limits.max_part_size,
            });
        }
        if total_before.saturating_add(size) > limits.max_total_size {
            return Err(Error::PackageTooLarge {
                limit: limits.max_total_size,
            });
        }
        data.extend_from_slice(&buffer[..read]);
    }
}

/// Only the two methods every writer of ours can produce. Used for a part
/// that is rewritten.
fn compression(method: CompressionMethod) -> CompressionMethod {
    match method {
        CompressionMethod::Stored => CompressionMethod::Stored,
        _ => CompressionMethod::Deflated,
    }
}
