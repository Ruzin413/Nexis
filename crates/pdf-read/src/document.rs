//! Opens a file and gives access to its objects and pages.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::filter::{self, Decoded};
use crate::object::{Dict, Object, Source, Stream};
use crate::parse::{Parser, find};
use crate::security::Security;
use crate::xref::{self, Entries, Entry};
use crate::{Error, Limits};

/// Longest chain of references followed to reach one object.
const MAX_CHAIN: usize = 16;

/// An open file. A clone shares the file with the original and is cheap to
/// make, so a program can clone the document, change the clone and keep the
/// original to undo the change.
#[derive(Clone)]
pub struct Document {
    data: Arc<Vec<u8>>,
    entries: Arc<Entries>,
    trailer: Dict,
    limits: Limits,
    object_streams: Arc<Mutex<ObjectStreams>>,
    pages: Vec<PageNode>,
    security: Option<Arc<Security>>,
    /// Whether the objects had to be looked for.
    rebuilt: bool,
    /// Objects that differ from those in the file.
    changed: BTreeMap<u32, Object>,
    /// The next free object number. All clones share it, so that a number
    /// never stands for two things.
    next_number: Arc<AtomicU32>,
}

#[derive(Default)]
struct ObjectStreams {
    /// `None` for streams that cannot be read.
    streams: HashMap<u32, Option<Arc<ObjectStream>>>,
    bytes: usize,
}

struct ObjectStream {
    data: Vec<u8>,
    /// Where each object lies in `data`.
    objects: HashMap<u32, (usize, usize)>,
}

#[derive(Clone)]
pub(crate) struct PageNode {
    /// A reference or, against the rules, the dictionary itself.
    pub object: Object,
    pub inherited: Inherited,
}

#[derive(Clone, Default)]
pub(crate) struct Inherited {
    pub values: [Option<Arc<Object>>; 4],
}

pub(crate) const INHERITED: [&str; 4] = ["Resources", "MediaBox", "CropBox", "Rotate"];

/// A rectangle in PDF units, with `x0 <= x1` and `y0 <= y1`. Y grows upwards.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl Rect {
    pub fn width(&self) -> f64 {
        self.x1 - self.x0
    }

    pub fn height(&self) -> f64 {
        self.y1 - self.y0
    }

    pub(crate) fn intersection(&self, other: &Rect) -> Option<Rect> {
        let rect = Rect {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        };
        (rect.width() > 0.0 && rect.height() > 0.0).then_some(rect)
    }
}

/// What the owner of a file allows its users.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Permissions {
    pub print: bool,
    /// Change the content of pages.
    pub change: bool,
    /// Copy text and pictures.
    pub copy: bool,
    /// Add and change notes and other annotations.
    pub annotate: bool,
    pub fill_forms: bool,
    /// Insert, delete and turn pages.
    pub assemble: bool,
}

/// One page with its inherited attributes filled in.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub dict: Dict,
    pub resources: Dict,
    pub media_box: Rect,
    /// The visible part, inside `media_box`.
    pub crop_box: Rect,
    /// Clockwise rotation for display: 0, 90, 180 or 270.
    pub rotation: u16,
}

impl Document {
    pub fn open(data: Vec<u8>) -> Result<Self, Error> {
        Self::open_with(data, Limits::default())
    }

    /// Opens a file that is not protected, or that opens without a password.
    /// Of others it gives [`Error::Encrypted`].
    pub fn open_with(data: Vec<u8>, limits: Limits) -> Result<Self, Error> {
        Self::open_protected(data, limits, "")
    }

    /// Opens a file with the password of its user or its owner. A wrong one
    /// gives [`Error::Encrypted`].
    pub fn open_protected(
        mut data: Vec<u8>,
        limits: Limits,
        password: &str,
    ) -> Result<Self, Error> {
        let head = &data[..data.len().min(1024)];
        let start = find(head, b"%PDF-", 0).ok_or(Error::NotPdf)?;
        let mut loaded = None;
        if start > 0 {
            // Positions count from the header or from the start of the file.
            loaded = usable(xref::load(&data, &limits));
            if loaded.is_none() {
                data.drain(..start);
            }
        }
        if loaded.is_none() {
            loaded = usable(xref::load(&data, &limits));
        }
        let rebuilt = loaded.is_none();
        let (entries, trailer) = match loaded {
            Some(loaded) => loaded,
            None => xref::rebuild(&data, &limits)?,
        };
        let mut document = Self {
            data: Arc::new(data),
            entries: Arc::default(),
            trailer,
            limits,
            object_streams: Arc::default(),
            pages: Vec::new(),
            security: None,
            rebuilt,
            changed: BTreeMap::new(),
            next_number: Arc::default(),
        };
        document.set_entries(entries);
        document.unlock(password)?;
        if !rebuilt && !document.has_catalog() {
            let (entries, trailer) = xref::rebuild(&document.data, &limits)?;
            document.set_entries(entries);
            document.trailer = trailer;
            document.rebuilt = true;
            document.object_streams = Arc::default();
            document.security = None;
            document.unlock(password)?;
        }
        if !document.has_catalog() {
            document.find_catalog()?;
        }
        document.pages = document.read_pages()?;
        Ok(document)
    }

