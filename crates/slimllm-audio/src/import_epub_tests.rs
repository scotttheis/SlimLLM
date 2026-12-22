use std::io::{Cursor, Write};
use std::path::Path;

use zip::write::SimpleFileOptions;

use crate::AudioError;
use crate::import_epub::{read_epub, read_epub_bytes};

const CONTAINER: &str = r#"<?xml version="1.0"?><container><rootfiles>
    <rootfile full-path="OPS/book.opf" media-type="application/oebps-package+xml"/>
    </rootfiles></container>"#;
const MANIFEST: &str = r#"<item id="chapter" href="chapter.xhtml"
    media-type="application/xhtml+xml"/>"#;
const SPINE: &str = r#"<itemref idref="chapter"/>"#;

fn archive(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, text) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn book(manifest: &str, spine: &str, chapters: &[(&str, &str)]) -> Vec<u8> {
    let opf = format!("<package><manifest>{manifest}</manifest><spine>{spine}</spine></package>");
    let mut entries = vec![
        ("META-INF/container.xml", CONTAINER),
        ("OPS/book.opf", &opf),
    ];
    entries.extend_from_slice(chapters);
    archive(&entries)
}

fn import_reason(bytes: &[u8]) -> String {
    match read_epub_bytes(bytes).unwrap_err() {
        AudioError::Import { reason, .. } => reason,
        error => panic!("wrong error kind: {error}"),
    }
}

#[test]
fn epub_follows_spine_resolves_hrefs_and_omits_navigation() {
    let bytes = book(
        r#"<item id="third" href="chapters/third.xhtml" media-type="application/xhtml+xml"/>
        <item id="first" href="chapters/first.xhtml" media-type="application/xhtml+xml"/>
        <item id="second" href="chapters/second%20part.xhtml#start" media-type="application/xhtml+xml"/>
        <item id="menu" href="menu.xhtml" properties="scripted nav" media-type="application/xhtml+xml"/>
        <item id="toc" href="contents.xhtml" media-type="application/xhtml+xml"/>
        <item id="contents" href="toc.xhtml" media-type="application/xhtml+xml"/>
        <item id="index" href="index.ncx" media-type="application/x-dtbncx+xml"/>"#,
        r#"<itemref idref="first"/><itemref idref="menu"/><itemref idref="second"/>
        <itemref idref="toc"/><itemref idref="contents"/><itemref idref="index"/>
        <itemref idref="third"/>"#,
        &[
            (
                "OPS/chapters/second part.xhtml",
                "<html><body><p>Second.</p></body></html>",
            ),
            ("OPS/toc.xhtml", "<html><p>TOC noise.</p></html>"),
            (
                "OPS/chapters/third.xhtml",
                "<html><body><p>Third.</p></body></html>",
            ),
            ("OPS/menu.xhtml", "<html><p>Menu noise.</p></html>"),
            ("OPS/contents.xhtml", "<html><p>Contents noise.</p></html>"),
            ("OPS/index.ncx", "<ncx><text>Index noise.</text></ncx>"),
            (
                "OPS/chapters/first.xhtml",
                "<html><body><h1>First.</h1></body></html>",
            ),
        ],
    );

    assert_eq!(
        read_epub_bytes(&bytes).unwrap().text,
        "First.\n\nSecond.\n\nThird."
    );
}

#[test]
fn epub_preserves_blocks_and_inline_text_without_scripts_styles_or_head() {
    let bytes = book(
        MANIFEST,
        SPINE,
        &[(
            "OPS/chapter.xhtml",
            r#"
        <html xmlns="http://www.w3.org/1999/xhtml"><head><title>Hidden &amp; &#65;</title>
        <style>Hidden CSS</style></head><body><h2>Small title</h2>
        <p>A <em>bright</em> day &amp; night &#33;<script>Hidden JS</script></p>
        <ul><li>One <strong>item</strong></li><li>Two</li></ul>
        <p><![CDATA[Plain <text>]]></p><style>Hidden CSS</style></body></html>"#,
        )],
    );

    assert_eq!(
        read_epub_bytes(&bytes).unwrap().text,
        "Small title\n\nA bright day & night !\n\nOne item\n\nTwo\n\nPlain <text>"
    );
}

#[test]
fn epub_reads_a_path_and_retains_it_on_import_failure() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("small.epub");
    std::fs::write(
        &path,
        book(
            MANIFEST,
            SPINE,
            &[("OPS/chapter.xhtml", "<html><p>Local book.</p></html>")],
        ),
    )
    .unwrap();
    assert_eq!(read_epub(&path).unwrap().text, "Local book.");

    std::fs::write(&path, b"damaged").unwrap();
    assert!(
        matches!(read_epub(&path), Err(AudioError::Import { path: actual, .. }) if actual == path)
    );
    let missing = Path::new("missing-test-import.epub");
    assert!(matches!(read_epub(missing), Err(AudioError::Import { path, .. }) if path == missing));
}

