//! The user's instructions for the AI that a file carries. They stand in a
//! part of their own, whatever kind of file it is.

use std::sync::Arc;

use ed_opc::{CustomText, Package};

const PART: CustomText = CustomText {
    namespace: "urn:nexis:ai-instructions:1",
    id: "{7C0B8E52-3D0B-4B0E-9B61-9A4A6E2C51D7}",
};
/// More than this is not read from a file; what is sent is shorter still.
const LONGEST: usize = 64 * 1024;

/// The text as it is now, and as the package has it that saves start from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Instructions {
    now: Arc<str>,
    before: Arc<str>,
}

impl Instructions {
    /// Those of a file just read.
    pub fn read(bytes: &[u8]) -> Instructions {
        // The names of parts stand in the file as they are, so most files
        // need not be opened twice.
        const NAME: &[u8] = b"customXml/item";
        if !bytes.windows(NAME.len()).any(|w| w == NAME) {
            return Instructions::default();
        }
        let text = Package::open(bytes).ok().and_then(|p| PART.read(&p));
        let text = text.filter(|t| t.len() <= LONGEST).unwrap_or_default();
        let text: Arc<str> = text.trim().into();
        Instructions {
            now: text.clone(),
            before: text,
        }
    }

    pub fn text(&self) -> &Arc<str> {
        &self.now
    }

    /// Whether this changed anything.
    pub fn set(&mut self, text: &str) -> bool {
        let text = text.trim();
        let changed = *self.now != *text;
        self.now = text.into();
        changed
    }

    /// The bytes of a file with this text in it.
    pub fn put(&self, bytes: Vec<u8>) -> Result<Vec<u8>, String> {
        if self.now == self.before {
            return Ok(bytes);
        }
        let text = Some(&*self.now).filter(|t| !t.is_empty());
        let mut package = Package::open(&bytes).map_err(|e| e.to_string())?;
        PART.write(&mut package, text).map_err(|e| e.to_string())?;
        package.save().map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::{sheet_file, slides_file, word_file};

    const TEXT: &str = "Write in simple English.\n- मूल्य नबदल्नुहोस् <never> & \"no\" emojis";

    #[test]
    fn all_three_kinds_carry_them() {
        let doc = word_file::WordFile::new().snapshot(&ed_docx::blank());
        let (pres, slides) = slides_file::blank();
        let book = ed_grid::Book::new();
        let sheet = sheet_file::SheetFile::new(&book).snapshot(&book).unwrap();
        for bytes in [
            doc.encode().unwrap(),
            slides.snapshot(&pres).encode().unwrap(),
            sheet.encode().unwrap(),
        ] {
            let mut own = Instructions::read(&bytes);
            assert_eq!(&**own.text(), "");
            assert!(own.set(TEXT) && !own.set(TEXT));
            let with = own.put(bytes.clone()).unwrap();
            let back = Instructions::read(&with);
            assert_eq!(&**back.text(), TEXT);
            // Unchanged ones cost nothing, and they can go again.
            assert_eq!(back.put(with.clone()).unwrap(), with);
            let mut gone = back.clone();
            gone.set("");
            let without = gone.put(with).unwrap();
            assert_eq!(&**Instructions::read(&without).text(), "");
        }
    }
}
