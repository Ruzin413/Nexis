//! Small font programs made by hand. Each has an `A`, a square from (0, 0)
//! to (500, 500), and a `B`, a rectangle from (100, 0) to (300, 700), in
//! units of 1000. In the TrueType font `A` has a curved top right corner.

use super::{pdf, stream};

/// A file that has raw bytes as its object 5 and other objects after it.
pub fn page_with_font(content: &str, font: &str, key: &str, program: &[u8]) -> Vec<u8> {
    let hex: String = program.iter().map(|b| format!("{b:02x}")).collect();
    let page = "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Contents 4 0 R\
                /Resources<</Font<</F 6 0 R>>>>>>";
    let content = stream("", content);
    let descriptor = format!("<</Type/FontDescriptor/FontName/Test/Flags 32/{key} 5 0 R>>");
    let subtype = if key == "FontFile3" {
        "/Subtype/Type1C"
    } else {
        ""
    };
    pdf(
        &[
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Kids[3 0 R]/Count 1>>",
            page,
            &content,
            &stream(&format!("/Filter/ASCIIHexDecode{subtype}/Length1 0"), &hex),
            font,
            &descriptor,
        ],
        "/Root 1 0 R",
    )
}

fn encrypt(data: &[u8], mut key: u16) -> Vec<u8> {
    let start = [0u8; 4];
    let bytes = start.iter().chain(data);
    bytes
        .map(|&plain| {
            let cipher = plain ^ (key >> 8) as u8;
            key = (u16::from(cipher).wrapping_add(key))
                .wrapping_mul(52845)
                .wrapping_add(22719);
            cipher
        })
        .collect()
}

/// A number in a charstring, for -1131 to 1131.
fn number(value: i32) -> Vec<u8> {
    match value {
        -107..=107 => vec![(value + 139) as u8],
        108..=1131 => vec![
            ((value - 108) / 256 + 247) as u8,
            ((value - 108) % 256) as u8,
        ],
        _ => vec![
            ((-value - 108) / 256 + 251) as u8,
            ((-value - 108) % 256) as u8,
        ],
    }
}

