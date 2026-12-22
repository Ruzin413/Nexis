//! The ciphers and hashes of the standard security handler: RC4 and MD5 for
//! old files, AES and SHA-2 for newer ones. `ed-pdf-read` uses them too. RC4
//! and MD5 are only there to read and keep the protection a file already has.

pub fn rc4(key: &[u8], data: &mut [u8]) {
    if key.is_empty() {
        return;
    }
    let mut state: [u8; 256] = std::array::from_fn(|i| i as u8);
    let mut j = 0u8;
    for i in 0..256 {
        j = j.wrapping_add(state[i]).wrapping_add(key[i % key.len()]);
        state.swap(i, j.into());
    }
    let (mut i, mut j) = (0u8, 0u8);
    for byte in data {
        i = i.wrapping_add(1);
        j = j.wrapping_add(state[usize::from(i)]);
        state.swap(i.into(), j.into());
        let at = state[usize::from(i)].wrapping_add(state[usize::from(j)]);
        *byte ^= state[usize::from(at)];
    }
}

/// The message with the end that MD5 and SHA-2 want: a one, zeros and the
/// length in bits, up to a whole number of blocks.
fn padded(data: &[u8], block: usize, length: &[u8]) -> Vec<u8> {
    let mut out = data.to_vec();
    out.push(0x80);
    while out.len() % block != block - length.len() {
        out.push(0);
    }
    out.extend(length);
    out
}

