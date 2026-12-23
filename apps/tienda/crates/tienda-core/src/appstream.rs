//! The AppStream catalogue flatpak downloads for a remote: the applications in it, with their
//! texts in the person's language. The file is large and comes from outside, so it is read as a
//! stream, and whatever cannot be understood is skipped.

use std::io::BufRead;

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};

use crate::model::{Block, Category, Info, Release, Shot};

/// Releases kept per app: the page shows only the latest ones.
const RELEASES: usize = 3;
const SCREENSHOTS: usize = 8;

/// One application of the catalogue.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Component {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub categories: Vec<Category>,
    /// The file name of the cached icon.
    pub icon: String,
    /// `app/<id>/<arch>/<branch>`.
    pub bundle: String,
    pub info: Info,
}

/// How good a translation is: the person's language, then the untranslated text.
fn rank(lang: Option<&str>, wanted: &str) -> Option<u8> {
    match lang {
        None => Some(1),
        Some(l) if !wanted.is_empty() && (l == wanted || l.starts_with(&format!("{wanted}_"))) => {
            Some(2)
        }
        Some(_) => None,
    }
}

#[derive(Default)]
struct Picked {
    rank: u8,
    text: String,
}

impl Picked {
    fn offer(&mut self, rank: u8, text: String) {
        if rank > self.rank && !text.is_empty() {
            self.rank = rank;
            self.text = text;
        }
    }
}

fn attribute(element: &BytesStart, name: &str) -> Option<String> {
    let found = element.try_get_attribute(name).ok().flatten()?;
    found
        .normalized_value(XmlVersion::Implicit1_0)
        .ok()
        .map(|v| v.into_owned())
}

struct Parser<R: BufRead> {
    reader: Reader<R>,
    buffer: Vec<u8>,
    lang: String,
}

