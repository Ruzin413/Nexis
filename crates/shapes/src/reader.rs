//! Reads the packed data that is part of the program. It is our own, so
//! nothing in it is checked.

pub(crate) struct Reader(pub &'static [u8]);

impl Reader {
    pub fn bytes(&mut self, n: usize) -> &'static [u8] {
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        a
    }

    pub fn byte(&mut self) -> u8 {
        self.bytes(1)[0]
    }

    pub fn number(&mut self) -> u64 {
        let mut v = 0;
        for shift in (0..64).step_by(7) {
            let b = self.byte();
            v |= u64::from(b & 0x7f) << shift;
            if b < 0x80 {
                break;
            }
        }
        v
    }

    pub fn count(&mut self) -> usize {
        self.number() as usize
    }

    pub fn text(&mut self) -> &'static str {
        let n = self.count();
        std::str::from_utf8(self.bytes(n)).unwrap_or_default()
    }

    /// A block of bytes after its length.
    pub fn block(&mut self) -> &'static [u8] {
        let n = self.count();
        self.bytes(n)
    }

    /// A number whose lowest bit is its sign.
    pub fn signed(&mut self) -> i64 {
        let v = self.number();
        let size = (v >> 1) as i64;
        if v & 1 == 1 { -size } else { size }
    }

    pub fn list<T>(&mut self, mut one: impl FnMut(&mut Self) -> T) -> Vec<T> {
        (0..self.count()).map(|_| one(self)).collect()
    }
}