pub fn md5(data: &[u8]) -> [u8; 16] {
    const TURNS: [[u32; 4]; 4] = [
        [7, 12, 17, 22],
        [5, 9, 14, 20],
        [4, 11, 16, 23],
        [6, 10, 15, 21],
    ];
    let mut state = [0x6745_2301u32, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    let bits = (data.len() as u64).wrapping_mul(8);
    let message = padded(data, 64, &bits.to_le_bytes());
    let table: [u32; 64] =
        std::array::from_fn(|i| ((i as f64 + 1.0).sin().abs() * 4_294_967_296.0) as u32);
    for block in message.as_chunks::<4>().0.as_chunks::<16>().0 {
        let words = block.map(u32::from_le_bytes);
        let [mut a, mut b, mut c, mut d] = state;
        for i in 0..64 {
            let (mix, word) = match i / 16 {
                0 => (b & c | !b & d, i),
                1 => (d & b | !d & c, (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), 7 * i % 16),
            };
            let sum = a
                .wrapping_add(mix)
                .wrapping_add(table[i])
                .wrapping_add(words[word]);
            (a, d, c) = (d, c, b);
            b = b.wrapping_add(sum.rotate_left(TURNS[i / 16][i % 4]));
        }
        for (state, new) in state.iter_mut().zip([a, b, c, d]) {
            *state = state.wrapping_add(new);
        }
    }
    let mut out = [0; 16];
    out.as_chunks_mut()
        .0
        .iter_mut()
        .zip(state)
        .for_each(|(out, v)| *out = v.to_le_bytes());
    out
}

/// The first 64 bits after the point of the cube roots of the first primes.
const ROUNDS: [u64; 80] = [
    0x428a2f98d728ae22,
    0x7137449123ef65cd,
    0xb5c0fbcfec4d3b2f,
    0xe9b5dba58189dbbc,
    0x3956c25bf348b538,
    0x59f111f1b605d019,
    0x923f82a4af194f9b,
    0xab1c5ed5da6d8118,
    0xd807aa98a3030242,
    0x12835b0145706fbe,
    0x243185be4ee4b28c,
    0x550c7dc3d5ffb4e2,
    0x72be5d74f27b896f,
    0x80deb1fe3b1696b1,
    0x9bdc06a725c71235,
    0xc19bf174cf692694,
    0xe49b69c19ef14ad2,
    0xefbe4786384f25e3,
    0x0fc19dc68b8cd5b5,
    0x240ca1cc77ac9c65,
    0x2de92c6f592b0275,
    0x4a7484aa6ea6e483,
    0x5cb0a9dcbd41fbd4,
    0x76f988da831153b5,
    0x983e5152ee66dfab,
    0xa831c66d2db43210,
    0xb00327c898fb213f,
    0xbf597fc7beef0ee4,
    0xc6e00bf33da88fc2,
    0xd5a79147930aa725,
    0x06ca6351e003826f,
    0x142929670a0e6e70,
    0x27b70a8546d22ffc,
    0x2e1b21385c26c926,
    0x4d2c6dfc5ac42aed,
    0x53380d139d95b3df,
    0x650a73548baf63de,
    0x766a0abb3c77b2a8,
    0x81c2c92e47edaee6,
    0x92722c851482353b,
    0xa2bfe8a14cf10364,
    0xa81a664bbc423001,
    0xc24b8b70d0f89791,
    0xc76c51a30654be30,
    0xd192e819d6ef5218,
    0xd69906245565a910,
    0xf40e35855771202a,
    0x106aa07032bbd1b8,
    0x19a4c116b8d2d0c8,
    0x1e376c085141ab53,
    0x2748774cdf8eeb99,
    0x34b0bcb5e19b48a8,
    0x391c0cb3c5c95a63,
    0x4ed8aa4ae3418acb,
    0x5b9cca4f7763e373,
    0x682e6ff3d6b2b8a3,
    0x748f82ee5defb2fc,
    0x78a5636f43172f60,
    0x84c87814a1f0ab72,
    0x8cc702081a6439ec,
    0x90befffa23631e28,
    0xa4506cebde82bde9,
    0xbef9a3f7b2c67915,
    0xc67178f2e372532b,
    0xca273eceea26619c,
    0xd186b8c721c0c207,
    0xeada7dd6cde0eb1e,
    0xf57d4f7fee6ed178,
    0x06f067aa72176fba,
    0x0a637dc5a2c898a6,
    0x113f9804bef90dae,
    0x1b710b35131c471b,
    0x28db77f523047d84,
    0x32caab7b40c72493,
    0x3c9ebe0a15c9bebc,
    0x431d67c49c100d4c,
    0x4cc5d4becb3e42b6,
    0x597f299cfc657e2a,
    0x5fcb6fab3ad6faec,
    0x6c44198c4a475817,
];

macro_rules! sha2 {
    ($name:ident, $word:ty, $bytes:literal, $rounds:literal, $constant:expr,
     [$a:literal, $b:literal, $c:literal], [$d:literal, $e:literal, $f:literal],
     [$g:literal, $h:literal, $i:literal], [$j:literal, $k:literal, $l:literal]) => {
        fn $name(data: &[u8], mut state: [$word; 8]) -> Vec<u8> {
            let bits = (data.len() as u64).wrapping_mul(8).to_be_bytes();
            let mut length = vec![0; $bytes * 2 - 8];
            length.extend(bits);
            let message = padded(data, $bytes * 16, &length);
            for block in message.as_chunks::<$bytes>().0.as_chunks::<16>().0 {
                let mut words = [0; $rounds];
                for (word, bytes) in words.iter_mut().zip(block) {
                    *word = <$word>::from_be_bytes(*bytes);
                }
                for t in 16..$rounds {
                    let (x, y) = (words[t - 15], words[t - 2]);
                    let x = x.rotate_right($g) ^ x.rotate_right($h) ^ (x >> $i);
                    let y = y.rotate_right($j) ^ y.rotate_right($k) ^ (y >> $l);
                    words[t] = x
                        .wrapping_add(words[t - 16])
                        .wrapping_add(y)
                        .wrapping_add(words[t - 7]);
                }
                let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
                for (t, word) in words.into_iter().enumerate() {
                    let mix = e.rotate_right($d) ^ e.rotate_right($e) ^ e.rotate_right($f);
                    let first = h
                        .wrapping_add(mix)
                        .wrapping_add(e & f ^ !e & g)
                        .wrapping_add($constant(ROUNDS[t]))
                        .wrapping_add(word);
                    let mix = a.rotate_right($a) ^ a.rotate_right($b) ^ a.rotate_right($c);
                    let second = mix.wrapping_add(a & b ^ a & c ^ b & c);
                    (h, g, f, e) = (g, f, e, d.wrapping_add(first));
                    (d, c, b, a) = (c, b, a, first.wrapping_add(second));
                }
                for (state, new) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
                    *state = state.wrapping_add(new);
                }
            }
            state.iter().flat_map(|word| word.to_be_bytes()).collect()
        }
    };
}

