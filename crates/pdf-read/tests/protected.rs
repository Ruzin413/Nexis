//! Files with passwords, made with pypdf.

use ed_pdf_read::{Document, Error, Limits, text_string};

const FILES: [(&str, &[u8]); 5] = [
    ("RC4, 40 bits", include_bytes!("data/rc4-40.pdf")),
    ("RC4, 128 bits", include_bytes!("data/rc4-128.pdf")),
    ("AES, 128 bits", include_bytes!("data/aes-128.pdf")),
    (
        "AES, 256 bits, first form",
        include_bytes!("data/aes-256-r5.pdf"),
    ),
    ("AES, 256 bits", include_bytes!("data/aes-256.pdf")),
];

fn title(document: &Document) -> String {
    let info = document.lookup(document.trailer(), "Info").unwrap();
    let title = document.lookup(info.as_dict().unwrap(), "Title").unwrap();
    text_string(title.as_string().unwrap())
}

fn words(document: &Document) -> String {
    let text = document.page_text(&document.page(0).unwrap()).unwrap();
    text.text().trim().to_owned()
}

#[test]
fn passwords_open_files() {
    for (name, data) in FILES {
        let open = |password| Document::open_protected(data.to_vec(), Limits::default(), password);
        assert_eq!(
            Document::open(data.to_vec()).err(),
            Some(Error::Encrypted),
            "{name}"
        );
        assert_eq!(open("USER-PW").err(), Some(Error::Encrypted), "{name}");
        for password in ["user-pw", "owner-pw"] {
            let document = open(password).unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(title(&document), "Secret title", "{name}");
            assert_eq!(words(&document), "Hidden words", "{name}");
            // The user may only print.
            let allowed = document.permissions();
            assert!(allowed.print);
            assert_eq!(allowed.change, password == "owner-pw", "{name}");
        }
    }
}

#[test]
fn files_without_a_user_password_just_open() {
    let data = include_bytes!("data/no-user-password.pdf").to_vec();
    let document = Document::open(data).unwrap();
    assert_eq!(words(&document), "Hidden words");
    assert!(!document.permissions().copy);
}
