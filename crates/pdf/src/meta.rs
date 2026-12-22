//! What a file says of itself: title and author, the same as XMP, and the
//! colour space its colours are in.

use crate::export::text_string;
use crate::object::{Object, Stream};

/// The properties of the document. Empty ones are left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Properties {
    pub title: String,
    pub author: String,
    pub subject: String,
    /// With commas between them.
    pub keywords: String,
    /// The language of most of the text, such as `en-US` or `ne-NP`. Screen
    /// readers choose their voice by it.
    pub language: String,
    /// Seconds since the start of 1970, UTC.
    pub created: Option<i64>,
    pub modified: Option<i64>,
}

const PRODUCER: &str = "Nexis";

/// Year, month, day, hour, minute and second.
fn parts(seconds: i64) -> [i64; 6] {
    // Years 0 to 9999 are all that can be written.
    let seconds = seconds.clamp(-62_167_219_200, 253_402_300_799);
    let (day, second) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // Days are counted from the 1st of March of the year 0, so that the
    // leap day comes last.
    let day = day + 719_468;
    let era = day.div_euclid(146_097);
    let day = day.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    [
        year,
        month,
        day,
        second / 3600,
        second / 60 % 60,
        second % 60,
    ]
}

/// The `/Info` dictionary.
pub(crate) fn info(properties: &Properties) -> Object {
    let mut dict = vec![(
        "Producer".to_string(),
        Object::String(PRODUCER.as_bytes().to_vec()),
    )];
    for (key, text) in [
        ("Title", &properties.title),
        ("Author", &properties.author),
        ("Subject", &properties.subject),
        ("Keywords", &properties.keywords),
    ] {
        if !text.is_empty() {
            dict.push((key.to_string(), text_string(text)));
        }
    }
    for (key, time) in [
        ("CreationDate", properties.created),
        ("ModDate", properties.modified),
    ] {
        if let Some(time) = time {
            let [year, month, day, hour, minute, second] = parts(time);
            let text = format!("D:{year:04}{month:02}{day:02}{hour:02}{minute:02}{second:02}Z");
            dict.push((key.to_string(), Object::String(text.into_bytes())));
        }
    }
    Object::Dict(dict)
}