impl<R: BufRead> Parser<R> {
    fn next(&mut self) -> Option<Event<'static>> {
        self.buffer.clear();
        match self.reader.read_event_into(&mut self.buffer) {
            Ok(Event::Eof) | Err(_) => None,
            Ok(event) => Some(event.into_owned()),
        }
    }

    /// All the text inside the element just opened, with its inline markup flattened.
    fn text(&mut self) -> String {
        let mut depth = 0;
        let mut out = String::new();
        while let Some(event) = self.next() {
            match event {
                Event::Text(t) => out.push_str(&t.decode().unwrap_or_default()),
                Event::CData(t) => out.push_str(&t.decode().unwrap_or_default()),
                Event::GeneralRef(r) => {
                    let name = r.decode().unwrap_or_default();
                    match r.resolve_char_ref() {
                        Ok(Some(c)) => out.push(c),
                        _ => out.push_str(
                            quick_xml::escape::resolve_predefined_entity(&name).unwrap_or(""),
                        ),
                    }
                }
                Event::Start(_) => depth += 1,
                Event::End(_) if depth == 0 => break,
                Event::End(_) => depth -= 1,
                _ => {}
            }
        }
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn skip(&mut self) {
        let mut depth = 0;
        while let Some(event) = self.next() {
            match event {
                Event::Start(_) => depth += 1,
                Event::End(_) if depth == 0 => break,
                Event::End(_) => depth -= 1,
                _ => {}
            }
        }
    }

    /// Calls `each` for every child element until the current one ends. A child that `each`
    /// does not read is skipped.
    fn children(&mut self, mut each: impl FnMut(&mut Self, &BytesStart, bool) -> bool) {
        while let Some(event) = self.next() {
            match event {
                Event::Start(element) => {
                    if !each(self, &element, false) {
                        self.skip();
                    }
                }
                Event::Empty(element) => {
                    each(self, &element, true);
                }
                Event::End(_) => break,
                _ => {}
            }
        }
    }

    /// `<p>` and `<li>` blocks of a description, in the best language there is for each.
    fn blocks(&mut self) -> Vec<Block> {
        let mut plain = Vec::new();
        let mut translated = Vec::new();
        let outer = attribute_lang_rank(None, &self.lang);
        self.block_list(outer, &mut plain, &mut translated);
        if translated.is_empty() {
            plain
        } else {
            translated
        }
    }

    fn block_list(&mut self, outer: u8, plain: &mut Vec<Block>, translated: &mut Vec<Block>) {
        let lang = self.lang.clone();
        self.children(|parser, element, empty| {
            if empty {
                return true;
            }
            let own = attribute(element, "xml:lang");
            let Some(found) = rank(own.as_deref(), &lang) else {
                return false;
            };
            let found = found.max(outer);
            match element.name().as_ref() {
                b"p" | b"li" => {
                    let item = element.name().as_ref() == b"li";
                    let text = parser.text();
                    if !text.is_empty() {
                        let block = if item {
                            Block::Item(text)
                        } else {
                            Block::Paragraph(text)
                        };
                        if found > 1 {
                            translated.push(block);
                        } else {
                            plain.push(block);
                        }
                    }
                    true
                }
                b"ul" | b"ol" => {
                    parser.block_list(found, plain, translated);
                    true
                }
                _ => false,
            }
        });
    }

    fn component(&mut self) -> Component {
        let mut component = Component::default();
        let (mut name, mut summary) = (Picked::default(), Picked::default());
        let mut developer = Picked::default();
        let mut icon_width = 0;
        let lang = self.lang.clone();
        self.children(|p, element, empty| {
            let language = attribute(element, "xml:lang");
            let tag = element.name().as_ref().to_vec();
            match tag.as_slice() {
                b"id" if !empty => component.id = p.text(),
                b"name" | b"summary" | b"developer_name" if !empty => {
                    let Some(found) = rank(language.as_deref(), &lang) else {
                        return false;
                    };
                    let text = p.text();
                    match tag.as_slice() {
                        b"name" => name.offer(found, text),
                        b"summary" => summary.offer(found, text),
                        _ => developer.offer(found, text),
                    }
                }
                b"developer" if !empty => p.children(|p, element, empty| {
                    if element.name().as_ref() != b"name" || empty {
                        return false;
                    }
                    let language = attribute(element, "xml:lang");
                    let Some(found) = rank(language.as_deref(), &lang) else {
                        return false;
                    };
                    let text = p.text();
                    developer.offer(found, text);
                    true
                }),
                b"description" if !empty => {
                    if language.is_none() {
                        component.info.description = p.blocks();
                    } else if rank(language.as_deref(), &lang).is_some() {
                        let blocks = p.blocks();
                        if !blocks.is_empty() {
                            component.info.description = blocks;
                        }
                    } else {
                        return false;
                    }
                }
                b"icon" if !empty => {
                    let cached = attribute(element, "type").as_deref() == Some("cached");
                    let width: u32 = attribute(element, "width")
                        .and_then(|w| w.parse().ok())
                        .unwrap_or(64);
                    let file = p.text();
                    // A plain file name only: it is joined to the icons folder.
                    if cached && width > icon_width && !file.contains('/') && !file.starts_with('.')
                    {
                        icon_width = width;
                        component.icon = file;
                    }
                }
                b"categories" if !empty => p.children(|p, _, empty| {
                    if empty {
                        return true;
                    }
                    if let Some(category) = Category::parse(&p.text()) {
                        if !component.categories.contains(&category) {
                            component.categories.push(category);
                        }
                    }
                    true
                }),
                b"keywords" if !empty => {
                    if rank(language.as_deref(), &lang).is_none() {
                        return false;
                    }
                    p.children(|p, _, empty| {
                        if !empty {
                            let word = p.text();
                            component.info.keywords.push(word);
                        }
                        true
                    });
                }
                b"project_license" if !empty => component.info.license = p.text(),
                b"url" if !empty => {
                    let kind = attribute(element, "type");
                    let address = p.text();
                    match kind.as_deref() {
                        Some("homepage") => component.info.homepage = address,
                        Some("donation") => component.info.donation = address,
                        _ => {}
                    }
                }
                b"bundle" if !empty => {
                    let flatpak = attribute(element, "type").as_deref() == Some("flatpak");
                    let reference = p.text();
                    if flatpak {
                        component.bundle = reference;
                    }
                }
                b"screenshots" if !empty => component.info.screenshots = p.screenshots(),
                b"releases" if !empty => component.info.releases = p.releases(),
                _ => return false,
            }
            true
        });
        component.name = name.text;
        component.summary = summary.text;
        component.info.developer = developer.text;
        component
    }

    fn screenshots(&mut self) -> Vec<Shot> {
        let mut shots = Vec::new();
        self.children(|p, _, empty| {
            if empty {
                return true;
            }
            let mut shot = Shot::default();
            let mut best = u32::MAX;
            p.children(|p, element, empty| {
                if element.name().as_ref() != b"image" || empty {
                    return false;
                }
                let thumbnail = attribute(element, "type").as_deref() == Some("thumbnail");
                let width: u32 = attribute(element, "width")
                    .and_then(|w| w.parse().ok())
                    .unwrap_or(0);
                let address = p.text();
                if !address.starts_with("https://") {
                    return true;
                }
                if thumbnail {
                    let off = width.abs_diff(752);
                    if off < best {
                        best = off;
                        shot.thumbnail = address;
                    }
                } else {
                    shot.full = address;
                }
                true
            });
            if shot.thumbnail.is_empty() {
                shot.thumbnail = shot.full.clone();
            }
            if !shot.thumbnail.is_empty() && shots.len() < SCREENSHOTS {
                shots.push(shot);
            }
            true
        });
        shots
    }

    fn releases(&mut self) -> Vec<Release> {
        let mut releases = Vec::new();
        self.children(|p, element, empty| {
            let release = Release {
                version: attribute(element, "version").unwrap_or_default(),
                timestamp: attribute(element, "timestamp")
                    .and_then(|t| t.parse().ok())
                    .unwrap_or(0),
                notes: Vec::new(),
            };
            let wanted = releases.len() < RELEASES && !release.version.is_empty();
            if !wanted {
                return false;
            }
            let mut release = release;
            if !empty {
                p.children(|p, element, empty| {
                    if element.name().as_ref() != b"description" || empty {
                        return false;
                    }
                    release.notes = p.blocks();
                    true
                });
            }
            releases.push(release);
            true
        });
        releases
    }
}

