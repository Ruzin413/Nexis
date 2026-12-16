//! Behaviour tests. Packages are built here from known bytes, then opened,
//! saved and opened again.

use std::io::Write;

use proptest::prelude::*;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::{Error, Limits, Package, Relationship, rels_part_name, resolve_target};

const CONTENT_TYPES: &str = "[Content_Types].xml";
const OFFICE_DOCUMENT: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";
const IMAGE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
const WML_DOCUMENT: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";

/// `Extension="XML"` is deliberately upper case: content types compare
/// extension and part names ignoring ASCII case.
const SAMPLE_CONTENT_TYPES: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">",
    "<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>",
    "<Default Extension=\"XML\" ContentType=\"application/xml\"/>",
    "<Default Extension=\"png\" ContentType=\"image/png\"/>",
    "<Override PartName=\"/word/document.xml\" ContentType=\"",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>",
    "</Types>"
);

const PACKAGE_RELS: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    "<Relationship Id=\"rId1\" Type=\"",
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
    "\" Target=\"word/document.xml\"/></Relationships>"
);

const DOCUMENT_RELS: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">",
    "<Relationship Id=\"rId1\" Type=\"",
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image",
    "\" Target=\"media/image1.png\"/>",
    "<Relationship Id=\"rId2\" Type=\"http://example.com/hyperlink\" ",
    "Target=\"https://example.com/\" TargetMode=\"External\"/>",
    "</Relationships>"
);

const DOCUMENT: &str = concat!(
    "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
    "<w:body><w:p><w:r><w:t>नमस्ते दुनिया</w:t></w:r></w:p></w:body></w:document>"
);

fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in entries {
        writer
            .start_file(*name, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn image() -> Vec<u8> {
    (0..=255u8).cycle().take(1024).collect()
}

/// A small but complete package: content types, package relationships, a
/// document, its relationships and a binary part.
fn sample() -> Vec<u8> {
    let image = image();
    zip_of(&[
        (CONTENT_TYPES, SAMPLE_CONTENT_TYPES.as_bytes()),
        ("_rels/.rels", PACKAGE_RELS.as_bytes()),
        ("word/document.xml", DOCUMENT.as_bytes()),
        ("word/_rels/document.xml.rels", DOCUMENT_RELS.as_bytes()),
        ("word/media/image1.png", &image),
    ])
}

fn names(package: &Package) -> Vec<String> {
    package
        .part_names()
        .into_iter()
        .map(str::to_string)
        .collect()
}

#[test]
fn round_trip_keeps_every_part_byte_for_byte() {
    let original = sample();
    let opened = Package::open(&original).unwrap();
    let saved = opened.save().unwrap();
    let again = Package::open(&saved).unwrap();

    assert_eq!(names(&opened), names(&again));
    assert_eq!(
        names(&again),
        vec![
            "/[Content_Types].xml",
            "/_rels/.rels",
            "/word/document.xml",
            "/word/_rels/document.xml.rels",
            "/word/media/image1.png",
        ]
    );
    for name in opened.part_names() {
        assert_eq!(opened.part(name), again.part(name), "part {name}");
    }
    assert_eq!(again.part("/word/document.xml"), Some(DOCUMENT.as_bytes()));
    assert_eq!(
        again.part("/[Content_Types].xml"),
        Some(SAMPLE_CONTENT_TYPES.as_bytes())
    );
    assert_eq!(
        again.part("/word/media/image1.png"),
        Some(image().as_slice())
    );
}

#[test]
fn parts_keep_their_order_and_unchanged_ones_their_compressed_bytes() {
    // Content types deliberately not first, and one part stored, not deflated.
    let image = image();
    let mut writer = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let deflated = SimpleFileOptions::default().compression_level(Some(1));
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, data, options) in [
        ("_rels/.rels", PACKAGE_RELS.as_bytes(), deflated),
        ("word/document.xml", DOCUMENT.as_bytes(), deflated),
        (CONTENT_TYPES, SAMPLE_CONTENT_TYPES.as_bytes(), deflated),
        ("word/media/image1.png", &image[..], stored),
    ] {
        writer.start_file(name, options).unwrap();
        writer.write_all(data).unwrap();
    }
    let original = writer.finish().unwrap().into_inner();

    let mut package = Package::open(&original).unwrap();
    package
        .set_part("/word/document.xml", WML_DOCUMENT, b"<changed/>".to_vec())
        .unwrap();
    package
        .set_part("/word/new.xml", "application/new+xml", b"<new/>".to_vec())
        .unwrap();
    let saved = package.save().unwrap();

    let mut before = zip::ZipArchive::new(std::io::Cursor::new(&original[..])).unwrap();
    let mut after = zip::ZipArchive::new(std::io::Cursor::new(&saved[..])).unwrap();
    let order: Vec<String> = (0..after.len())
        .map(|i| after.by_index(i).unwrap().name().unwrap().to_string())
        .collect();
    assert_eq!(
        order,
        vec![
            "_rels/.rels",
            "word/document.xml",
            CONTENT_TYPES,
            "word/media/image1.png",
            "word/new.xml"
        ]
    );
    for i in [0, 3] {
        let raw = |archive: &mut zip::ZipArchive<std::io::Cursor<&[u8]>>| {
            let mut file = archive.by_index_raw(i).unwrap();
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut file, &mut bytes).unwrap();
            (bytes, file.compression(), file.crc32())
        };
        assert_eq!(raw(&mut before), raw(&mut after), "entry {i}");
    }
    let image_entry = after.by_index(3).unwrap();
    assert_eq!(image_entry.compression(), zip::CompressionMethod::Stored);
}