fn escaped(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            // XML cannot hold others.
            '\u{FFFE}' | '\u{FFFF}' => {}
            c if c.is_control() && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

/// The properties as XMP.
pub(crate) fn xmp(properties: &Properties, pdf_a: bool) -> Object {
    let mut body = String::new();
    let mut add = |line: String| {
        body.push_str("   ");
        body.push_str(&line);
        body.push('\n');
    };
    if pdf_a {
        add("<pdfaid:part>2</pdfaid:part>".into());
        add("<pdfaid:conformance>B</pdfaid:conformance>".into());
    }
    let language =
        |text: &str| format!("<rdf:Alt><rdf:li xml:lang=\"x-default\">{text}</rdf:li></rdf:Alt>");
    let p = properties;
    let [title, author, subject, keywords] =
        [&p.title, &p.author, &p.subject, &p.keywords].map(|text| escaped(text));
    if !title.is_empty() {
        add(format!("<dc:title>{}</dc:title>", language(&title)));
    }
    if !author.is_empty() {
        add(format!(
            "<dc:creator><rdf:Seq><rdf:li>{author}</rdf:li></rdf:Seq></dc:creator>"
        ));
    }
    if !subject.is_empty() {
        add(format!(
            "<dc:description>{}</dc:description>",
            language(&subject)
        ));
    }
    if !keywords.is_empty() {
        add(format!("<pdf:Keywords>{keywords}</pdf:Keywords>"));
    }
    if !p.language.is_empty() {
        add(format!(
            "<dc:language><rdf:Bag><rdf:li>{}</rdf:li></rdf:Bag></dc:language>",
            escaped(&p.language)
        ));
    }
    add(format!("<pdf:Producer>{PRODUCER}</pdf:Producer>"));
    for (key, time) in [("CreateDate", p.created), ("ModifyDate", p.modified)] {
        if let Some(time) = time {
            let [year, month, day, hour, minute, second] = parts(time);
            add(format!(
                "<xmp:{key}>{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z</xmp:{key}>"
            ));
        }
    }
    let text = format!(
        "<?xpacket begin=\"\u{FEFF}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
         <x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n\
         \x20<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n\
         \x20 <rdf:Description rdf:about=\"\"\n\
         \x20   xmlns:dc=\"http://purl.org/dc/elements/1.1/\"\n\
         \x20   xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\"\n\
         \x20   xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"\n\
         \x20   xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\">\n\
         {body}\
         \x20 </rdf:Description>\n\
         \x20</rdf:RDF>\n\
         </x:xmpmeta>\n\
         <?xpacket end=\"r\"?>"
    );
    let dict = vec![
        ("Type".to_string(), Object::Name("Metadata".to_string())),
        ("Subtype".to_string(), Object::Name("XML".to_string())),
    ];
    Object::Stream(Stream::with_dict(dict, text.into_bytes()))
}

/// A profile of the sRGB colour space (ICC.1:2001-04), which PDF/A wants in
/// the file.
pub(crate) fn srgb_profile() -> Vec<u8> {
    // Numbers with 16 bits after the point.
    let fixed = |v: f64| ((v * 65536.0).round() as i32).to_be_bytes();
    let xyz = |values: [f64; 3]| {
        let mut out = b"XYZ \0\0\0\0".to_vec();
        out.extend(values.into_iter().flat_map(fixed));
        out
    };
    let about = b"sRGB";
    let mut description = b"desc\0\0\0\0".to_vec();
    description.extend((about.len() as u32 + 1).to_be_bytes());
    description.extend(about);
    description.push(0);
    // No Unicode and no Macintosh text.
    description.extend([0; 4 + 4 + 2 + 1 + 67]);
    let mut curve = b"curv\0\0\0\0".to_vec();
    const STEPS: u32 = 1024;
    curve.extend(STEPS.to_be_bytes());
    for step in 0..STEPS {
        let v = f64::from(step) / f64::from(STEPS - 1);
        let light = if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        };
        curve.extend(((light * 65535.0).round() as u16).to_be_bytes());
    }
    // The primaries of sRGB as seen from the white of the profile, D50.
    let tags: [(&[&[u8; 4]], Vec<u8>); 7] = [
        (&[b"desc"], description),
        (
            &[b"cprt"],
            b"text\0\0\0\0No copyright, use freely\0".to_vec(),
        ),
        (&[b"wtpt"], xyz([0.9642, 1.0, 0.8249])),
        (&[b"rXYZ"], xyz([0.43607, 0.22249, 0.01392])),
        (&[b"gXYZ"], xyz([0.38515, 0.71687, 0.09708])),
        (&[b"bXYZ"], xyz([0.14307, 0.06061, 0.7141])),
        (&[b"rTRC", b"gTRC", b"bTRC"], curve),
    ];
    let count: usize = tags.iter().map(|(names, _)| names.len()).sum();
    let mut table = (count as u32).to_be_bytes().to_vec();
    let mut data = Vec::new();
    let start = 128 + 4 + 12 * count;
    for (names, bytes) in &tags {
        for name in *names {
            table.extend(*name);
            table.extend(((start + data.len()) as u32).to_be_bytes());
            table.extend((bytes.len() as u32).to_be_bytes());
        }
        data.extend(bytes);
        data.resize(data.len().next_multiple_of(4), 0);
    }
    let mut out = ((start + data.len()) as u32).to_be_bytes().to_vec();
    out.extend(b"\0\0\0\0\x02\x40\0\0mntrRGB XYZ ");
    for value in [2026u16, 1, 1, 0, 0, 0] {
        out.extend(value.to_be_bytes());
    }
    out.extend(b"acsp");
    out.extend([0; 28]);
    out.extend([0.9642, 1.0, 0.8249].into_iter().flat_map(fixed));
    out.resize(128, 0);
    out.extend(table);
    out.extend(data);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_become_dates() {
        // As `date -u -d @N` gives them.
        assert_eq!(parts(0), [1970, 1, 1, 0, 0, 0]);
        assert_eq!(parts(951_782_400), [2000, 2, 29, 0, 0, 0]);
        assert_eq!(parts(1_798_761_599), [2026, 12, 31, 23, 59, 59]);
        assert_eq!(parts(-1), [1969, 12, 31, 23, 59, 59]);
        assert_eq!(parts(i64::MAX), [9999, 12, 31, 23, 59, 59]);
        assert_eq!(parts(i64::MIN), [0, 1, 1, 0, 0, 0]);
    }

    #[test]
    fn the_colour_profile_is_whole() {
        let profile = srgb_profile();
        let word = |at: usize| {
            let bytes = profile[at..at + 4].try_into().unwrap();
            u32::from_be_bytes(bytes) as usize
        };
        assert_eq!(word(0), profile.len());
        assert_eq!(&profile[36..40], b"acsp");
        assert_eq!(word(128), 9);
        for tag in 0..9 {
            let (start, length) = (word(136 + tag * 12), word(140 + tag * 12));
            assert!(start % 4 == 0 && start + length <= profile.len());
        }
        // White is what red, green and blue make together.
        let column = |place: usize| -> i32 {
            let value = |tag: usize| word(word(136 + tag * 12) + 8 + place * 4) as i32;
            value(3) + value(4) + value(5) - value(2)
        };
        assert!((0..3).all(|place| column(place).abs() < 20));
    }
}
