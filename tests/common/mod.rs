//! Shared by several test files.

use std::fs;
use std::io::Write;
use std::path::Path;

const HEAD: &str = r#"<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>t</title></head>"#;

/// A small EPUB with one document per chapter and a table of contents.
pub fn epub(path: &Path, chapters: &[&str]) {
    let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut put = |name: &str, body: &str| {
        zip.start_file(name, stored).unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    };
    put("mimetype", "application/epub+zip");
    put(
        "META-INF/container.xml",
        r#"<container xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#,
    );
    let items: String = (0..chapters.len())
        .map(|i| {
            format!(r#"<item id="c{i}" href="ch{i}.xhtml" media-type="application/xhtml+xml"/>"#)
        })
        .collect();
    let refs: String = (0..chapters.len())
        .map(|i| format!(r#"<itemref idref="c{i}"/>"#))
        .collect();
    put(
        "OEBPS/content.opf",
        &format!(
            r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0"><manifest>{items}<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/></manifest><spine>{refs}</spine></package>"#
        ),
    );
    // A table of contents: one part holding a chapter per document.
    let chapters_li: String = (0..chapters.len())
        .map(|i| format!(r#"<li><a href="ch{i}.xhtml">Chapter {}</a></li>"#, i + 1))
        .collect();
    put(
        "OEBPS/nav.xhtml",
        &format!(
            r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body><nav epub:type="toc"><ol><li><span>Part One</span><ol>{chapters_li}</ol></li></ol></nav></body></html>"#
        ),
    );
    for (i, body) in chapters.iter().enumerate() {
        put(
            &format!("OEBPS/ch{i}.xhtml"),
            &format!("{HEAD}<body>{body}</body></html>"),
        );
    }
    zip.finish().unwrap();
}