#[test]
fn content_types_uses_default_and_override_ignoring_case() {
    let package = Package::open(&sample()).unwrap();
    assert_eq!(
        package.content_type("/word/document.xml"),
        Some(WML_DOCUMENT)
    );
    assert_eq!(
        package.content_type("/word/styles.xml"),
        Some("application/xml")
    );
    assert_eq!(
        package.content_type("/WORD/Styles.XML"),
        Some("application/xml")
    );
    assert_eq!(
        package.content_type("/word/media/image1.png"),
        Some("image/png")
    );
    assert_eq!(package.content_type("/word/media/image1"), None);
}

#[test]
fn part_lookup_ignores_ascii_case() {
    let package = Package::open(&sample()).unwrap();
    assert_eq!(
        package.part("/WORD/Document.xml"),
        Some(DOCUMENT.as_bytes())
    );
    assert_eq!(
        package.part("word/document.xml"),
        package.part("/word/document.xml")
    );
    assert_eq!(package.part("/word/missing.xml"), None);
}

#[test]
fn changing_one_part_leaves_the_others_alone() {
    let mut package = Package::open(&sample()).unwrap();
    package
        .set_part("/word/document.xml", WML_DOCUMENT, b"<changed/>".to_vec())
        .unwrap();

    let saved = package.save().unwrap();
    let again = Package::open(&saved).unwrap();

    assert_eq!(again.part("/word/document.xml"), Some(&b"<changed/>"[..]));
    assert_eq!(again.part("/_rels/.rels"), Some(PACKAGE_RELS.as_bytes()));
    assert_eq!(
        again.part("/word/_rels/document.xml.rels"),
        Some(DOCUMENT_RELS.as_bytes())
    );
    assert_eq!(
        again.part("/word/media/image1.png"),
        Some(image().as_slice())
    );
    // Same type as before, so the content-types part is left untouched.
    assert_eq!(
        again.part("/[Content_Types].xml"),
        Some(SAMPLE_CONTENT_TYPES.as_bytes())
    );
}

#[test]
fn a_new_part_gets_an_override_and_keeps_it_across_a_save() {
    let mut package = Package::open(&sample()).unwrap();
    package
        .set_part("/word/charts/chart1.xml", "application/chart+xml", b"<c/>")
        .unwrap();
    assert_eq!(
        package.content_type("/word/charts/chart1.xml"),
        Some("application/chart+xml")
    );

    let again = Package::open(&package.save().unwrap()).unwrap();
    assert_eq!(again.part("/word/charts/chart1.xml"), Some(&b"<c/>"[..]));
    assert_eq!(
        again.content_type("/word/charts/chart1.xml"),
        Some("application/chart+xml")
    );
    // The default for `xml` stays, so other xml parts are unaffected.
    assert_eq!(
        again.content_type("/word/styles.xml"),
        Some("application/xml")
    );
    let written = std::str::from_utf8(again.part("/[Content_Types].xml").unwrap()).unwrap();
    assert!(written.contains("PartName=\"/word/charts/chart1.xml\""));
    assert!(written.contains("ContentType=\"application/chart+xml\""));
    assert!(written.contains("Extension=\"XML\""));
}

