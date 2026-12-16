//! The package itself: parts in their original order, their types, and the
//! zip they came from.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io::{Cursor, Read, Seek, Write};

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
}

/// An Open Packaging Convention package.
#[derive(Clone, Debug)]
pub struct Package {
    parts: Vec<Part>,
    /// Lowercased name to index in `parts`.
    index: HashMap<String, usize>,
    content_types: ContentTypes,
}

impl Package {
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
            if file.is_dir() {
                continue;
            }
            let raw = file.name()?.into_owned();
            if raw.ends_with('/') {
                continue;
            }
            let name = checked_name(&raw)?;
            let key = key(&name);
            if index.contains_key(&key) {
                return Err(Error::DuplicatePart(name));
            }

            let data = read_part(&mut file, &name, limits.max_part_size)?;
            total = total.saturating_add(data.len() as u64);
            if total > limits.max_total_size {
                return Err(Error::PackageTooLarge {
                    limit: limits.max_total_size,
                });
            }

            index.insert(key, parts.len());
            parts.push(Part {
                name,
                data,
                compression: compression(file.compression()),
                modified: file.last_modified().unwrap_or_default(),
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
        })
    }

    /// The bytes of a part, or `None` if it does not exist. Names compare
    /// ignoring ASCII case; the leading `/` is optional.
    pub fn part(&self, name: &str) -> Option<&[u8]> {
        let index = self.index.get(&key(name))?;
        Some(&self.parts[*index].data)
    }

    /// Every part name, with the leading `/`, in the order the file had them.
    pub fn part_names(&self) -> Vec<&str> {
        self.parts.iter().map(|part| part.name.as_str()).collect()
    }

    /// The MIME type of a part, from `Override` or from `Default`.
    pub fn content_type(&self, name: &str) -> Option<&str> {
        self.content_types.get(&key(name))
    }

    /// Adds a part or replaces its bytes and its type.
    pub fn set_part(
        &mut self,
        name: &str,
        content_type: &str,
        bytes: impl Into<Vec<u8>>,
    ) -> Result<(), Error> {
        let name = checked_name(name.trim_start_matches('/'))?;
        let bytes = bytes.into();
        let is_content_types = name.eq_ignore_ascii_case(content_types::PART_NAME);

        let index = match self.index.get(&key(&name)).copied() {
            Some(index) => {
                let part = &mut self.parts[index];
                part.data = bytes;
                part.name = name.clone();
                index
            }
            None => {
                self.parts.push(Part {
                    name: name.clone(),
                    data: bytes,
                    compression: CompressionMethod::default(),
                    modified: DateTime::default(),
                });
                self.index.insert(key(&name), self.parts.len() - 1);
                self.parts.len() - 1
            }
        };

        if is_content_types {
            self.content_types = ContentTypes::parse(&self.parts[index].data)?;
        } else {
            self.content_types.set(&name, content_type);
        }
        Ok(())
    }

    /// Removes a part and its content-type override. Returns whether it was
    /// there. `[Content_Types].xml` cannot be removed.
    pub fn remove_part(&mut self, name: &str) -> bool {
        let part_key = key(name);
        if part_key == key(content_types::PART_NAME) {
            return false;
        }
        let Some(index) = self.index.remove(&part_key) else {
            return false;
        };
        let removed = self.parts.remove(index);
        self.reindex();
        self.content_types.remove(&removed.name);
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

    /// Writes the package as a zip. `[Content_Types].xml` comes first; every
    /// other part keeps its bytes and its order.
    pub fn save(&self) -> Result<Vec<u8>, Error> {
        let content_types: Cow<'_, [u8]> = if self.content_types.is_dirty() {
            Cow::Owned(self.content_types.to_xml().into_bytes())
        } else {
            Cow::Borrowed(self.part(content_types::PART_NAME).unwrap_or(&[]))
        };

        let content_types_index = self.index.get(&key(content_types::PART_NAME)).copied();
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));

        match content_types_index {
            Some(index) => {
                let part = &self.parts[index];
                write_part(
                    &mut writer,
                    &part.name,
                    &content_types,
                    part.compression,
                    part.modified,
                )?;
            }
            None => write_part(
                &mut writer,
                content_types::PART_NAME,
                &content_types,
                CompressionMethod::default(),
                DateTime::default(),
            )?,
        }

        for (index, part) in self.parts.iter().enumerate() {
            if Some(index) == content_types_index {
                continue;
            }
            write_part(
                &mut writer,
                &part.name,
                &part.data,
                part.compression,
                part.modified,
            )?;
        }

        Ok(writer.finish()?.into_inner())
    }

    fn reindex(&mut self) {
        self.index.clear();
        for (index, part) in self.parts.iter().enumerate() {
            self.index.insert(key(&part.name), index);
        }
    }
}

fn write_part<W: Write + Seek>(
    writer: &mut ZipWriter<W>,
    name: &str,
    data: &[u8],
    compression: CompressionMethod,
    modified: DateTime,
) -> Result<(), Error> {
    let options = SimpleFileOptions::default()
        .compression_method(compression)
        .last_modified_time(modified);
    writer.start_file(name.trim_start_matches('/'), options)?;
    writer.write_all(data)?;
    Ok(())
}

fn key(name: &str) -> String {
    format!("/{}", name.trim_start_matches('/').to_ascii_lowercase())
}

/// Checks a part name from a file or from a caller and returns it absolute.
fn checked_name(raw: &str) -> Result<String, Error> {
    let bad = || Error::BadPartName(raw.to_string());
    if raw.is_empty() || raw.contains('\\') {
        return Err(bad());
    }
    if raw.chars().any(|c| c < ' ' || c == '\u{7f}') {
        return Err(bad());
    }
    let mut name = String::with_capacity(raw.len() + 1);
    name.push('/');
    for segment in raw.split('/') {
        if segment == ".." {
            return Err(bad());
        }
        if segment.is_empty() || segment == "." {
            continue;
        }
        name.push_str(segment);
        name.push('/');
    }
    name.pop();
    if name == "/" {
        return Err(bad());
    }
    Ok(name)
}

fn read_part<R: Read>(reader: &mut R, name: &str, limit: u64) -> Result<Vec<u8>, Error> {
    let mut data = Vec::new();
    let mut buffer = [0u8; 32 * 1024];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            return Ok(data);
        }
        if (data.len() as u64).saturating_add(read as u64) > limit {
            return Err(Error::PartTooLarge {
                name: name.to_string(),
                limit,
            });
        }
        data.extend_from_slice(&buffer[..read]);
    }
}

/// Only the two methods every writer of ours can produce.
fn compression(method: CompressionMethod) -> CompressionMethod {
    match method {
        CompressionMethod::Stored => CompressionMethod::Stored,
        _ => CompressionMethod::Deflated,
    }
}