sha2!(
    sha2_32,
    u32,
    4,
    64,
    |k: u64| (k >> 32) as u32,
    [2, 13, 22],
    [6, 11, 25],
    [7, 18, 3],
    [17, 19, 10]
);
sha2!(
    sha2_64,
    u64,
    8,
    80,
    |k: u64| k,
    [28, 34, 39],
    [14, 18, 41],
    [1, 8, 7],
    [19, 61, 6]
);

pub fn sha256(data: &[u8]) -> Vec<u8> {
    sha2_32(
        data,
        [
            0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
            0x5be0cd19,
        ],
    )
}

pub fn sha384(data: &[u8]) -> Vec<u8> {
    let mut out = sha2_64(
        data,
        [
            0xcbbb9d5dc1059ed8,
            0x629a292a367cd507,
            0x9159015a3070dd17,
            0x152fecd8f70e5939,
            0x67332667ffc00b31,
            0x8eb44a8768581511,
            0xdb0c2e0d64f98fa7,
            0x47b5481dbefa4fa4,
        ],
    );
    out.truncate(48);
    out
}

pub fn sha512(data: &[u8]) -> Vec<u8> {
    sha2_64(
        data,
        [
            0x6a09e667f3bcc908,
            0xbb67ae8584caa73b,
            0x3c6ef372fe94f82b,
            0xa54ff53a5f1d36f1,
            0x510e527fade682d1,
            0x9b05688c2b3e6c1f,
            0x1f83d9abfb41bd6b,
            0x5be0cd19137e2179,
        ],
    )
}

/// Twice a byte in the field of AES.
fn double(v: u8) -> u8 {
    v << 1 ^ if v & 0x80 != 0 { 0x1b } else { 0 }
}

fn times(mut a: u8, mut b: u8) -> u8 {
    let mut out = 0;
    while b != 0 {
        if b & 1 != 0 {
            out ^= a;
        }
        a = double(a);
        b >>= 1;
    }
    out
}

/// AES with a key of 128 or 256 bits (FIPS 197).
pub struct Aes {
    keys: Vec<[u8; 16]>,
    sbox: [u8; 256],
    inverse: [u8; 256],
    /// Each byte times 9, 11, 13 and 14.
    unmix: [[u8; 256]; 4],
}

