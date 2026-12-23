//! Files of any kind inside a document: Windows keeps them in a compound
//! file (`oleObject1.bin`) with one stream, the "OLE 1.0 native data" of the
//! Object Packager.

/// The program a file belongs to when none is known.
pub const PACKAGE: &str = "Package";

const SECTOR: usize = 512;
const PER_SECTOR: usize = SECTOR / 4;
const FREE: u32 = 0xFFFF_FFFF;
const END: u32 = 0xFFFF_FFFE;
const FAT: u32 = 0xFFFF_FFFD;
const DIFAT: u32 = 0xFFFF_FFFC;
/// Sectors of the table that the header names itself.
const IN_HEADER: usize = 109;
/// Streams from this size on are not among the small ones.
const LARGE: usize = 4096;
const MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
const STREAM: &str = "\u{1}Ole10Native";
/// {0003000C-0000-0000-C000-000000000046}
const CLASS: [u8; 16] = [
    0x0C, 0x00, 0x03, 0x00, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46,
];

fn narrow(s: &str) -> Vec<u8> {
    let byte = |c: char| {
        if c.is_ascii() && c != '\0' {
            c as u8
        } else {
            b'_'
        }
    };
    let mut out: Vec<u8> = s.chars().map(byte).collect();
    out.push(0);
    out
}

fn wide(s: &str) -> Vec<u8> {
    let units: Vec<u16> = s.encode_utf16().collect();
    let mut out = (units.len() as u32).to_le_bytes().to_vec();
    out.extend(units.iter().flat_map(|u| u.to_le_bytes()));
    out
}

/// The compound file that holds `data` under the name `name`.
pub fn wrap_file(name: &str, data: &[u8]) -> Vec<u8> {
    let label = narrow(name);
    let mut native = vec![0; 4];
    native.extend([2, 0]);
    native.extend(&label);
    native.extend(&label);
    native.extend([0, 0, 3, 0]);
    native.extend((label.len() as u32).to_le_bytes());
    native.extend(&label);
    native.extend((data.len() as u32).to_le_bytes());
    native.extend(data);
    for _ in 0..3 {
        native.extend(wide(name));
    }
    let size = (native.len() - 4) as u32;
    native[..4].copy_from_slice(&size.to_le_bytes());
    // What comes after the size it states is not read; so there is no need
    // for the store of small streams.
    if native.len() < LARGE {
        native.resize(LARGE, 0);
    }

    let body = native.len().div_ceil(SECTOR);
    // One sector for the folder; the table also lists itself and the
    // sectors that list its sectors.
    let (mut fat, mut difat) = (1, 0);
    loop {
        let all = body + 1 + fat + difat;
        let need = (
            all.div_ceil(PER_SECTOR),
            fat.saturating_sub(IN_HEADER).div_ceil(PER_SECTOR - 1),
        );
        if need == (fat, difat) {
            break;
        }
        (fat, difat) = (need.0.max(fat), need.1.max(difat));
    }
    // Table, its lists, folder, stream.
    let (folder, first) = (fat + difat, fat + difat + 1);
    let mut table: Vec<u32> = Vec::with_capacity(fat * PER_SECTOR);
    table.resize(fat, FAT);
    table.resize(fat + difat, DIFAT);
    table.push(END);
    table.extend((1..body).map(|i| (first + i) as u32));
    table.push(END);
    table.resize(fat * PER_SECTOR, FREE);

    let mut out = Vec::with_capacity((first + body + 1) * SECTOR);
    out.extend(MAGIC);
    out.extend([0; 16]);
    for v in [0x3E_u16, 3, 0xFFFE, 9, 6, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    let more = if difat > 0 { fat as u32 } else { END };
    let head = [
        0,
        fat as u32,
        folder as u32,
        0,
        LARGE as u32,
        END,
        0,
        more,
        difat as u32,
    ];
    out.extend(head.iter().flat_map(|v: &u32| v.to_le_bytes()));
    let named = |i: usize| if i < fat { i as u32 } else { FREE };
    out.extend((0..IN_HEADER).flat_map(|i| named(i).to_le_bytes()));
    out.extend(table.iter().flat_map(|v| v.to_le_bytes()));
    for d in 0..difat {
        let from = IN_HEADER + d * (PER_SECTOR - 1);
        out.extend((from..from + PER_SECTOR - 1).flat_map(|i| named(i).to_le_bytes()));
        let next = if d + 1 < difat {
            (fat + d + 1) as u32
        } else {
            END
        };
        out.extend(next.to_le_bytes());
    }
    let entry = |name: &str, kind: u8, child: u32, class: [u8; 16], at: u32, size: u32| {
        let mut e: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let len = if e.is_empty() { 0 } else { e.len() as u16 + 2 };
        e.resize(64, 0);
        e.extend(len.to_le_bytes());
        e.extend([kind, 1]);
        for link in [FREE, FREE, child] {
            e.extend(link.to_le_bytes());
        }
        e.extend(class);
        e.extend([0; 20]);
        e.extend(at.to_le_bytes());
        e.extend(size.to_le_bytes());
        e.extend([0; 4]);
        e
    };
    out.extend(entry("Root Entry", 5, 1, CLASS, END, 0));
    let len = native.len() as u32;
    out.extend(entry(STREAM, 2, FREE, [0; 16], first as u32, len));
    for _ in 0..2 {
        out.extend(entry("", 0, FREE, [0; 16], 0, 0));
    }
    native.resize(body * SECTOR, 0);
    out.extend(native);
    out
}

fn word(b: &[u8], at: usize) -> Option<u32> {
    let v = b.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(v.try_into().ok()?))
}

