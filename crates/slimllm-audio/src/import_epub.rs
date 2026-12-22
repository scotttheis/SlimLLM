//! EPUB text in spine order, read from bounded, individually named ZIP entries.

use std::collections::HashMap;
use std::io::{Cursor, Read, Seek};
use std::path::Path;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::{AudioError, Result};

const ENTRY_LIMIT: u64 = 8 * 1024 * 1024;
const TOTAL_LIMIT: u64 = 64 * 1024 * 1024;
type Parsed<T> = std::result::Result<T, String>;

/// The readable XHTML content of an EPUB, with blank lines between blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpubText {
    pub text: String,
}

/// Read an EPUB without creating any files from its archive entries.
pub fn read_epub(path: &Path) -> Result<EpubText> {
    let file = std::fs::File::open(path).map_err(|error| import_error(path, error))?;
    read_archive(file).map_err(|reason| import_error(path, reason))
}

/// Read an EPUB held in memory. Errors identify the input as `<epub bytes>`.
pub fn read_epub_bytes(bytes: &[u8]) -> Result<EpubText> {
    read_archive(Cursor::new(bytes))
        .map_err(|reason| import_error(Path::new("<epub bytes>"), reason))
}

fn import_error(path: &Path, reason: impl ToString) -> AudioError {
    AudioError::Import {
        path: path.to_path_buf(),
        reason: reason.to_string(),
    }
}

struct Entries<R> {
    archive: zip::ZipArchive<R>,
    total: u64,
}

impl<R: Read + Seek> Entries<R> {
    fn read(&mut self, name: &str) -> Parsed<String> {
        let mut entry = self
            .archive
            .by_name(name)
            .map_err(|e| format!("{name}: {e}"))?;
        if entry.size() > ENTRY_LIMIT || entry.size() > TOTAL_LIMIT - self.total {
            return Err(format!("{name}: uncompressed EPUB size limit exceeded"));
        }
        let mut bytes = Vec::new();
        (&mut entry)
            .take(ENTRY_LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("{name}: {e}"))?;
        let size = bytes.len() as u64;
        if size > ENTRY_LIMIT || size > TOTAL_LIMIT - self.total {
            return Err(format!("{name}: uncompressed EPUB size limit exceeded"));
        }
        self.total += size;
        String::from_utf8(bytes).map_err(|e| format!("{name}: invalid UTF-8 XML: {e}"))
    }
}

fn read_archive(reader: impl Read + Seek) -> Parsed<EpubText> {
    let mut entries = Entries {
        archive: zip::ZipArchive::new(reader).map_err(|e| e.to_string())?,
        total: 0,
    };
    let container = entries.read("META-INF/container.xml")?;
    let mut opf = None;
    visit_xml(&container, |event| {
        if let Event::Start(element) = event
            && element.local_name().into_inner() == "rootfile"
            && opf.is_none()
        {
            opf = Some(attribute(&element, "full-path")?);
        }
        Ok(())
    })?;
    let opf = resolve_path("", &opf.ok_or("container.xml has no rootfile")?)?;
    let package = entries.read(&opf)?;
    let (manifest, spine) = package_items(&package)?;
    let directory = opf.rsplit_once('/').map_or("", |(directory, _)| directory);
    let mut chapters = Vec::new();
    for id in spine {
        let item = manifest
            .get(&id)
            .ok_or_else(|| format!("spine item '{id}' is missing"))?;
        if item.navigation || navigation_name(&id) || navigation_name(&item.href) {
            continue;
        }
        let name = resolve_path(directory, &item.href)?;
        if navigation_name(&name) || name.to_ascii_lowercase().ends_with(".ncx") {
            continue;
        }
        let chapter = chapter_text(&entries.read(&name)?)?;
        if !chapter.is_empty() {
            chapters.push(chapter);
        }
    }
    Ok(EpubText {
        text: chapters.join("\n\n"),
    })
}

struct Item {
    href: String,
    navigation: bool,
}

fn package_items(xml: &str) -> Parsed<(HashMap<String, Item>, Vec<String>)> {
    let mut manifest = HashMap::new();
    let mut spine = Vec::new();
    let mut parents = Vec::new();
    visit_xml(xml, |event| {
        match event {
            Event::Start(element) => {
                let name = element.local_name().into_inner().to_owned();
                let parent = parents.last().map(String::as_str);
                if name == "item" && parent == Some("manifest") {
                    let attributes = attributes(&element)?;
                    let id = required(&attributes, "id")?;
                    let href = required(&attributes, "href")?;
                    let navigation = attributes.get("properties").is_some_and(|value| {
                        value.split_whitespace().any(|property| property == "nav")
                    }) || attributes
                        .get("media-type")
                        .is_some_and(|value| value == "application/x-dtbncx+xml")
                        || href.to_ascii_lowercase().ends_with(".ncx");
                    if manifest
                        .insert(id.clone(), Item { href, navigation })
                        .is_some()
                    {
                        return Err(format!("duplicate manifest id '{id}'"));
                    }
                } else if name == "itemref" && parent == Some("spine") {
                    spine.push(attribute(&element, "idref")?);
                }
                parents.push(name);
            }
            Event::End(_) => {
                parents.pop();
            }
            _ => {}
        }
        Ok(())
    })?;
    if spine.is_empty() {
        return Err("EPUB package has no spine items".to_owned());
    }
    Ok((manifest, spine))
}

fn attributes(element: &BytesStart<'_>) -> Parsed<HashMap<String, String>> {
    element
        .attributes()
        .map(|attribute| {
            let attribute = attribute.map_err(|e| e.to_string())?;
            let value = attribute
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .map_err(|e| e.to_string())?
                .into_owned();
            Ok((attribute.key.local_name().into_inner().to_owned(), value))
        })
        .collect()
}

