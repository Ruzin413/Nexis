//! Builds small PDF files by hand.

#![allow(dead_code)]

pub mod fonts;
pub mod raster;

/// `N 0 obj ... endobj` for each body, a cross-reference table and a trailer.
/// Object numbers count from 1.
pub fn pdf(bodies: &[&str], trailer: &str) -> Vec<u8> {
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in bodies.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{body}\nendobj\n", index + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", bodies.len() + 1).bytes());
    for offset in offsets {
        out.extend(format!("{offset:010} 00000 n \n").bytes());
    }
    let size = bodies.len() + 1;
    out.extend(format!("trailer\n<</Size {size}{trailer}>>\nstartxref\n{xref}\n%%EOF\n").bytes());
    out
}

pub fn stream(dict: &str, data: &str) -> String {
    format!(
        "<<{dict}/Length {}>>\nstream\n{data}\nendstream",
        data.len()
    )
}

/// A one-page file with this content and these font objects (from 5 on).
pub fn page_with_fonts(content: &str, fonts: &str, more: &[&str]) -> Vec<u8> {
    let page = format!(
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Contents 4 0 R\
         /Resources<</Font<<{fonts}>>>>>>"
    );
    let content = stream("", content);
    let mut bodies = vec![
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Kids[3 0 R]/Count 1>>",
        &page,
        &content,
    ];
    bodies.extend(more);
    pdf(&bodies, "/Root 1 0 R")
}
