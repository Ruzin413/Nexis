//! The parts of an address and of a greeting: which column has which, and
//! how they are put together. A pattern has pieces such as `<<_FIRST0_ >>`,
//! which are left out with all in them when the person has no such part.

use super::*;

/// A part of an address, in the order of the numbers it has in files.
pub struct AddressPart {
    /// What it is called in files and here.
    pub name: &'static str,
    /// Its place in a pattern.
    pub sign: &'static str,
    /// Names of columns that have it, the best first.
    usual: &'static [&'static str],
}

const fn part(
    name: &'static str,
    sign: &'static str,
    usual: &'static [&'static str],
) -> AddressPart {
    AddressPart { name, sign, usual }
}

pub const ADDRESS_PARTS: [AddressPart; 30] = [
    part("Unique Identifier", "", &["id", "number", "no", "नम्बर"]),
    part(
        "Courtesy Title",
        "_TITLE0_",
        &["title", "salutation", "courtesy_title", "prefix", "सम्बोधन"],
    ),
    part(
        "First Name",
        "_FIRST0_",
        &[
            "first_name",
            "first",
            "firstname",
            "given_name",
            "forename",
            "पहिलो_नाम",
            "name",
            "full_name",
            "नाम",
            "पूरा_नाम",
            "contact",
            "contact_name",
        ],
    ),
    part(
        "Middle Name",
        "_MIDDLE0_",
        &["middle_name", "middle", "बीचको_नाम"],
    ),
    part(
        "Last Name",
        "_LAST0_",
        &[
            "last_name",
            "last",
            "lastname",
            "surname",
            "family_name",
            "थर",
            "अन्तिम_नाम",
        ],
    ),
    part("Suffix", "_SUFFIX0_", &["suffix"]),
    part("Nickname", "_NICK0_", &["nickname"]),
    part(
        "Job Title",
        "_JOB_",
        &["job_title", "position", "job", "designation", "पद"],
    ),
    part(
        "Company",
        "_COMPANY_",
        &[
            "company",
            "company_name",
            "organization",
            "organisation",
            "office",
            "school",
            "कम्पनी",
            "कार्यालय",
            "संस्था",
        ],
    ),
    part(
        "Address 1",
        "_STREET1_",
        &[
            "address_1",
            "address1",
            "address_line_1",
            "address",
            "street",
            "street_address",
            "street_1",
            "ठेगाना",
            "टोल",
            "सडक",
        ],
    ),
    part(
        "Address 2",
        "_STREET2_",
        &[
            "address_2",
            "address2",
            "address_line_2",
            "street_2",
            "ठेगाना_२",
        ],
    ),
    part(
        "City",
        "_CITY_",
        &[
            "city",
            "town",
            "municipality",
            "place",
            "शहर",
            "सहर",
            "नगरपालिका",
            "गाउँपालिका",
        ],
    ),
    part(
        "State",
        "_STATE_",
        &[
            "state",
            "province",
            "district",
            "county",
            "region",
            "जिल्ला",
            "प्रदेश",
        ],
    ),
    part(
        "Postal Code",
        "_POSTAL_",
        &[
            "postal_code",
            "zip",
            "zip_code",
            "postcode",
            "post_code",
            "हुलाक_कोड",
        ],
    ),
    part(
        "Country or Region",
        "_COUNTRY_",
        &["country", "country_or_region", "country_region", "देश"],
    ),
    part(
        "Business Phone",
        "",
        &[
            "business_phone",
            "work_phone",
            "office_phone",
            "phone",
            "mobile",
            "फोन",
        ],
    ),
    part("Business Fax", "", &["business_fax", "fax"]),
    part("Home Phone", "", &["home_phone"]),
    part("Home Fax", "", &["home_fax"]),
    part(
        "E-mail Address",
        "",
        &["e_mail_address", "email_address", "e_mail", "email", "इमेल"],
    ),
    part("Web Page", "", &["web_page", "website", "url"]),
    part("Spouse Courtesy Title", "_TITLE1_", &["spouse_title"]),
    part(
        "Spouse First Name",
        "_FIRST1_",
        &["spouse_first_name", "spouse"],
    ),
    part("Spouse Middle Name", "_MIDDLE1_", &["spouse_middle_name"]),
    part("Spouse Last Name", "_LAST1_", &["spouse_last_name"]),
    part("Spouse Nickname", "_NICK1_", &["spouse_nickname"]),
    part("Phonetic Guide for First Name", "", &[]),
    part("Phonetic Guide for Last Name", "", &[]),
    part(
        "Address 3",
        "_STREET3_",
        &["address_3", "address3", "address_line_3"],
    ),
    part("Department", "_DEPARTMENT_", &["department", "विभाग"]),
];

