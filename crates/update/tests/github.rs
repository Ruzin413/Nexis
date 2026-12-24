//! The whole way with a server on this PC that plays GitHub.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;

use ed_update::{Error, Source, check, download};
use sha2::{Digest, Sha256};

type Answer = Arc<dyn Fn(&str, &mut TcpStream) + Send + Sync>;

/// Answers each request until the test ends.
fn serve(answer: impl Fn(&str, &mut TcpStream) + Send + Sync + 'static) -> Source {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let answer: Answer = Arc::new(answer);
    std::thread::spawn(move || {
        for stream in server.incoming() {
            let Ok(mut stream) = stream else { return };
            let answer = answer.clone();
            std::thread::spawn(move || {
                let mut head = Vec::new();
                let mut byte = [0];
                while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) > 0 {
                    head.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&head).to_string();
                // Nothing is told but the name of the program.
                assert!(
                    head.to_lowercase().contains("user-agent: nexis\r\n"),
                    "{head}"
                );
                let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
                answer(&path, &mut stream);
            });
        }
    });
    Source::local(&format!("http://127.0.0.1:{port}/")).unwrap()
}

fn send(stream: &mut TcpStream, status: &str, more: &str, body: &[u8]) {
    let length = body.len();
    let head =
        format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\n{more}Connection: close\r\n\r\n");
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}

fn hash(bytes: &[u8]) -> String {
    let hash = Sha256::digest(bytes);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A program, packed as `gzip -n` does it.
fn packed(program: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 2, 3];
    out.extend(miniz_oxide::deflate::compress_to_vec(program, 6));
    out.extend([0; 8]);
    out
}

fn latest(build: u32, program: &[u8]) -> String {
    let own = packed(program);
    format!(
        r#"{{"build":{build},"commit":"c87e8f5b","date":"2026-12-24","news":["Faster"],"program":{{
        "name":"nexis.exe.gz","size":{},"sha256":"{}","unpacked_size":{},"unpacked_sha256":"{}"}}}}"#,
        own.len(),
        hash(&own),
        program.len(),
        hash(program)
    )
}

/// Not the same byte over and over.
fn program() -> Vec<u8> {
    (0..600_000u32)
        .map(|n| (n.wrapping_mul(n) >> 7) as u8)
        .collect()
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("nexis-get-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn is_empty(&self) -> bool {
        std::fs::read_dir(&self.0).unwrap().next().is_none()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_newer_version_is_found_and_got() {
    let source = serve(|path, stream| match path {
        "/latest.json" => send(stream, "200 OK", "", latest(12, &program()).as_bytes()),
        // GitHub keeps the files elsewhere.
        "/nexis.exe.gz" => {
            let to = format!("Location: http://{}/kept\r\n", stream.local_addr().unwrap());
            send(stream, "302 Found", &to, b"")
        }
        "/kept" => send(stream, "200 OK", "", &packed(&program())),
        other => panic!("{other}"),
    });
    // The same one and an older one are no news.
    assert!(check(&source, 12).unwrap().is_none());
    assert!(check(&source, 13).unwrap().is_none());
    let latest = check(&source, 11).unwrap().unwrap();
    assert_eq!(
        (latest.build, latest.news.as_slice()),
        (12, &["Faster".to_string()][..])
    );
    let folder = Folder::new("well");
    let mut last = 0;
    let mut is_rising = true;
    let file = download(&source, &latest.program, &folder.0, |loaded| {
        is_rising &= loaded > last;
        last = loaded;
        true
    });
    assert_eq!(std::fs::read(file.unwrap()).unwrap(), program());
    assert!(is_rising && last == latest.program.size);
    // The user stops it.
    let stopped = download(&source, &latest.program, &folder.0, |_| false);
    assert!(matches!(stopped, Err(Error::Stopped)));
    assert!(folder.is_empty());
}

/// What a download says when the server sends `body` for the program.
fn broken(name: &str, promised: &[u8], body: Vec<u8>, length: Option<usize>) -> Error {
    let promise = latest(2, promised);
    let source = serve(move |path, stream| match path {
        "/latest.json" => send(stream, "200 OK", "", promise.as_bytes()),
        _ => {
            let length = length.unwrap_or(body.len());
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n");
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    let folder = Folder::new(name);
    let latest = check(&source, 1).unwrap().unwrap();
    let error = download(&source, &latest.program, &folder.0, |_| true).unwrap_err();
    // Nothing of it is left.
    assert!(folder.is_empty(), "{name}");
    error
}

#[test]
fn damaged_downloads_are_thrown_away() {
    let good = program();
    let mut other = good.clone();
    other[400_000] ^= 1;
    let mut cut = packed(&good);
    cut.truncate(cut.len() / 2);
    let is_damaged = |error| matches!(error, Error::Damaged);
    assert!(is_damaged(broken("other", &good, packed(&other), None)));
    assert!(is_damaged(broken("cut", &good, cut.clone(), None)));
    // The connection ends before the length that was said.
    let whole = Some(packed(&good).len());
    assert!(matches!(
        broken("lost", &good, cut, whole),
        Error::NoNetwork | Error::Damaged
    ));
    assert!(is_damaged(broken(
        "page",
        &good,
        b"<html>Sorry</html>".to_vec(),
        None
    )));
    // More than was said, packed and unpacked.
    let mut long = packed(&good);
    long.extend([0; 5000]);
    assert!(is_damaged(broken("long", &good, long, None)));
    assert!(is_damaged(broken(
        "bomb",
        &good[..1000],
        packed(&vec![0; 50_000_000]),
        None
    )));
}

#[test]
fn a_foreign_address_is_not_followed() {
    let source = serve(|_, stream| {
        let to = "Location: http://example.org/nexis.exe\r\n";
        send(stream, "302 Found", to, b"")
    });
    assert!(matches!(check(&source, 1), Err(Error::Foreign)));
    // Nor one that leads round and round.
    let source = serve(|_, stream| {
        let to = format!(
            "Location: http://{}/again\r\n",
            stream.local_addr().unwrap()
        );
        send(stream, "302 Found", &to, b"")
    });
    assert!(matches!(check(&source, 1), Err(Error::Server(_))));
}

#[test]
fn what_is_not_there_is_no_harm() {
    // While the release is made anew.
    let source = serve(|_, stream| send(stream, "404 Not Found", "", b"Not Found"));
    assert!(matches!(check(&source, 1), Err(Error::NotThere)));
    let source = serve(|_, stream| send(stream, "503 Busy", "", b""));
    assert!(matches!(check(&source, 1), Err(Error::Server(503))));
    let source = serve(|_, stream| send(stream, "200 OK", "", &vec![b' '; 100_000]));
    assert!(matches!(check(&source, 1), Err(Error::Damaged)));
    // Nobody answers there.
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let source = Source::local(&format!("http://127.0.0.1:{port}/")).unwrap();
    assert!(matches!(check(&source, 1), Err(Error::NoNetwork)));
}