impl Aes {
    /// `None` when the key has another length.
    pub fn new(key: &[u8]) -> Option<Self> {
        if !matches!(key.len(), 16 | 32) {
            return None;
        }
        // The S-box: powers of 3 give the inverses, then bits are mixed.
        let mut sbox = [0x63; 256];
        let (mut p, mut q) = (1u8, 1u8);
        loop {
            p ^= double(p);
            // Divides by 3.
            q ^= q << 1;
            q ^= q << 2;
            q ^= q << 4;
            if q & 0x80 != 0 {
                q ^= 0x09;
            }
            let turned = (1..5).fold(q, |mixed, by| mixed ^ q.rotate_left(by));
            sbox[usize::from(p)] = turned ^ 0x63;
            if p == 1 {
                break;
            }
        }
        let mut inverse = [0; 256];
        for (i, v) in sbox.iter().enumerate() {
            inverse[usize::from(*v)] = i as u8;
        }

        let words = key.len() / 4;
        let rounds = words + 7;
        let mut schedule: Vec<[u8; 4]> = key.as_chunks().0.to_vec();
        let mut constant = 1;
        for i in words..rounds * 4 {
            let mut word = schedule[i - 1];
            if i % words == 0 {
                word.rotate_left(1);
                word = word.map(|v| sbox[usize::from(v)]);
                word[0] ^= constant;
                constant = double(constant);
            } else if words == 8 && i % words == 4 {
                word = word.map(|v| sbox[usize::from(v)]);
            }
            let old = schedule[i - words];
            schedule.push(std::array::from_fn(|c| word[c] ^ old[c]));
        }
        let keys = schedule.as_chunks::<4>().0.iter();
        Some(Self {
            keys: keys
                .map(|words| std::array::from_fn(|i| words[i / 4][i % 4]))
                .collect(),
            sbox,
            inverse,
            unmix: [9, 11, 13, 14].map(|by| std::array::from_fn(|v| times(v as u8, by))),
        })
    }

    fn add(block: &mut [u8; 16], key: &[u8; 16]) {
        block.iter_mut().zip(key).for_each(|(v, key)| *v ^= key);
    }

    fn encrypt_block(&self, block: &mut [u8; 16]) {
        Self::add(block, &self.keys[0]);
        let last = self.keys.len() - 1;
        for (round, key) in self.keys.iter().enumerate().skip(1) {
            // Substitutes and moves the rows.
            let old = *block;
            for (i, v) in block.iter_mut().enumerate() {
                *v = self.sbox[usize::from(old[(i + i % 4 * 4) % 16])];
            }
            if round < last {
                for column in block.as_chunks_mut::<4>().0 {
                    let all = column.iter().fold(0, |all, v| all ^ v);
                    let old = *column;
                    for i in 0..4 {
                        column[i] ^= all ^ double(old[i] ^ old[(i + 1) % 4]);
                    }
                }
            }
            Self::add(block, key);
        }
    }

    fn decrypt_block(&self, block: &mut [u8; 16]) {
        let last = self.keys.len() - 1;
        for (round, key) in self.keys.iter().enumerate().skip(1).rev() {
            Self::add(block, key);
            if round < last {
                let [nine, eleven, thirteen, fourteen] = &self.unmix;
                for column in block.as_chunks_mut::<4>().0 {
                    let old = column.map(usize::from);
                    for (i, v) in column.iter_mut().enumerate() {
                        *v = fourteen[old[i]]
                            ^ eleven[old[(i + 1) % 4]]
                            ^ thirteen[old[(i + 2) % 4]]
                            ^ nine[old[(i + 3) % 4]];
                    }
                }
            }
            let old = *block;
            for (i, v) in old.iter().enumerate() {
                block[(i + i % 4 * 4) % 16] = self.inverse[usize::from(*v)];
            }
        }
        Self::add(block, &self.keys[0]);
    }

    /// Chained blocks; a part of a block at the end is left out.
    pub fn decrypt(&self, mut chain: [u8; 16], data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(data.len());
        for block in data.as_chunks::<16>().0 {
            let mut plain = *block;
            self.decrypt_block(&mut plain);
            Self::add(&mut plain, &chain);
            out.extend(plain);
            chain = *block;
        }
        out
    }

    pub fn encrypt(&self, mut chain: [u8; 16], data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(data.len());
        for block in data.as_chunks::<16>().0 {
            Self::add(&mut chain, block);
            self.encrypt_block(&mut chain);
            out.extend(chain);
        }
        out
    }
}