pub(super) fn usual_column(data: &Recipients, part: usize) -> Option<usize> {
    let part = ADDRESS_PARTS.get(part)?;
    part.usual.iter().find_map(|n| data.column(n))
}

/// How a person is named in an address: a name for a list, and the pattern.
pub struct AddressShape {
    pub example: &'static str,
    pub pattern: &'static str,
}

pub const ADDRESS_SHAPES: [AddressShape; 5] = [
    AddressShape {
        example: "Mr. Ram Rai",
        pattern: "<<_TITLE0_ >><<_FIRST0_>><< _LAST0_>><< _SUFFIX0_>>",
    },
    AddressShape {
        example: "Mr. Ram Bahadur Rai",
        pattern: "<<_TITLE0_ >><<_FIRST0_>><< _MIDDLE0_>><< _LAST0_>><< _SUFFIX0_>>",
    },
    AddressShape {
        example: "Ram Rai",
        pattern: "<<_FIRST0_>><< _LAST0_>><< _SUFFIX0_>>",
    },
    AddressShape {
        example: "Mr. Rai",
        pattern: "<<_TITLE0_ >><<_LAST0_>><< _SUFFIX0_>>",
    },
    AddressShape {
        example: "No name",
        pattern: "",
    },
];

/// The same for a greeting, without the word before and the sign behind.
/// Word knows these patterns only: with any other it greets without a name.
pub const GREETINGS: [AddressShape; 5] = [
    AddressShape {
        example: "Mr. Rai",
        pattern: "<<_TITLE0_>><< _LAST0_>>",
    },
    AddressShape {
        example: "Ram",
        pattern: "<<_FIRST0_>>",
    },
    AddressShape {
        example: "Ram Rai",
        pattern: "<<_FIRST0_>><< _LAST0_>><< _SUFFIX0_>>",
    },
    AddressShape {
        example: "Mr. Ram Rai",
        pattern: "<<_TITLE0_ >><<_FIRST0_>><< _LAST0_>><< _SUFFIX0_>>",
    },
    AddressShape {
        example: "No name",
        pattern: "",
    },
];

/// Fills a pattern; `value` gives what stands for a sign such as `_CITY_`.
pub(super) fn fill(pattern: &str, value: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(at) = rest.find("<<") {
        out.push_str(&rest[..at]);
        let inside = &rest[at + 2..];
        let Some(end) = inside.find(">>") else {
            rest = "";
            break;
        };
        let piece = &inside[..end];
        rest = &inside[end + 2..];
        // Signs are capitals and digits between two `_`.
        let sign = piece.find('_').and_then(|a| {
            let b = a + 1 + piece[a + 1..].find('_')?;
            Some(a..b + 1)
        });
        let Some(sign) = sign else {
            out.push_str(piece);
            continue;
        };
        match &piece[sign.clone()] {
            "_BEFORE_" | "_AFTER_" => {
                out.push_str(&piece[..sign.start]);
                out.push_str(
                    piece[sign.end..]
                        .strip_prefix(' ')
                        .unwrap_or(&piece[sign.end..]),
                );
            }
            name => {
                if let Some(v) = value(name).filter(|v| !v.trim().is_empty()) {
                    out.push_str(&piece[..sign.start]);
                    out.push_str(v.trim());
                    out.push_str(&piece[sign.end..]);
                }
            }
        }
    }
    out.push_str(rest);
    out
}

/// Without empty lines, and without spaces at the ends of lines.
pub(super) fn tidy(text: &str) -> String {
    let lines = text.split(['\n', '\r', '\u{B}']).map(str::trim);
    let lines: Vec<&str> = lines.filter(|l| !l.is_empty()).collect();
    lines.join("\n")
}