#[test]
fn removing_a_part_removes_its_override() {
    let mut package = Package::open(&sample()).unwrap();
    package
        .set_part("/word/charts/chart1.xml", "application/chart+xml", b"<c/>")
        .unwrap();
    let mut package = Package::open(&package.save().unwrap()).unwrap();

    assert!(package.remove_part("/word/charts/chart1.xml"));
    assert!(!package.remove_part("/word/charts/chart1.xml"));
    assert!(!package.remove_part("/[Content_Types].xml"));

    let again = Package::open(&package.save().unwrap()).unwrap();
    assert_eq!(again.part("/word/charts/chart1.xml"), None);
    let written = std::str::from_utf8(again.part("/[Content_Types].xml").unwrap()).unwrap();
    assert!(!written.contains("/word/charts/chart1.xml"));
    assert_eq!(again.part("/word/document.xml"), Some(DOCUMENT.as_bytes()));
}

#[test]
fn packaged_relationships_are_read() {
    let package = Package::open(&sample()).unwrap();

    assert_eq!(
        package.relationships(None).unwrap(),
        vec![Relationship {
            id: "rId1".to_string(),
            rel_type: OFFICE_DOCUMENT.to_string(),
            target: "word/document.xml".to_string(),
            external: false,
        }]
    );

    assert_eq!(
        package.relationships(Some("/word/document.xml")).unwrap(),
        vec![
            Relationship {
                id: "rId1".to_string(),
                rel_type: IMAGE.to_string(),
                target: "media/image1.png".to_string(),
                external: false,
            },
            Relationship {
                id: "rId2".to_string(),
                rel_type: "http://example.com/hyperlink".to_string(),
                target: "https://example.com/".to_string(),
                external: true,
            },
        ]
    );

    assert!(
        package
            .relationships(Some("/word/styles.xml"))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn relationship_part_names() {
    assert_eq!(rels_part_name(None), "/_rels/.rels");
    assert_eq!(
        rels_part_name(Some("/word/document.xml")),
        "/word/_rels/document.xml.rels"
    );
    assert_eq!(
        rels_part_name(Some("/document.xml")),
        "/_rels/document.xml.rels"
    );
    assert_eq!(
        rels_part_name(Some("/word/charts/chart1.xml")),
        "/word/charts/_rels/chart1.xml.rels"
    );
}

#[test]
fn targets_resolve_against_their_source() {
    assert_eq!(
        resolve_target(Some("/word/document.xml"), "media/image1.png").unwrap(),
        "/word/media/image1.png"
    );
    assert_eq!(
        resolve_target(Some("/word/document.xml"), "../media/image1.png").unwrap(),
        "/media/image1.png"
    );
    assert_eq!(
        resolve_target(Some("/word/charts/chart1.xml"), "../media/image1.png").unwrap(),
        "/word/media/image1.png"
    );
    assert_eq!(
        resolve_target(Some("/word/document.xml"), "/word/styles.xml").unwrap(),
        "/word/styles.xml"
    );
    assert_eq!(
        resolve_target(None, "word/document.xml").unwrap(),
        "/word/document.xml"
    );
    assert_eq!(
        resolve_target(Some("/word/document.xml"), "./media/./image1.png").unwrap(),
        "/word/media/image1.png"
    );
    assert_eq!(
        resolve_target(Some("/word/document.xml"), "../media/my%20file.png").unwrap(),
        "/media/my file.png"
    );
    assert!(matches!(
        resolve_target(Some("/word/document.xml"), "../../../etc/passwd"),
        Err(Error::TargetEscapesRoot { .. })
    ));
    assert!(matches!(
        resolve_target(Some("/word/document.xml"), "bad%zz"),
        Err(Error::BadTarget(_))
    ));
}

#[test]
fn adding_a_relationship_rewrites_only_that_part() {
    let mut package = Package::open(&sample()).unwrap();
    package
        .add_relationship(
            Some("/word/document.xml"),
            Relationship {
                id: "rId9".to_string(),
                rel_type: IMAGE.to_string(),
                target: "media/image2.png".to_string(),
                external: false,
            },
        )
        .unwrap();

    let saved = package.save().unwrap();
    let again = Package::open(&saved).unwrap();
    let relationships = again.relationships(Some("/word/document.xml")).unwrap();
    assert_eq!(relationships.len(), 3);
    assert_eq!(relationships[2].id, "rId9");
    assert_eq!(relationships[2].target, "media/image2.png");
    assert_eq!(relationships[0].id, "rId1");
    assert!(relationships[1].external);
    assert_eq!(again.part("/word/document.xml"), Some(DOCUMENT.as_bytes()));
    assert_eq!(again.part("/_rels/.rels"), Some(PACKAGE_RELS.as_bytes()));

    let mut third = again;
    assert!(matches!(
        third.add_relationship(
            Some("/word/document.xml"),
            Relationship {
                id: "rId9".to_string(),
                rel_type: IMAGE.to_string(),
                target: "media/image3.png".to_string(),
                external: false,
            },
        ),
        Err(Error::DuplicateRelationshipId(_))
    ));
}

#[test]
fn removing_a_relationship_keeps_the_other_bytes() {
    let mut package = Package::open(&sample()).unwrap();
    assert!(
        package
            .remove_relationship(Some("/word/document.xml"), "rId2")
            .unwrap()
    );
    assert!(
        !package
            .remove_relationship(Some("/word/document.xml"), "rId2")
            .unwrap()
    );

    let again = Package::open(&package.save().unwrap()).unwrap();
    let relationships = again.relationships(Some("/word/document.xml")).unwrap();
    assert_eq!(relationships.len(), 1);
    assert_eq!(relationships[0].id, "rId1");
}

#[test]
fn a_source_without_a_relationship_file_gets_one_on_demand() {
    let mut package = Package::open(&sample()).unwrap();
    package
        .add_relationship(
            Some("/word/styles.xml"),
            Relationship {
                id: "rId1".to_string(),
                rel_type: IMAGE.to_string(),
                target: "media/image1.png".to_string(),
                external: false,
            },
        )
        .unwrap();

    let again = Package::open(&package.save().unwrap()).unwrap();
    assert_eq!(
        again.relationships(Some("/word/styles.xml")).unwrap()[0].target,
        "media/image1.png"
    );
    assert_eq!(
        again.content_type("/word/_rels/styles.xml.rels"),
        Some("application/vnd.openxmlformats-package.relationships+xml")
    );
}

#[test]
fn a_part_that_grows_too_much_is_rejected() {
    let big = vec![0u8; 4 << 20];
    let bomb = zip_of(&[
        (CONTENT_TYPES, SAMPLE_CONTENT_TYPES.as_bytes()),
        ("word/document.xml", &big),
    ]);
    assert!(bomb.len() < 64 * 1024, "deflate should make this small");

    let limits = Limits {
        max_part_size: 1 << 20,
        ..Limits::default()
    };
    assert!(matches!(
        Package::open_with_limits(&bomb, limits),
        Err(Error::PartTooLarge { .. })
    ));
    // The same file is fine once the limit says so.
    assert!(Package::open(&bomb).is_ok());
}

#[test]
fn too_many_parts_is_rejected() {
    let limits = Limits {
        max_entries: 3,
        ..Limits::default()
    };
    assert!(matches!(
        Package::open_with_limits(&sample(), limits),
        Err(Error::TooManyEntries { limit: 3 })
    ));
}

#[test]
fn a_package_without_content_types_is_rejected() {
    let bytes = zip_of(&[("word/document.xml", DOCUMENT.as_bytes())]);
    assert!(matches!(
        Package::open(&bytes),
        Err(Error::MissingContentTypes)
    ));
}

#[test]
fn hostile_part_names_are_rejected() {
    for name in [
        "word/../../../etc/passwd",
        "../evil.xml",
        "word\\evil.xml",
        "word/./../evil.xml",
        "word/./evil.xml",
        "word//evil.xml",
        "word/evil\u{1}.xml",
    ] {
        let bytes = zip_of(&[
            (CONTENT_TYPES, SAMPLE_CONTENT_TYPES.as_bytes()),
            (name, &b"x"[..]),
        ]);
        assert!(
            matches!(Package::open(&bytes), Err(Error::BadPartName(_))),
            "{name} should be rejected"
        );
    }

    let mut package = Package::open(&sample()).unwrap();
    for name in ["/word/../evil.xml", "/word/evil\\name.xml", "/word/", ""] {
        assert!(
            matches!(
                package.set_part(name, "application/xml", b"x"),
                Err(Error::BadPartName(_))
            ),
            "{name} should be rejected"
        );
    }
}

#[test]
fn names_that_differ_only_in_case_are_duplicates() {
    for (first, second) in [
        ("word/document.xml", "WORD/Document.XML"),
        ("word/\u{c4}.xml", "word/\u{e4}.xml"),
        ("word/my file.xml", "word/my%20file.xml"),
    ] {
        let bytes = zip_of(&[
            (CONTENT_TYPES, SAMPLE_CONTENT_TYPES.as_bytes()),
            (first, DOCUMENT.as_bytes()),
            (second, DOCUMENT.as_bytes()),
        ]);
        assert!(
            matches!(Package::open(&bytes), Err(Error::DuplicatePart(_))),
            "{first} and {second}"
        );
    }
}

#[test]
fn percent_encoded_targets_find_their_parts() {
    let bytes = zip_of(&[
        (CONTENT_TYPES, SAMPLE_CONTENT_TYPES.as_bytes()),
        ("word/media/my image.png", &image()),
        ("word/media/%E0%A4%95.png", &b"ka"[..]),
    ]);
    let package = Package::open(&bytes).unwrap();
    let target = resolve_target(Some("/word/document.xml"), "media/my%20image.png").unwrap();
    assert_eq!(package.part(&target), Some(image().as_slice()));
    let target = resolve_target(Some("/word/document.xml"), "media/\u{915}.png").unwrap();
    assert_eq!(package.part(&target), Some(&b"ka"[..]));
    assert_eq!(package.content_type(&target), Some("image/png"));
}

/// Writes `data` deflated, then patches the uncompressed size in both
/// headers to `claimed`.
fn lying_zip(data: &[u8], claimed: u32) -> Vec<u8> {
    let mut bytes = zip_of(&[
        ("word/document.xml", data),
        (CONTENT_TYPES, SAMPLE_CONTENT_TYPES.as_bytes()),
    ]);
    // The first entry's local header is at 0; its size field at 22.
    bytes[22..26].copy_from_slice(&claimed.to_le_bytes());
    let central = bytes
        .windows(4)
        .position(|w| w == [0x50, 0x4b, 0x01, 0x02])
        .unwrap();
    bytes[central + 24..central + 28].copy_from_slice(&claimed.to_le_bytes());
    bytes
}

#[test]
fn limits_count_real_bytes_not_claimed_sizes() {
    let limits = Limits {
        max_part_size: 1 << 20,
        ..Limits::default()
    };
    // Claims 100 bytes, inflates to 4 MiB: refused, never fully read.
    let bomb = lying_zip(&vec![0u8; 4 << 20], 100);
    assert!(Package::open_with_limits(&bomb, limits).is_err());

    // Claims nearly 4 GiB, holds 10 bytes: no huge allocation happens.
    let liar = lying_zip(b"0123456789", 0xFFFF_FF00);
    let _ = Package::open_with_limits(&liar, limits);

    // The total counts real bytes too.
    let total = Limits {
        max_total_size: 3 << 20,
        ..Limits::default()
    };
    let two = zip_of(&[
        (CONTENT_TYPES, SAMPLE_CONTENT_TYPES.as_bytes()),
        ("a.bin", &vec![1u8; 2 << 20]),
        ("b.bin", &vec![2u8; 2 << 20]),
    ]);
    assert!(matches!(
        Package::open_with_limits(&two, total),
        Err(Error::PackageTooLarge { .. })
    ));
}

#[test]
fn a_new_package_saves_and_opens() {
    let mut package = Package::new();
    package
        .set_part("/word/document.xml", WML_DOCUMENT, DOCUMENT.as_bytes())
        .unwrap();
    let id = package.unused_relationship_id(None).unwrap();
    assert_eq!(id, "rId1");
    package
        .add_relationship(
            None,
            Relationship {
                id,
                rel_type: OFFICE_DOCUMENT.to_string(),
                target: "word/document.xml".to_string(),
                external: false,
            },
        )
        .unwrap();
    let again = Package::open(&package.save().unwrap()).unwrap();
    assert_eq!(again.content_type("/word/document.xml"), Some(WML_DOCUMENT));
    assert_eq!(
        again.content_type("/_rels/.rels"),
        Some("application/vnd.openxmlformats-package.relationships+xml")
    );
    assert_eq!(
        again.relationships(None).unwrap()[0].target,
        "word/document.xml"
    );
    assert_eq!(again.unused_relationship_id(None).unwrap(), "rId2");
}

#[test]
fn a_changed_type_is_visible_in_the_content_types_part_at_once() {
    let mut package = Package::open(&sample()).unwrap();
    package
        .set_part(
            "/word/document.xml",
            "application/other+xml",
            DOCUMENT.as_bytes(),
        )
        .unwrap();
    let written = std::str::from_utf8(package.part("/[Content_Types].xml").unwrap()).unwrap();
    assert!(written.contains("ContentType=\"application/other+xml\""));
    // Asking for the same type, spelled in another case, changes nothing.
    let before = package.part("/[Content_Types].xml").unwrap().to_vec();
    package
        .set_part(
            "/word/document.xml",
            "Application/Other+XML",
            DOCUMENT.as_bytes(),
        )
        .unwrap();
    assert_eq!(package.part("/[Content_Types].xml").unwrap(), &before[..]);
}

#[test]
fn an_override_without_a_leading_slash_still_matches() {
    let content_types = concat!(
        "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">",
        "<Override PartName=\"word/document.xml\" ContentType=\"application/custom\"/>",
        "</Types>"
    );
    let bytes = zip_of(&[
        (CONTENT_TYPES, content_types.as_bytes()),
        ("word/document.xml", DOCUMENT.as_bytes()),
    ]);
    let package = Package::open(&bytes).unwrap();
    assert_eq!(
        package.content_type("/word/document.xml"),
        Some("application/custom")
    );
}

#[test]
fn binary_and_devanagari_parts_survive() {
    let devanagari = "नमस्ते दुनिया क्ष त्र ज्ञ श्र".as_bytes();
    let bytes = zip_of(&[
        (CONTENT_TYPES, SAMPLE_CONTENT_TYPES.as_bytes()),
        ("word/devanagari.xml", devanagari),
        ("word/stored.bin", &image()),
    ]);
    let mut package = Package::open(&bytes).unwrap();
    package
        .set_part("/word/devanagari.xml", "application/xml", "नमस्ते".as_bytes())
        .unwrap();

    let again = Package::open(&package.save().unwrap()).unwrap();
    assert_eq!(again.part("/word/devanagari.xml"), Some("नमस्ते".as_bytes()));
    assert_eq!(again.part("/word/stored.bin"), Some(image().as_slice()));
}

proptest! {
    #[test]
    fn random_parts_round_trip(
        parts in proptest::collection::vec(
            ("[a-z]{1,8}(/[a-z]{1,8}){0,2}\\.[a-z]{1,3}", proptest::collection::vec(any::<u8>(), 0..512)),
            0..8,
        ),
    ) {
        let mut package = Package::new();
        for (name, data) in &parts {
            package.set_part(name, "application/octet-stream", data.clone()).unwrap();
        }
        let again = Package::open(&package.save().unwrap()).unwrap();
        for name in package.part_names() {
            prop_assert_eq!(again.part(name), package.part(name));
        }
        prop_assert_eq!(again.part_names(), package.part_names());
    }

    #[test]
    fn random_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..4096)) {
        let _ = Package::open(&bytes);
    }

    #[test]
    fn random_mutations_of_a_package_never_panic(
        position in any::<usize>(),
        value in any::<u8>(),
    ) {
        let mut bytes = sample();
        let index = position % bytes.len();
        bytes[index] = value;
        let _ = Package::open(&bytes);
    }

    #[test]
    fn truncated_packages_never_panic(length in any::<usize>()) {
        let mut bytes = sample();
        bytes.truncate(length % (bytes.len() + 1));
        let _ = Package::open(&bytes);
    }
}
