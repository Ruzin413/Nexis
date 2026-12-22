//! Protected documents and the switch that tracks changes.

use super::*;

fn settings(bytes: &[u8]) -> String {
    let p = Package::open(bytes).unwrap();
    String::from_utf8(p.part("/word/settings.xml").unwrap().to_vec()).unwrap()
}

#[test]
fn protection_and_tracking_come_back() {
    let all = [
        Allowed::Nothing,
        Allowed::Comments,
        Allowed::Tracked,
        Allowed::Forms,
    ];
    for allowed in all {
        for password in ["", "गोप्य 1"] {
            let mut doc = blank();
            doc.protection = Some(Protection::new(allowed, password));
            doc.tracking = password.is_empty();
            let bytes = save_new(&doc).unwrap();
            let (back, file) = open(&bytes).unwrap();
            assert_eq!(back.protection, doc.protection);
            assert_eq!(back.tracking, doc.tracking);
            assert!(back.protection.as_ref().unwrap().opens(password));
            // Without a change the settings keep their bytes; both go.
            assert_eq!(settings(&file.save(&back).unwrap()), settings(&bytes));
            let mut open_again = back.clone();
            (open_again.protection, open_again.tracking) = (None, false);
            let text = settings(&file.save(&open_again).unwrap());
            assert!(!text.contains("documentProtection") && !text.contains("trackRevisions"));
        }
    }
}

/// Both ways to write a hash are read: this one is made with Python's
/// hashlib from the password "Example".
#[test]
fn hashes_in_either_notation_are_read() {
    let hash =
        "Qx1JqF31WqUjIvnHvRLlUz+L/8eYPiiYkTidF7n6vsA4sHkjPeQsrgShrC+i1j4W80Qy989WvFh9o8medsvJ3w==";
    let salt = "AAECAwQFBgcICQoLDA0ODw==";
    let old = format!(
        r#"w:cryptAlgorithmSid="14" w:cryptSpinCount="1000" w:hash="{hash}" w:salt="{salt}""#
    );
    let new = format!(
        r#"w:algorithmName="SHA-512" w:spinCount="1000" w:hashValue="{hash}" w:saltValue="{salt}""#
    );
    for attrs in [old, new] {
        let mut doc = blank();
        doc.protection = Some(Protection::new(Allowed::Nothing, ""));
        let bytes = save_new(&doc).unwrap();
        let mut package = Package::open(&bytes).unwrap();
        let text = settings(&bytes).replace(r#"w:edit="readOnly""#, &{
            format!(r#"w:edit="forms" {attrs}"#)
        });
        let ct = package
            .content_type("/word/settings.xml")
            .unwrap()
            .to_string();
        package
            .set_part("/word/settings.xml", &ct, text.into_bytes())
            .unwrap();
        let (back, _) = open(&package.save().unwrap()).unwrap();
        let p = back.protection.unwrap();
        assert_eq!(p.allowed, Allowed::Forms);
        assert!(p.opens("Example") && !p.opens("") && !p.opens("example"));
    }
}