    fn set_entries(&mut self, entries: Entries) {
        let size = self.trailer.get("Size").and_then(Object::as_int);
        let size = size.unwrap_or(1).clamp(1, xref::MAX_NUMBER.into()) as u32;
        let highest = entries.keys().max().map_or(0, |highest| highest + 1);
        self.next_number = Arc::new(AtomicU32::new(size.max(highest)));
        self.entries = Arc::new(entries);
    }

    fn unlock(&mut self, password: &str) -> Result<(), Error> {
        let mut dict = match self.lookup(&self.trailer, "Encrypt")? {
            Object::Dict(dict) => dict,
            Object::Null => return Ok(()),
            _ => return Err(Error::Damaged("wrong encryption dictionary")),
        };
        for (_, value) in &mut dict.entries {
            *value = self.resolve(value)?;
        }
        let id = self.lookup(&self.trailer, "ID")?;
        let id = id.as_array().and_then(<[Object]>::first).cloned();
        let id = self.resolve(&id.unwrap_or(Object::Null))?;
        let id = id.as_string().unwrap_or_default();
        self.security = Some(Arc::new(Security::open(&dict, id, password)?));
        // What was read so far was read without the key.
        self.object_streams = Arc::default();
        Ok(())
    }

    /// What the owner of a protected file allows. All is allowed in others.
    pub fn permissions(&self) -> Permissions {
        let allows = |bit: u32| {
            self.security
                .as_ref()
                .is_none_or(|s| s.is_owner || s.permissions >> (bit - 1) & 1 == 1)
        };
        Permissions {
            print: allows(3),
            change: allows(4),
            copy: allows(5),
            annotate: allows(6),
            fill_forms: allows(6) || allows(9),
            assemble: allows(4) || allows(11),
        }
    }

    pub(crate) fn data(&self) -> &[u8] {
        &self.data
    }

    pub(crate) fn shared_data(&self) -> Arc<Vec<u8>> {
        self.data.clone()
    }

    pub(crate) fn set_trailer(&mut self, key: &str, value: Object) {
        self.trailer.set(key, value);
    }

    /// Whether both are versions of one file as it was opened.
    pub(crate) fn has_same_file(&self, other: &Document) -> bool {
        Arc::ptr_eq(&self.data, &other.data)
    }

    pub(crate) fn changed(&self) -> &BTreeMap<u32, Object> {
        &self.changed
    }

    pub fn is_changed(&self) -> bool {
        !self.changed.is_empty()
    }

    /// Whether the end of the file is missing, as after a download that broke
    /// off, so that pages may be missing too.
    pub fn is_cut_off(&self) -> bool {
        let end = &self.data[self.data.len().saturating_sub(4096)..];
        self.rebuilt && find(end, b"%%EOF", 0).is_none()
    }

    pub(crate) fn was_rebuilt(&self) -> bool {
        self.rebuilt
    }

    pub(crate) fn security(&self) -> Option<&Security> {
        self.security.as_deref()
    }

    pub(crate) fn entry(&self, number: u32) -> Option<Entry> {
        self.entries.get(&number).copied()
    }

    pub(crate) fn generation(&self, number: u32) -> u32 {
        match self.entry(number) {
            Some(Entry::InFile { start, .. }) => xref::generation(&self.data, start),
            _ => 0,
        }
    }

    pub(crate) fn new_number(&self) -> u32 {
        self.next_number.fetch_add(1, Ordering::Relaxed)
    }

    /// Adds an object and gives a reference to it.
    pub(crate) fn add(&mut self, object: Object) -> Object {
        let number = self.new_number();
        self.changed.insert(number, object);
        Object::reference(number)
    }

    pub(crate) fn replace(&mut self, number: u32, object: Object) {
        self.changed.insert(number, object);
    }

    pub(crate) fn pages(&self) -> &[PageNode] {
        &self.pages
    }

    pub(crate) fn pages_mut(&mut self) -> &mut Vec<PageNode> {
        &mut self.pages
    }