/// A chain of places in a table, which ends even if the file is damaged.
fn chain(table: &[u32], first: u32) -> Vec<u32> {
    let mut out = Vec::new();
    let mut at = first;
    while let Some(next) = table.get(at as usize) {
        if out.len() >= table.len() {
            break;
        }
        out.push(at);
        at = *next;
    }
    out
}

/// The name and the bytes of the file in a compound file, if it holds one
/// from the Object Packager.
pub fn unwrap_file(b: &[u8]) -> Option<(String, Vec<u8>)> {
    if !b.starts_with(&MAGIC) {
        return None;
    }
    let shift = |at: usize| Some(u16::from_le_bytes([*b.get(at)?, *b.get(at + 1)?]));
    let size = match shift(30)? {
        9 => 512,
        12 => 4096,
        _ => return None,
    };
    let sector = |i: u32| {
        let at = (i as usize).checked_add(1)?.checked_mul(size)?;
        b.get(at..)
            .filter(|s| !s.is_empty())
            .map(|s| &s[..s.len().min(size)])
    };
    let words = |s: &[u8]| -> Vec<u32> {
        let (all, _) = s.as_chunks::<4>();
        all.iter().map(|w| u32::from_le_bytes(*w)).collect()
    };
    let most = b.len() / size + 1;
    let mut places = words(b.get(76..512)?);
    let mut next = word(b, 68)?;
    for _ in 0..most {
        let Some(s) = sector(next) else { break };
        let mut list = words(s);
        next = list.pop()?;
        places.append(&mut list);
    }
    let table: Vec<u32> = places
        .into_iter()
        .take(most)
        .filter(|p| *p < DIFAT)
        .filter_map(sector)
        .flat_map(words)
        .collect();
    let whole = |first: u32| -> Vec<u8> {
        let all = chain(&table, first);
        all.into_iter()
            .filter_map(sector)
            .flatten()
            .copied()
            .collect()
    };
    let folder = whole(word(b, 48)?);
    let entries = folder.as_chunks::<128>().0;
    let name = |e: &[u8; 128]| {
        let len = usize::from(e[64]).saturating_sub(2).min(62);
        let units = e[..len].as_chunks::<2>().0;
        String::from_utf16_lossy(
            &units
                .iter()
                .map(|u| u16::from_le_bytes(*u))
                .collect::<Vec<_>>(),
        )
    };
    let e = entries.iter().find(|e| e[66] == 2 && name(e) == STREAM)?;
    let (first, len) = (word(e, 116)?, word(e, 120)? as usize);
    let mut data = if len >= word(b, 56)? as usize {
        whole(first)
    } else {
        // Small streams lie in one large one, in pieces of 64 bytes.
        let store = whole(word(entries.first()?, 116)?);
        let small = words(&whole(word(b, 60)?));
        let pieces = chain(&small, first).into_iter();
        pieces
            .filter_map(|i| {
                let at = i as usize * 64;
                store.get(at..)?.get(..64.min(store.len() - at))
            })
            .flatten()
            .copied()
            .collect()
    };
    data.truncate(len);
    native(&data)
}

fn native(d: &[u8]) -> Option<(String, Vec<u8>)> {
    let line = |at: &mut usize| {
        let rest = d.get(*at..)?;
        let len = rest.iter().position(|b| *b == 0)?;
        *at += len + 1;
        Some(String::from_utf8_lossy(&rest[..len]).into_owned())
    };
    let mut at = 6;
    let mut name = line(&mut at)?;
    line(&mut at)?;
    at += 4;
    at = at.checked_add(4)?.checked_add(word(d, at)? as usize)?;
    let len = word(d, at)? as usize;
    at += 4;
    let data = d.get(at..at.checked_add(len)?)?.to_vec();
    at += len;
    // The same three names again, as Windows has them today: path, name.
    let mut full = || {
        let len = (word(d, at)? as usize).checked_mul(2)?;
        let units = d
            .get(at + 4..(at + 4).checked_add(len)?)?
            .as_chunks::<2>()
            .0;
        at += 4 + len;
        let units: Vec<_> = units.iter().map(|u| u16::from_le_bytes(*u)).collect();
        Some(String::from_utf16_lossy(&units))
    };
    if let Some(label) = full().and_then(|_| full())
        && !label.is_empty()
    {
        name = label;
    }
    let short = name.rsplit(['\\', '/']).next().unwrap_or_default();
    Some((short.to_string(), data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn a_file_comes_back_out() {
        // From empty to more than one list of sectors of the table.
        for len in [0, 5, 4000, 4096, 70_000, 8_000_000] {
            let data: Vec<u8> = (0..len).map(|i| (i * 7 % 251) as u8).collect();
            let wrapped = wrap_file("चिठी 1.pdf", &data);
            assert_eq!(wrapped.len() % SECTOR, 0);
            let (name, back) = unwrap_file(&wrapped).unwrap();
            assert_eq!(name, "चिठी 1.pdf");
            assert!(back == data, "{len}");
        }
    }

    proptest! {
        #[test]
        fn damaged_files_never_panic(
            at in proptest::collection::vec((0usize..6000, any::<u8>()), 0..20),
            cut in 0usize..6000,
        ) {
            let mut b = wrap_file("a.txt", b"some text");
            for (i, v) in at {
                if let Some(x) = b.get_mut(i) {
                    *x = v;
                }
            }
            b.truncate(cut.max(8));
            let _ = unwrap_file(&b);
        }
    }
}