fn required(attributes: &HashMap<String, String>, name: &str) -> Parsed<String> {
    attributes
        .get(name)
        .filter(|value| !value.is_empty())
        .cloned()
        .ok_or_else(|| format!("missing '{name}' attribute"))
}

fn attribute(element: &BytesStart<'_>, name: &str) -> Parsed<String> {
    required(&attributes(element)?, name)
}

fn navigation_name(name: &str) -> bool {
    let name = name.split(['#', '?']).next().map_or("", |name| name);
    let name = name.rsplit('/').next().map_or(name, |name| name);
    name.to_ascii_lowercase()
        .split(|character: char| !character.is_ascii_alphanumeric())
        .any(|part| matches!(part, "nav" | "toc"))
}

fn resolve_path(directory: &str, href: &str) -> Parsed<String> {
    let href = href.split(['#', '?']).next().map_or("", |href| href);
    let mut decoded = Vec::new();
    let mut input = href.bytes();
    while let Some(byte) = input.next() {
        if byte == b'%' {
            let high = input.next().and_then(|b| char::from(b).to_digit(16));
            let low = input.next().and_then(|b| char::from(b).to_digit(16));
            match (high, low) {
                (Some(high), Some(low)) => decoded.push((high * 16 + low) as u8),
                _ => return Err("invalid percent-escaped EPUB path".to_owned()),
            }
        } else {
            decoded.push(byte);
        }
    }
    let decoded = String::from_utf8(decoded).map_err(|e| e.to_string())?;
    if decoded.is_empty() || decoded.starts_with('/') || decoded.contains(['\\', ':', '\0']) {
        return Err("invalid EPUB entry path".to_owned());
    }
    let mut parts: Vec<_> = directory
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    for part in decoded.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err("EPUB path escapes the archive root".to_owned());
                }
            }
            _ => parts.push(part),
        }
    }
    Ok(parts.join("/"))
}

// Expand empty elements so each consumer sees balanced Start/End events.
fn visit_xml(xml: &str, mut visit: impl FnMut(Event<'_>) -> Parsed<()>) -> Parsed<()> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().expand_empty_elements = true;
    let mut depth = 0;
    let mut roots = 0;
    loop {
        let event = reader.read_event().map_err(|e| e.to_string())?;
        match &event {
            Event::Start(element) => {
                if depth == 0 {
                    roots += 1;
                }
                depth += 1;
                attributes(element)?;
            }
            Event::End(_) => {
                depth -= 1;
            }
            Event::Text(text) if depth == 0 && !text.trim().is_empty() => {
                return Err("text outside the XML root".to_owned());
            }
            Event::GeneralRef(_) | Event::CData(_) if depth == 0 => {
                return Err("content outside the XML root".to_owned());
            }
            Event::GeneralRef(value) => {
                if value
                    .resolve_char_ref()
                    .map_err(|e| e.to_string())?
                    .is_none()
                    && quick_xml::escape::resolve_predefined_entity(value).is_none()
                {
                    return Err(format!("unknown XML entity '&{};'", &**value));
                }
            }
            Event::Eof => break,
            _ => {}
        }
        visit(event)?;
    }
    if depth != 0 || roots != 1 {
        return Err("XML must have one complete root element".to_owned());
    }
    Ok(())
}

fn xhtml_text(xml: &str) -> Parsed<String> {
    let mut blocks = Vec::new();
    let mut text = String::new();
    let mut hidden = 0;
    visit_xml(xml, |event| {
        match event {
            Event::Start(element) => {
                let name = element.local_name();
                let name = name.into_inner();
                if hidden > 0 || matches!(name, "head" | "script" | "style") {
                    hidden += 1;
                } else if block(name) {
                    finish_block(&mut text, &mut blocks);
                } else if name == "br" {
                    text.push(' ');
                }
            }
            Event::End(element) => {
                if hidden > 0 {
                    hidden -= 1;
                } else if block(element.local_name().into_inner()) {
                    finish_block(&mut text, &mut blocks);
                }
            }
            Event::Text(value) if hidden == 0 => text.push_str(&value),
            Event::CData(value) if hidden == 0 => text.push_str(&value),
            Event::GeneralRef(value) if hidden == 0 => {
                if let Some(character) = value.resolve_char_ref().map_err(|e| e.to_string())? {
                    text.push(character);
                } else if let Some(value) = quick_xml::escape::resolve_predefined_entity(&value) {
                    text.push_str(value);
                } else {
                    return Err(format!("unknown XML entity '&{};'", &*value));
                }
            }
            _ => {}
        }
        Ok(())
    })?;
    finish_block(&mut text, &mut blocks);
    Ok(blocks.join("\n\n"))
}

fn block(name: &str) -> bool {
    matches!(name, "p" | "li" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

fn finish_block(text: &mut String, blocks: &mut Vec<String>) {
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if !normalized.is_empty() {
        blocks.push(normalized);
    }
    text.clear();
}

/// Real EPUB chapters often use HTML entities such as `&nbsp;` that strict XML does not know.
/// Only that one failure falls back to the HTML parser; every other XML error stays an error.
fn chapter_text(xml: &str) -> Parsed<String> {
    match xhtml_text(xml) {
        Err(reason) if reason.starts_with("unknown XML entity") => {
            let text = crate::paste::html_to_text(xml);
            Ok(text
                .split("\n\n")
                .map(str::trim)
                .filter(|b| !b.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n"))
        }
        other => other,
    }
}