    fn has_catalog(&self) -> bool {
        self.lookup(&self.trailer, "Root").is_ok_and(|root| {
            root.as_dict()
                .is_some_and(|root| matches!(self.lookup(root, "Pages"), Ok(Object::Dict(_))))
        })
    }

    fn find_catalog(&mut self) -> Result<(), Error> {
        for number in self.numbers() {
            if let Ok(Object::Dict(dict)) = self.object(number)
                && dict.is_type("Catalog")
            {
                let root = (b"Root".to_vec(), Object::Dict(dict));
                self.trailer.entries.push(root);
                return Ok(());
            }
        }
        Err(Error::Damaged("the document catalog is missing"))
    }

    /// The trailer dictionary.
    pub fn trailer(&self) -> &Dict {
        &self.trailer
    }

    /// The document catalog.
    pub fn catalog(&self) -> Result<Dict, Error> {
        match self.lookup(&self.trailer, "Root")? {
            Object::Dict(dict) => Ok(dict),
            _ => Err(Error::Damaged("the document catalog is missing")),
        }
    }

    /// The numbers of all objects in use, in order.
    pub fn numbers(&self) -> Vec<u32> {
        let used = self.entries.iter().filter(|(_, e)| **e != Entry::Free);
        let mut numbers: Vec<u32> = used.map(|(number, _)| *number).collect();
        numbers.extend(self.changed.keys());
        numbers.sort_unstable();
        numbers.dedup();
        numbers
    }

    /// Reads an object. A missing object is null, as the format demands.
    pub fn object(&self, number: u32) -> Result<Object, Error> {
        self.load(number, 0)
    }

    /// Follows references until an object is reached.
    pub fn resolve(&self, object: &Object) -> Result<Object, Error> {
        self.resolve_at(object, 0)
    }

    /// The resolved value of `key`, or null.
    pub fn lookup(&self, dict: &Dict, key: &str) -> Result<Object, Error> {
        dict.get(key)
            .map_or(Ok(Object::Null), |value| self.resolve(value))
    }

    fn resolve_at(&self, object: &Object, mut depth: usize) -> Result<Object, Error> {
        let Object::Reference(reference) = object else {
            return Ok(object.clone());
        };
        let mut number = reference.number;
        loop {
            match self.load(number, depth)? {
                Object::Reference(next) => number = next.number,
                object => return Ok(object),
            }
            depth += 1;
        }
    }

    /// `depth` counts the objects that wait for this one.
    fn load(&self, number: u32, depth: usize) -> Result<Object, Error> {
        if depth > MAX_CHAIN {
            return Err(Error::Damaged("references go around in circles"));
        }
        if let Some(object) = self.changed.get(&number) {
            return Ok(object.clone());
        }
        match self.entries.get(&number) {
            None | Some(Entry::Free) => Ok(Object::Null),
            Some(&Entry::InFile { start, end }) => {
                let mut object = xref::read_object(&self.data, start, end, |length| {
                    self.resolve_at(length, depth + 1).ok()?.as_int()
                })?;
                if let Some(security) = &self.security {
                    let generation = xref::generation(&self.data, start);
                    security.open_object(&mut object, number, generation);
                }
                Ok(object)
            }
            Some(&Entry::InStream { stream }) => {
                let stream = self.object_stream(stream, depth + 1)?;
                match stream.objects.get(&number) {
                    Some(&(start, end)) => Parser::new(&stream.data[..end], start).object(),
                    None => Ok(Object::Null),
                }
            }
        }
    }