fn charstring(parts: &[(&[i32], u8)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (operands, operator) in parts {
        out.extend(operands.iter().flat_map(|&v| number(v)));
        out.push(*operator);
    }
    out
}

const RMOVETO: u8 = 21;
const RLINETO: u8 = 5;

/// A Type 1 font whose own encoding has `A` at code 1 and `B` at code 2.
pub fn type1() -> Vec<u8> {
    const HSBW: u8 = 13;
    const CLOSEPATH: u8 = 9;
    const ENDCHAR: u8 = 14;
    let glyphs = [
        (".notdef", charstring(&[(&[0, 500], HSBW), (&[], ENDCHAR)])),
        (
            "A",
            charstring(&[
                (&[0, 600], HSBW),
                (&[0, 0], RMOVETO),
                (&[500, 0], RLINETO),
                (&[0, 500], RLINETO),
                (&[-500, 0], RLINETO),
                (&[], CLOSEPATH),
                (&[], ENDCHAR),
            ]),
        ),
        (
            "B",
            charstring(&[
                (&[100, 400], HSBW),
                (&[0, 0], RMOVETO),
                (&[200, 0], RLINETO),
                (&[0, 700], RLINETO),
                (&[-200, 0], RLINETO),
                (&[], CLOSEPATH),
                (&[], ENDCHAR),
            ]),
        ),
    ];
    let mut private = b"dup /Private 8 dict dup begin\n/RD {string currentfile exch readstring pop} executeonly def\n/ND {def} executeonly def\n/NP {put} executeonly def\n/lenIV 4 def\n/BlueValues [] def\n/password 5839 def\n2 index /CharStrings 3 dict dup begin\n".to_vec();
    for (name, code) in glyphs {
        let code = encrypt(&code, 4330);
        private.extend(format!("/{name} {} RD ", code.len()).bytes());
        private.extend(code);
        private.extend(b" ND\n");
    }
    private.extend(b"end\nend\nreadonly put\nnoaccess put\ndup /FontName get exch definefont pop\nmark currentfile closefile\n");
    let mut out = b"%!PS-AdobeFont-1.0: Test 1.0\n11 dict begin\n/FontInfo 1 dict dup begin\nend readonly def\n/FontName /Test def\n/PaintType 0 def\n/FontType 1 def\n/FontMatrix [0.001 0 0 0.001 0 0] readonly def\n/Encoding 256 array\n0 1 255 {1 index exch /.notdef put} for\ndup 1 /A put\ndup 2 /B put\nreadonly def\n/FontBBox {0 0 500 700} readonly def\ncurrentdict end\ncurrentfile eexec\n".to_vec();
    out.extend(encrypt(&private, 55665));
    out.extend(b"\n");
    out.extend("0".repeat(512).bytes());
    out.extend(b"\ncleartomark\n");
    out
}

fn index(items: &[Vec<u8>]) -> Vec<u8> {
    let mut out = (items.len() as u16).to_be_bytes().to_vec();
    if items.is_empty() {
        return out;
    }
    out.push(2);
    let mut offset = 1u16;
    out.extend(offset.to_be_bytes());
    for item in items {
        offset += item.len() as u16;
        out.extend(offset.to_be_bytes());
    }
    out.extend(items.iter().flatten());
    out
}

/// A bare CFF font. With `cids` it is a CID font in which `A` is character
/// 700 and `B` character 300.
pub fn cff(cids: bool) -> Vec<u8> {
    const ENDCHAR: u8 = 14;
    let glyphs = index(&[
        charstring(&[(&[], ENDCHAR)]),
        charstring(&[
            (&[0, 0], RMOVETO),
            (&[500, 0, 0, 500, -500, 0], RLINETO),
            (&[], ENDCHAR),
        ]),
        charstring(&[
            (&[100, 0], RMOVETO),
            (&[200, 0, 0, 700, -200, 0], RLINETO),
            (&[], ENDCHAR),
        ]),
    ]);
    // String numbers 34 and 35 are `A` and `B`.
    let ids: [u16; 2] = if cids { [700, 300] } else { [34, 35] };
    let mut charset = vec![0];
    charset.extend(ids.iter().flat_map(|id| id.to_be_bytes()));

    // Numbers of fixed size, so that offsets are known beforehand.
    let long = |value: usize| {
        let mut out = vec![29];
        out.extend((value as u32).to_be_bytes());
        out
    };
    let head = [vec![1, 0, 4, 2], index(&[b"Test".to_vec()])].concat();
    let strings = index(&[b"Adobe".to_vec(), b"Identity".to_vec()]);
    let subroutines = index(&[]);
    let top = |start: usize| -> Vec<u8> {
        let glyphs_at = start + charset.len();
        let end = glyphs_at + glyphs.len();
        let mut dict = Vec::new();
        if cids {
            // Registry, ordering and supplement.
            dict.extend([long(391), long(392), long(0), vec![12, 30]].concat());
        }
        dict.extend([long(start), vec![15], long(glyphs_at), vec![17]].concat());
        if cids {
            dict.extend([long(end), vec![12, 37], long(end + 4), vec![12, 36]].concat());
        } else {
            dict.extend([long(0), long(end), vec![18]].concat());
        }
        dict
    };
    let size = index(&[top(0)]).len();
    let start = head.len() + size + strings.len() + subroutines.len();
    let mut out = [head, index(&[top(start)]), strings, subroutines].concat();
    out.extend(&charset);
    out.extend(&glyphs);
    if cids {
        // All three glyphs use the only font dictionary.
        out.extend([0, 0, 0, 0]);
        let private = [long(0), long(0), vec![18]].concat();
        out.extend(index(&[private]));
    }
    out
}

/// A TrueType font. `tables` lists its character tables as platform,
/// encoding and the codes of `A` and `B`; codes follow on one another.
pub fn true_type(tables: &[(u16, u16, u16)]) -> Vec<u8> {
    let words = |words: &[i32]| -> Vec<u8> {
        words
            .iter()
            .flat_map(|&word| (word as i16).to_be_bytes())
            .collect()
    };
    let glyph = |bounds: [i32; 4], flags: &[u8], xs: &[i32], ys: &[i32]| {
        let mut out = words(&[1]);
        out.extend(words(&bounds));
        out.extend(words(&[flags.len() as i32 - 1, 0]));
        out.extend(flags);
        out.extend(words(xs));
        out.extend(words(ys));
        out.resize(out.len().next_multiple_of(4), 0);
        out
    };
    let a = glyph(
        [0, 0, 500, 500],
        &[1, 1, 1, 0, 1, 1],
        &[0, 500, 0, 0, -100, -400],
        &[0, 0, 400, 100, 0, 0],
    );
    let b = glyph(
        [100, 0, 300, 700],
        &[1; 4],
        &[100, 200, 0, -200],
        &[0, 0, 700, 0],
    );
    let loca = words(&[0, 0, a.len() as i32 / 2, (a.len() + b.len()) as i32 / 2]);

    let mut cmap = words(&[0, tables.len() as i32]);
    let mut parts = Vec::new();
    for (platform, encoding, first) in tables {
        let offset = 4 + tables.len() * 8 + parts.len();
        cmap.extend(words(&[i32::from(*platform), i32::from(*encoding), 0]));
        cmap.extend((offset as u16).to_be_bytes());
        if *platform == 1 {
            // Format 6: a range of codes.
            parts.extend(words(&[6, 14, 0, i32::from(*first), 2, 1, 2]));
        } else {
            // Format 4: one segment and the end.
            let first = i32::from(*first);
            parts.extend(words(&[4, 32, 0, 4, 4, 1, 0, first + 1, -1, 0, first, -1]));
            parts.extend(words(&[1 - first, 1, 0, 0]));
        }
    }
    cmap.extend(parts);

    let mut head = words(&[1, 0, 1, 0, 0, 0, 0x5F0F, 0x3CF5, 0, 1000]);
    head.extend([0; 16]);
    head.extend(words(&[0, 0, 500, 700, 0, 8, 2, 0, 0]));
    let hhea = words(&[
        1, 0, 800, -200, 0, 600, 0, 0, 500, 1, 0, 0, 0, 0, 0, 0, 0, 3,
    ]);
    let maxp = words(&[1, 0, 3, 6, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]);
    let hmtx = words(&[500, 0, 600, 0, 400, 100]);
    let tables: [(&[u8; 4], Vec<u8>); 7] = [
        (b"cmap", cmap),
        (b"glyf", [a, b].concat()),
        (b"head", head),
        (b"hhea", hhea),
        (b"hmtx", hmtx),
        (b"loca", loca),
        (b"maxp", maxp),
    ];
    let mut out = words(&[1, 0, 7, 64, 2, 48]);
    let mut data = Vec::new();
    for (tag, table) in &tables {
        let mut padded = table.clone();
        padded.resize(table.len().next_multiple_of(4), 0);
        let sum = padded.as_chunks().0.iter().fold(0u32, |sum, &word| {
            sum.wrapping_add(u32::from_be_bytes(word))
        });
        out.extend(*tag);
        out.extend(sum.to_be_bytes());
        out.extend(((12 + 7 * 16 + data.len()) as u32).to_be_bytes());
        out.extend((table.len() as u32).to_be_bytes());
        data.extend(padded);
    }
    out.extend(data);
    out
}
