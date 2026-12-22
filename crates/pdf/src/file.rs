//! Collects indirect objects and writes a complete PDF 1.7 file.

use crate::Error;
use crate::object::{Object, pack, write_object, write_stream};
use crate::protect::Lock;

/// Objects that share one object stream. A reader unpacks all to get one.
const GROUP: usize = 200;

/// A set of numbered indirect objects (1-based) plus the optional Info
/// dictionary reference.
#[derive(Debug, Default)]
pub struct PdfFile {
    objects: Vec<Object>,
    info: Option<u32>,
}

impl PdfFile {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an object and returns its 1-based object number.
    pub fn add_object(&mut self, object: Object) -> u32 {
        self.objects.push(object);
        self.objects.len() as u32
    }

    /// Replaces an object, used for reserved forward references such as the
    /// page tree node.
    pub fn set_object(&mut self, number: u32, object: Object) -> Result<(), Error> {
        let Some(index) = number.checked_sub(1) else {
            return Err(Error::InvalidObjectNumber(number));
        };
        let Some(slot) = self.objects.get_mut(index as usize) else {
            return Err(Error::InvalidObjectNumber(number));
        };
        *slot = object;
        Ok(())
    }

    pub fn set_info(&mut self, number: u32) {
        self.info = Some(number);
    }

    /// Writes the header, body, cross-reference table, trailer and startxref.
    /// `root` is the object number of the document catalog.
    pub fn write(&self, root: u32) -> Result<Vec<u8>, Error> {
        if root == 0 || root as usize > self.objects.len() {
            return Err(Error::InvalidObjectNumber(root));
        }
        if let Some(info) = self.info
            && (info == 0 || info as usize > self.objects.len())
        {
            return Err(Error::InvalidObjectNumber(info));
        }

        let mut out = Vec::new();
        out.extend_from_slice(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n");

        let mut offsets = Vec::with_capacity(self.objects.len());
        for (index, object) in self.objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice((index + 1).to_string().as_bytes());
            out.extend_from_slice(b" 0 obj\n");
            let mut body = Vec::new();
            write_object(object, &mut body)?;
            out.extend_from_slice(&body);
            out.extend_from_slice(b"\nendobj\n");
        }

        let xref_offset = out.len();
        let size = self.objects.len() + 1;
        out.extend_from_slice(b"xref\n0 ");
        out.extend_from_slice(size.to_string().as_bytes());
        out.extend_from_slice(b"\n0000000000 65535 f \n");
        for offset in &offsets {
            let entry = format!("{offset:010} 00000 n \n");
            debug_assert_eq!(entry.len(), 20);
            out.extend_from_slice(entry.as_bytes());
        }

        out.extend_from_slice(b"trailer\n<< /Size ");
        out.extend_from_slice(size.to_string().as_bytes());
        out.extend_from_slice(b" /Root ");
        out.extend_from_slice(root.to_string().as_bytes());
        out.extend_from_slice(b" 0 R");
        if let Some(info) = self.info {
            out.extend_from_slice(b" /Info ");
            out.extend_from_slice(info.to_string().as_bytes());
            out.extend_from_slice(b" 0 R");
        }
        // PDF 32000-1 14.4: both parts are equal for a file that was never
        // updated. They come from the file's own bytes, so the same document
        // always gets the same identifier.
        let id = Object::HexString(content_hash(&out).to_vec());
        out.extend_from_slice(b" /ID ");
        write_object(&Object::Array(vec![id.clone(), id]), &mut out)?;
        out.extend_from_slice(b" >>\nstartxref\n");
        out.extend_from_slice(xref_offset.to_string().as_bytes());
        out.extend_from_slice(b"\n%%EOF\n");
        Ok(out)
    }
}

/// Where an object is.
enum Place {
    At(usize),
    /// In the object stream with this number, at this index.
    In(u32, usize),
}