    fn cache(&self) -> MutexGuard<'_, ObjectStreams> {
        let cache = self.object_streams.lock();
        cache.unwrap_or_else(PoisonError::into_inner)
    }

    fn object_stream(&self, number: u32, depth: usize) -> Result<Arc<ObjectStream>, Error> {
        const DAMAGED: Error = Error::Damaged("an object stream cannot be read");
        if let Some(cached) = self.cache().streams.get(&number) {
            return cached.clone().ok_or(DAMAGED);
        }
        // Reading the stream may read others, so the cache is not locked here.
        let result = self.read_object_stream(number, depth);
        let mut cache = self.cache();
        cache.streams.insert(number, result.as_ref().ok().cloned());
        if let Ok(stream) = &result {
            cache.bytes += stream.data.len();
        }
        result
    }

    fn read_object_stream(&self, number: u32, depth: usize) -> Result<Arc<ObjectStream>, Error> {
        // Object streams cannot lie in one another.
        let Some(Entry::InFile { .. }) = self.entries.get(&number) else {
            return Err(Error::Damaged("an object stream is missing"));
        };
        let Object::Stream(stream) = self.load(number, depth)? else {
            return Err(Error::Damaged("an object stream is missing"));
        };
        let left = self.limits.object_stream_bytes;
        let left = left.saturating_sub(self.cache().bytes);
        let data = self.decode_data(&stream, left, depth + 1)?;
        let mut dict = stream.dict;
        for (_, value) in &mut dict.entries {
            if let Object::Reference(_) = value {
                *value = self.resolve_at(value, depth + 1)?;
            }
        }
        let index = xref::object_stream_index(&dict, &data);
        let mut starts: Vec<usize> = index.iter().map(|(_, start)| *start).collect();
        starts.sort_unstable();
        let mut objects = HashMap::new();
        for (number, start) in index {
            let next = starts.partition_point(|&other| other <= start);
            let end = starts.get(next).copied().unwrap_or(data.len());
            objects.entry(number).or_insert((start, end));
        }
        Ok(Arc::new(ObjectStream { data, objects }))
    }

    /// Runs the filters of a stream.
    pub fn decode(&self, stream: &Stream) -> Result<Decoded, Error> {
        self.decode_at(stream, self.limits.decoded_bytes, 0)
    }

    pub(crate) fn decode_at(
        &self,
        stream: &Stream,
        limit: usize,
        depth: usize,
    ) -> Result<Decoded, Error> {
        let data = self.raw(stream);
        let filters = xref::filters(&stream.dict, "Filter", "DecodeParms", |object| {
            self.resolve_at(object, depth)
        })?;
        filter::decode(&data, filters, limit)
    }

    /// The data of a stream as its filters gave it.
    pub(crate) fn raw<'a>(&'a self, stream: &'a Stream) -> Cow<'a, [u8]> {
        let end = stream.offset.saturating_add(stream.length);
        let all = match &stream.source {
            Source::Memory(data) => data,
            _ => &self.data,
        };
        let data = all.get(stream.offset..end).unwrap_or_default();
        match (&self.security, &stream.source) {
            (Some(security), Source::Protected { .. }) => {
                security.decrypt_stream(stream, data).into()
            }
            _ => data.into(),
        }
    }

    /// Decodes a stream that must not be an image, to at most `limit` bytes.
    pub(crate) fn decode_data(
        &self,
        stream: &Stream,
        limit: usize,
        depth: usize,
    ) -> Result<Vec<u8>, Error> {
        match self.decode_at(stream, limit, depth)? {
            Decoded::Data(data) => Ok(data),
            Decoded::Image { .. } => Err(Error::Damaged("an image where data was expected")),
        }
    }

    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    fn read_pages(&self) -> Result<Vec<PageNode>, Error> {
        let mut pages = Vec::new();
        let mut known_leaves = HashSet::new();
        let mut visited = HashSet::new();
        let root = self.catalog()?;
        let root = root.get("Pages").cloned().unwrap_or(Object::Null);
        let mut waiting = vec![(root, Inherited::default())];
        while let Some((object, mut inherited)) = waiting.pop() {
            let number = object.as_reference().map(|reference| reference.number);
            if number.is_none_or(|number| !known_leaves.contains(&number)) {
                let mut dict = match self.resolve(&object) {
                    Ok(Object::Dict(dict)) => dict,
                    Err(error @ Error::LimitExceeded(_)) => return Err(error),
                    _ => continue,
                };
                let kids = self.lookup(&dict, "Kids").unwrap_or(Object::Null);
                if let Object::Array(kids) = kids {
                    if number.is_some_and(|number| !visited.insert(number)) {
                        continue;
                    }
                    for (key, value) in dict.entries.drain(..) {
                        let slot = INHERITED.iter().position(|name| name.as_bytes() == key);
                        if let Some(slot) = slot {
                            inherited.values[slot] = Some(Arc::new(value));
                        }
                    }
                    let kids = kids.into_iter().rev().map(|kid| (kid, inherited.clone()));
                    waiting.extend(kids);
                    continue;
                }
                if dict.is_type("Pages") {
                    continue;
                }
                known_leaves.extend(number);
            }
            if pages.len() >= self.limits.pages {
                return Err(Error::LimitExceeded("it has too many pages"));
            }
            pages.push(PageNode { object, inherited });
        }
        if pages.is_empty() {
            for number in self.numbers() {
                if let Ok(Object::Dict(dict)) = self.object(number)
                    && dict.is_type("Page")
                    && pages.len() < self.limits.pages
                {
                    pages.push(PageNode {
                        object: Object::Dict(dict),
                        inherited: Inherited::default(),
                    });
                }
            }
        }
        Ok(pages)
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// The page at `index`, counted from 0.
    pub fn page(&self, index: usize) -> Result<Page, Error> {
        let node = self.pages.get(index).ok_or(Error::NoSuchPage(index))?;
        let Object::Dict(dict) = self.resolve(&node.object)? else {
            return Err(Error::Damaged("a page is missing"));
        };
        let value = |slot: usize| -> Object {
            let own = self.lookup(&dict, INHERITED[slot]).unwrap_or(Object::Null);
            match (&own, &node.inherited.values[slot]) {
                (Object::Null, Some(value)) => self.resolve(value).unwrap_or(Object::Null),
                _ => own,
            }
        };
        let resources = match value(0) {
            Object::Dict(resources) => resources,
            _ => Dict::default(),
        };
        // US Letter, which other readers fall back to as well.
        let letter = Rect {
            x0: 0.0,
            y0: 0.0,
            x1: 612.0,
            y1: 792.0,
        };
        let media_box = self.rect(&value(1)).unwrap_or(letter);
        let crop_box = self
            .rect(&value(2))
            .and_then(|crop| crop.intersection(&media_box))
            .unwrap_or(media_box);
        let rotation = value(3).as_int().unwrap_or(0).rem_euclid(360);
        Ok(Page {
            resources,
            media_box,
            crop_box,
            rotation: if rotation % 90 == 0 {
                rotation as u16
            } else {
                0
            },
            dict,
        })
    }

    pub(crate) fn rect(&self, object: &Object) -> Option<Rect> {
        let &[a, b, c, d] = self.numbers_of(object, 4)?.as_slice() else {
            return None;
        };
        let rect = Rect {
            x0: a.min(c),
            y0: b.min(d),
            x1: a.max(c),
            y1: b.max(d),
        };
        (rect.width() > 0.0 && rect.height() > 0.0).then_some(rect)
    }

    /// The first `count` numbers of an array, or `None` when there are fewer.
    pub(crate) fn numbers_of(&self, object: &Object, count: usize) -> Option<Vec<f64>> {
        let items = object.as_array()?.get(..count)?;
        items
            .iter()
            .map(|item| self.resolve(item).ok()?.as_number())
            .collect()
    }

    /// The decoded content stream of a page. Several streams are joined with
    /// line breaks; unreadable ones are left out.
    pub fn page_content(&self, page: &Page) -> Result<Vec<u8>, Error> {
        let parts = match self.lookup(&page.dict, "Contents")? {
            Object::Array(parts) => parts,
            other => vec![other],
        };
        let mut content = Vec::new();
        for part in &parts {
            let Ok(Object::Stream(stream)) = self.resolve(part) else {
                continue;
            };
            let left = self.limits.decoded_bytes.saturating_sub(content.len() + 1);
            match self.decode_data(&stream, left, 0) {
                Ok(data) => content.extend(data),
                Err(error @ Error::LimitExceeded(_)) => return Err(error),
                Err(_) => {}
            }
            content.push(b'\n');
        }
        Ok(content)
    }
}

