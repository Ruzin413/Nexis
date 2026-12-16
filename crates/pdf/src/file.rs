//! Collects indirect objects and writes a complete PDF 1.7 file.

use crate::Error;
use crate::object::{Object, write_object};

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

/// 128-bit FNV-1a.
fn content_hash(bytes: &[u8]) -> [u8; 16] {
    const OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013B;
    let hash = bytes.iter().fold(OFFSET, |hash, &byte| {
        (hash ^ u128::from(byte)).wrapping_mul(PRIME)
    });
    hash.to_be_bytes()
}