#[test]
fn epub_rejects_empty_and_damaged_zip_data() {
    for bytes in [b"".as_slice(), b"not a zip".as_slice()] {
        assert!(!import_reason(bytes).is_empty());
    }
    let mut bytes = book(
        MANIFEST,
        SPINE,
        &[("OPS/chapter.xhtml", "<html><p>Unique text.</p></html>")],
    );
    let offset = bytes
        .windows(11)
        .position(|part| part == b"Unique text")
        .unwrap();
    bytes[offset] = b'X';
    assert!(!import_reason(&bytes).is_empty(), "bad CRC must fail");
}

#[test]
fn epub_rejects_missing_entries_and_broken_xml() {
    let malformed = [
        archive(&[]),
        archive(&[("META-INF/container.xml", "<container>")]),
        archive(&[("META-INF/container.xml", "<container/>")]),
        archive(&[("META-INF/container.xml", CONTAINER)]),
        archive(&[
            ("META-INF/container.xml", CONTAINER),
            ("OPS/book.opf", "<package>"),
        ]),
        book(MANIFEST, SPINE, &[]),
        book(MANIFEST, "<itemref idref=\"missing\"/>", &[]),
        book(MANIFEST, SPINE, &[("OPS/chapter.xhtml", "<html><p>Open")]),
        book(
            MANIFEST,
            SPINE,
            &[("OPS/chapter.xhtml", "<html><p>Wrong</body></html>")],
        ),
    ];
    for bytes in malformed {
        assert!(!import_reason(&bytes).is_empty());
    }
}

#[test]
fn epub_normalizes_relative_paths_and_rejects_invalid_hrefs() {
    let bytes = book(
        r#"<item id="chapter" href="text/../chapter%20one.xhtml" media-type="application/xhtml+xml"/>"#,
        SPINE,
        &[("OPS/chapter one.xhtml", "<html><p>Resolved.</p></html>")],
    );
    assert_eq!(read_epub_bytes(&bytes).unwrap().text, "Resolved.");

    for href in [
        "../../../outside.xhtml",
        "bad%ZZ.xhtml",
        "/absolute.xhtml",
        "https://book.invalid/ch.xhtml",
    ] {
        let manifest =
            format!(r#"<item id="chapter" href="{href}" media-type="application/xhtml+xml"/>"#);
        assert!(!import_reason(&book(&manifest, SPINE, &[])).is_empty());
    }
}

#[test]
fn epub_skips_percent_encoded_navigation_and_unselected_content() {
    let bytes = book(
        r#"<item id="chapter" href="chapter.xhtml" media-type="application/xhtml+xml"/>
        <item id="menu" href="n%61v.xhtml" media-type="application/xhtml+xml"/>
        <item id="unused" href="unused.xhtml" media-type="application/xhtml+xml"/>"#,
        r#"<itemref idref="menu"/><itemref idref="chapter"/>"#,
        &[
            ("OPS/chapter.xhtml", "<html><p>Selected.</p></html>"),
            ("OPS/unused.xhtml", "This unselected XML is malformed."),
        ],
    );
    assert_eq!(read_epub_bytes(&bytes).unwrap().text, "Selected.");
}

#[test]
fn epub_rejects_non_element_content_outside_the_xml_root() {
    for chapter in ["<html/>&amp;", "<![CDATA[Outside]]><html/>"] {
        assert!(
            !import_reason(&book(MANIFEST, SPINE, &[("OPS/chapter.xhtml", chapter)])).is_empty()
        );
    }
}

#[test]
fn epub_reads_html_entities_through_the_html_fallback() {
    let chapter = "<html><head><title>&undeclared;</title></head><body><p>Fish&nbsp;&amp;&nbsp;chips&hellip;</p>\
                   <p>Second.</p></body></html>";
    let bytes = book(MANIFEST, SPINE, &[("OPS/chapter.xhtml", chapter)]);
    let text = read_epub_bytes(&bytes).unwrap().text;
    assert!(text.contains("Fish & chips\u{2026}"), "{text:?}");
    assert!(text.contains("Second."));
    assert!(!text.contains("undeclared"));
}

#[test]
fn epub_rejects_unknown_entities_in_container_and_opf_content() {
    let damaged_container = CONTAINER.replace("</container>", "&undeclared;</container>");
    let package =
        format!("<package><manifest>{MANIFEST}</manifest><spine>{SPINE}</spine></package>");
    let damaged_package =
        package.replace("<manifest>", "<metadata>&undeclared;</metadata><manifest>");
    for (container, package) in [
        (damaged_container.as_str(), package.as_str()),
        (CONTAINER, damaged_package.as_str()),
    ] {
        let bytes = archive(&[
            ("META-INF/container.xml", container),
            ("OPS/book.opf", package),
            ("OPS/chapter.xhtml", "<html><p>Visible.</p></html>"),
        ]);
        assert!(import_reason(&bytes).contains("undeclared"));
    }
}