/// The hash of a password in revisions 5 and 6 of the standard security
/// handler (algorithm 2.B). `user` is empty, or the 48 bytes of `/U` for the
/// password of the owner.
pub fn password_hash(revision: i64, password: &[u8], salt: &[u8], user: &[u8]) -> Vec<u8> {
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

/// 32 bytes nobody can guess, for keys and salts. The seeds of the standard
/// library's hash maps come from the operating system, 16 bytes for each
/// thread, so two threads give enough of them.
pub(crate) fn random() -> [u8; 32] {
    use std::hash::{BuildHasher, RandomState};
    let draw = || {
        let state = RandomState::new();
        (0..8u64).map(|n| state.hash_one(n)).collect::<Vec<u64>>()
    };
    let draws: Vec<u64> = std::thread::scope(|scope| {
        let others = [(); 2].map(|()| scope.spawn(draw));
        let others = others.into_iter().filter_map(|other| other.join().ok());
        others.flatten().chain(draw()).collect()
    });
    let mut seed: Vec<u8> = draws.into_iter().flat_map(u64::to_le_bytes).collect();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    seed.extend(now.map_or(0, |now| now.as_nanos()).to_le_bytes());
    let mut out = [0; 32];
    out.copy_from_slice(&sha256(&seed));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> Vec<u8> {
        let digits: Vec<u8> = text.bytes().filter(|b| *b != b' ').collect();
        let byte = |pair: &[u8]| u8::from_str_radix(str::from_utf8(pair).unwrap(), 16);
        digits.chunks(2).map(|pair| byte(pair).unwrap()).collect()
    }

    #[test]
    fn hashes_of_rfc_1321_and_fips_180() {
        assert_eq!(md5(b"").to_vec(), hex("d41d8cd98f00b204e9800998ecf8427e"));
        assert_eq!(
            md5(b"message digest").to_vec(),
            hex("f96b697d7cb7938d525a2f31aaf161d0")
        );
        let digits = "1234567890".repeat(8);
        assert_eq!(
            md5(digits.as_bytes()).to_vec(),
            hex("57edf4a22be3c955ac49da2e2107b67a")
        );
        assert_eq!(
            sha256(b"abc"),
            hex("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
        assert_eq!(
            sha256(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            hex("248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1")
        );
        assert_eq!(
            sha384(b"abc"),
            hex(
                "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed\
                 8086072ba1e7cc2358baeca134c825a7"
            )
        );
        assert_eq!(
            sha512(b"abc"),
            hex(
                "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
                 2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
            )
        );
    }

    #[test]
    fn rc4_of_rfc_6229() {
        for (key, stream) in [
            ("0102030405", "b2396305f03dc027ccc3524a0a1118a8"),
            (
                "0102030405060708090a0b0c0d0e0f10",
                "9ac7cc9a609d1ef7b2932899cde41b97",
            ),
        ] {
            let mut data = [0; 16];
            rc4(&hex(key), &mut data);
            assert_eq!(data.to_vec(), hex(stream));
        }
    }

    #[test]
    fn aes_of_fips_197_and_sp_800_38a() {
        let plain = hex("00112233445566778899aabbccddeeff");
        for (key, coded) in [
            (
                "000102030405060708090a0b0c0d0e0f",
                "69c4e0d86a7b0430d8cdb78070b4c55a",
            ),
            (
                "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
                "8ea2b7ca516745bfeafc49904b496089",
            ),
        ] {
            let aes = Aes::new(&hex(key)).unwrap();
            assert_eq!(aes.encrypt([0; 16], &plain), hex(coded));
            assert_eq!(aes.decrypt([0; 16], &hex(coded)), plain);
        }
        // Two chained blocks.
        let aes = Aes::new(&hex("2b7e151628aed2a6abf7158809cf4f3c")).unwrap();
        let start: [u8; 16] = std::array::from_fn(|i| i as u8);
        let plain = hex("6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51");
        let coded = hex("7649abac8119b246cee98e9b12e9197d5086cb9b507219ee95db113a917678b2");
        assert_eq!(aes.encrypt(start, &plain), coded);
        assert_eq!(aes.decrypt(start, &coded), plain);
        assert!(Aes::new(&[0; 24]).is_none());
    }
}