fn attribute_lang_rank(lang: Option<&str>, wanted: &str) -> u8 {
    rank(lang, wanted).unwrap_or(0)
}

/// Every desktop application in the catalogue, with texts in `lang` (`es`, or empty for English)
/// where they are translated.
pub fn parse(source: impl BufRead, lang: &str) -> Vec<Component> {
    let mut reader = Reader::from_reader(source);
    reader.config_mut().check_end_names = false;
    let mut parser = Parser {
        reader,
        buffer: Vec::new(),
        lang: lang.to_string(),
    };
    let mut found = Vec::new();
    while let Some(event) = parser.next() {
        if let Event::Start(element) = event {
            if element.name().as_ref() == b"component" {
                let kind = attribute(&element, "type").unwrap_or_default();
                if matches!(kind.as_str(), "desktop-application" | "desktop" | "") {
                    let component = parser.component();
                    if !component.id.is_empty()
                        && !component.name.is_empty()
                        && component.bundle.starts_with("app/")
                    {
                        found.push(component);
                    }
                } else {
                    parser.skip();
                }
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<components version="0.16" origin="flathub">
  <component type="desktop-application">
    <id>org.example.Paint</id>
    <name>Paint</name>
    <name xml:lang="es">Pintar</name>
    <name xml:lang="fr">Peindre</name>
    <summary>Draw &amp; edit</summary>
    <developer id="org.example"><name>Example &#38; Co</name></developer>
    <description><p>Draw <code>things</code>.</p><p xml:lang="es">Dibuja cosas.</p><ul><li>Layers</li><li xml:lang="es">Capas</li></ul></description>
    <icon type="cached" width="64" height="64">org.example.Paint.png</icon>
    <icon type="cached" width="128" height="128">org.example.Paint.png</icon>
    <categories><category>Graphics</category><category>2DGraphics</category></categories>
    <keywords><keyword>brush</keyword></keywords>
    <project_license>GPL-3.0-or-later</project_license>
    <url type="bugtracker">https://bugs.example</url>
    <url type="homepage">https://example.org</url>
    <url type="donation">https://example.org/give</url>
    <screenshots>
      <screenshot type="default">
        <image type="source" width="1920">https://img.example/full.png</image>
        <image type="thumbnail" width="1248">https://img.example/1248.png</image>
        <image type="thumbnail" width="752">https://img.example/752.png</image>
      </screenshot>
      <screenshot><image type="source">http://insecure.example/x.png</image></screenshot>
    </screenshots>
    <releases>
      <release version="2.0" timestamp="1790000000"><description><p>Faster.</p></description></release>
      <release version="1.0" timestamp="1700000000"/>
    </releases>
    <bundle type="flatpak" runtime="org.gnome.Platform/x86_64/47">app/org.example.Paint/x86_64/stable</bundle>
  </component>
  <component type="runtime"><id>org.gnome.Platform</id><name>GNOME</name></component>
  <component type="desktop-application">
    <id>org.example.Broken</id><name>Broken</name>
    <bundle type="flatpak">app/org.example.Broken/x86_64/stable</bundle>
  </component>
</components>"#;

    #[test]
    fn reads_apps_in_spanish() {
        let apps = parse(XML.as_bytes(), "es");
        assert_eq!(apps.len(), 2);
        let paint = &apps[0];
        assert_eq!(paint.name, "Pintar");
        assert_eq!(paint.summary, "Draw & edit");
        assert_eq!(paint.info.developer, "Example & Co");
        assert_eq!(
            paint.info.description,
            vec![
                Block::Paragraph("Dibuja cosas.".into()),
                Block::Item("Capas".into())
            ]
        );
        assert_eq!(paint.icon, "org.example.Paint.png");
        assert_eq!(paint.categories, vec![Category::Graphics]);
        assert_eq!(paint.info.homepage, "https://example.org");
        assert_eq!(paint.info.donation, "https://example.org/give");
        assert_eq!(paint.info.screenshots.len(), 1);
        assert_eq!(
            paint.info.screenshots[0].thumbnail,
            "https://img.example/752.png"
        );
        assert_eq!(
            paint.info.screenshots[0].full,
            "https://img.example/full.png"
        );
        assert_eq!(paint.info.releases[0].version, "2.0");
        assert_eq!(
            paint.info.releases[0].notes,
            vec![Block::Paragraph("Faster.".into())]
        );
        assert_eq!(paint.bundle, "app/org.example.Paint/x86_64/stable");
    }

    #[test]
    fn english_when_no_language_is_asked() {
        let apps = parse(XML.as_bytes(), "");
        assert_eq!(apps[0].name, "Paint");
        assert_eq!(
            apps[0].info.description,
            vec![
                Block::Paragraph("Draw things.".into()),
                Block::Item("Layers".into())
            ]
        );
    }

    #[test]
    fn a_cut_off_file_keeps_what_was_read() {
        let cut = &XML[..XML.find("org.gnome.Platform</id>").unwrap()];
        assert_eq!(parse(cut.as_bytes(), "").len(), 1);
    }
}