fn usable(loaded: Result<(Entries, Dict), Error>) -> Option<(Entries, Dict)> {
    loaded
        .ok()
        .filter(|(_, trailer)| trailer.get("Root").is_some())
}

/// Decodes a text string such as a title: UTF-16 or UTF-8 with a byte order
/// mark, else PDFDocEncoding.
pub fn text_string(bytes: &[u8]) -> String {
    let utf16 = |bytes: &[u8], unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes.as_chunks().0.iter().map(|&pair| unit(pair)).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes),
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => bytes.iter().map(|&byte| pdf_doc_char(byte)).collect(),
    }
}

fn pdf_doc_char(byte: u8) -> char {
    const LOW: [char; 8] = ['˘', 'ˇ', 'ˆ', '˙', '˝', '˛', '˚', '˜'];
    const HIGH: [char; 33] = [
        '•', '†', '‡', '…', '—', '–', 'ƒ', '⁄', '‹', '›', '−', '‰', '„', '“', '”', '‘', '’', '‚',
        '™', 'ﬁ', 'ﬂ', 'Ł', 'Œ', 'Š', 'Ÿ', 'Ž', 'ı', 'ł', 'œ', 'š', 'ž', '\u{FFFD}', '€',
    ];
    match byte {
        0x18..=0x1F => LOW[usize::from(byte - 0x18)],
        0x80..=0xA0 => HIGH[usize::from(byte - 0x80)],
        _ => byte as char,
    }
}