impl PdfFile {
    /// Writes a smaller file: small objects are compressed together and the
    /// cross-reference table is a stream. With a `lock` it is encrypted.
    pub(crate) fn write_small(&self, root: u32, mut lock: Option<Lock>) -> Result<Vec<u8>, Error> {
        let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut places: Vec<Option<Place>> = self.objects.iter().map(|_| None).collect();
        let begin = |out: &mut Vec<u8>, number: usize| {
            let start = out.len();
            out.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
            Some(Place::At(start))
        };
        let mut small = Vec::new();
        for (index, object) in self.objects.iter().enumerate() {
            let Object::Stream(stream) = object else {
                small.push(index);
                continue;
            };
            places[index] = begin(&mut out, index + 1);
            let (mut data, is_flate) = pack(stream, 9);
            let mut dict = Object::Dict(stream.dict.clone());
            if let Some(lock) = &mut lock {
                data = lock.encrypt(&data);
                lock.encrypt_strings(&mut dict);
            }
            if let Object::Dict(dict) = &dict {
                write_stream(dict, &data, is_flate, &mut out)?;
            }
            out.extend_from_slice(b"\nendobj\n");
        }
        for group in small.chunks(GROUP) {
            let own = places.len();
            let (mut head, mut body) = (String::new(), Vec::new());
            for (at, &index) in group.iter().enumerate() {
                head.push_str(&format!("{} {} ", index + 1, body.len()));
                write_object(&self.objects[index], &mut body)?;
                body.push(b'\n');
                places[index] = Some(Place::In(own as u32 + 1, at));
            }
            let dict = [
                ("Type".to_string(), Object::Name("ObjStm".to_string())),
                ("N".to_string(), Object::Int(group.len() as i64)),
                ("First".to_string(), Object::Int(head.len() as i64)),
            ];
            let body = [head.as_bytes(), &body].concat();
            let mut data = miniz_oxide::deflate::compress_to_vec_zlib(&body, 9);
            if let Some(lock) = &mut lock {
                data = lock.encrypt(&data);
            }
            places.push(begin(&mut out, own + 1));
            write_stream(&dict, &data, true, &mut out)?;
            out.extend_from_slice(b"\nendobj\n");
        }
        let id = Object::HexString(content_hash(&out).to_vec());
        let mut trailer = vec![
            ("Type".to_string(), Object::Name("XRef".to_string())),
            ("Root".to_string(), Object::Reference(root)),
            ("ID".to_string(), Object::Array(vec![id.clone(), id])),
        ];
        if let Some(info) = self.info {
            trailer.push(("Info".to_string(), Object::Reference(info)));
        }
        if let Some(lock) = &lock {
            // Its strings are not encrypted, so it stands alone.
            places.push(begin(&mut out, places.len() + 1));
            write_object(&lock.dict, &mut out)?;
            out.extend_from_slice(b"\nendobj\n");
            let number = places.len() as u32;
            trailer.push(("Encrypt".to_string(), Object::Reference(number)));
        }

        let start = out.len();
        places.push(begin(&mut out, places.len() + 1));
        // Rows of a kind, a place and an index or generation, each written as
        // the difference to the one above.
        const WIDTH: usize = 7;
        let mut rows = Vec::with_capacity((places.len() + 1) * (WIDTH + 1));
        let mut above = [0u8; WIDTH];
        for place in std::iter::once(&None).chain(&places) {
            let (kind, place, last) = match place {
                Some(Place::At(start)) => (1, *start as u32, 0),
                Some(Place::In(stream, index)) => (2, *stream, *index as u16),
                None => (0, 0, 0xffff),
            };
            let mut row = [0u8; WIDTH];
            row[0] = kind;
            row[1..5].copy_from_slice(&place.to_be_bytes());
            row[5..].copy_from_slice(&last.to_be_bytes());
            rows.push(2);
            rows.extend(
                row.iter()
                    .zip(&above)
                    .map(|(new, old)| new.wrapping_sub(*old)),
            );
            above = row;
        }
        let int = |value: usize| Object::Int(value as i64);
        let predictor = vec![
            ("Predictor".to_string(), int(12)),
            ("Columns".to_string(), int(WIDTH)),
        ];
        trailer.push(("Size".to_string(), int(places.len() + 1)));
        trailer.push(("W".to_string(), Object::Array(vec![int(1), int(4), int(2)])));
        trailer.push(("DecodeParms".to_string(), Object::Dict(predictor)));
        let data = miniz_oxide::deflate::compress_to_vec_zlib(&rows, 9);
        write_stream(&trailer, &data, true, &mut out)?;
        out.extend_from_slice(format!("\nendobj\nstartxref\n{start}\n%%EOF\n").as_bytes());
        if u32::try_from(out.len()).is_err() {
            return Err(Error::InvalidOptions("the file is too large"));
        }
        Ok(out)
    }
}

/// 128-bit FNV-1a.
fn content_hash(bytes: &[u8]) -> [u8; 16] {
    const OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013B;
    let hash = bytes.iter().fold(OFFSET, |hash, &byte| {
        (hash ^ u128::from(byte)).wrapping_mul(PRIME)
    });
    hash.to_be_bytes()
}
