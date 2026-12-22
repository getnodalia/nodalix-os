//! iCalendar (RFC 5545) as a tree of components and properties.
//!
//! An item is kept whole as it was read: editing changes only the properties that are edited, so
//! what this app does not show (attendees, extensions of other programs) survives a save.

/// Text longer than this is not an event or a task; it is refused before it is parsed.
const LIMIT: usize = 2 * 1024 * 1024;
/// Components inside components, at most.
const DEPTH: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Property {
    /// In capitals.
    pub name: String,
    /// The parameters as written, without the leading `;`, such as `TZID=Europe/Madrid`.
    pub params: String,
    /// The value as written (text values stay escaped).
    pub value: String,
}

impl Property {
    /// The value of a parameter, without quotes.
    pub fn param(&self, wanted: &str) -> Option<&str> {
        split_unquoted(&self.params, ';').into_iter().find_map(|p| {
            let (name, value) = p.split_once('=')?;
            name.eq_ignore_ascii_case(wanted)
                .then(|| value.trim_matches('"'))
        })
    }

    /// A text value with its escapes undone.
    pub fn text(&self) -> String {
        unescape(&self.value)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Component {
    /// In capitals: `VEVENT`, `VTODO`, `VALARM`…
    pub name: String,
    pub properties: Vec<Property>,
    pub children: Vec<Component>,
}

impl Component {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            ..Self::default()
        }
    }

    pub fn get(&self, name: &str) -> Option<&Property> {
        self.properties.iter().find(|p| p.name == name)
    }

    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Property> {
        self.properties.iter().filter(move |p| p.name == name)
    }

    /// The unescaped text of a property, empty when it is not there.
    pub fn text(&self, name: &str) -> String {
        self.get(name).map(Property::text).unwrap_or_default()
    }

    /// Replaces every property called `name` with this one.
    pub fn set(&mut self, name: &str, params: &str, value: &str) {
        let property = Property {
            name: name.to_string(),
            params: params.to_string(),
            value: value.to_string(),
        };
        match self.properties.iter().position(|p| p.name == name) {
            Some(at) => {
                self.properties[at] = property;
                let mut index = 0;
                self.properties.retain(|p| {
                    let keep = p.name != name || index <= at;
                    index += 1;
                    keep
                });
            }
            None => self.properties.push(property),
        }
    }

    /// Sets a text property, escaping it; empty text removes the property.
    pub fn set_text(&mut self, name: &str, text: &str) {
        if text.is_empty() {
            self.remove(name);
        } else {
            self.set(name, "", &escape(text));
        }
    }

    pub fn add(&mut self, name: &str, params: &str, value: &str) {
        self.properties.push(Property {
            name: name.to_string(),
            params: params.to_string(),
            value: value.to_string(),
        });
    }

    pub fn remove(&mut self, name: &str) {
        self.properties.retain(|p| p.name != name);
    }

    /// The first component of this kind, here or below.
    pub fn find(&self, name: &str) -> Option<&Component> {
        if self.name == name {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find(name))
    }

    /// The components of this kind, here or below, taken out of the tree.
    pub fn into_all(self, name: &str, out: &mut Vec<Component>) {
        if self.name == name {
            out.push(self);
        } else {
            for child in self.children {
                child.into_all(name, out);
            }
        }
    }

    /// Writes the component with CRLF line ends and long lines folded.
    pub fn serialize(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut String) {
        fold(out, &format!("BEGIN:{}", self.name));
        for p in &self.properties {
            let separator = if p.params.is_empty() { "" } else { ";" };
            fold(
                out,
                &format!("{}{separator}{}:{}", p.name, p.params, p.value),
            );
        }
        for child in &self.children {
            child.write(out);
        }
        fold(out, &format!("END:{}", self.name));
    }
}

/// Splits at `separator`, except inside double quotes.
fn split_unquoted(text: &str, separator: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut quoted = false;
    for (at, c) in text.char_indices() {
        if c == '"' {
            quoted = !quoted;
        } else if c == separator && !quoted {
            parts.push(&text[start..at]);
            start = at + c.len_utf8();
        }
    }
    parts.push(&text[start..]);
    parts
}

fn fold(out: &mut String, line: &str) {
    let mut width = 0;
    for c in line.chars() {
        if width + c.len_utf8() > 75 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(c);
        width += c.len_utf8();
    }
    out.push_str("\r\n");
}

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c if c.is_control() && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

pub fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// Reads the first component of `text`. Lines that are not properties are skipped, and `None` is
/// returned when there is no complete component.
pub fn parse(text: &str) -> Option<Component> {
    if text.len() > LIMIT {
        return None;
    }
    let mut unfolded: Vec<String> = Vec::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        match (line.strip_prefix([' ', '\t']), unfolded.last_mut()) {
            (Some(rest), Some(last)) => last.push_str(rest),
            _ => unfolded.push(line.to_string()),
        }
    }
    let mut open: Vec<Component> = Vec::new();
    for line in &unfolded {
        let Some(property) = property(line) else {
            continue;
        };
        match property.name.as_str() {
            "BEGIN" => {
                if open.len() >= DEPTH {
                    return None;
                }
                open.push(Component::new(&property.value.trim().to_ascii_uppercase()));
            }
            "END" => {
                let done = open.pop()?;
                if !done.name.eq_ignore_ascii_case(property.value.trim()) {
                    return None;
                }
                match open.last_mut() {
                    Some(parent) => parent.children.push(done),
                    None => return Some(done),
                }
            }
            _ => open.last_mut()?.properties.push(property),
        }
    }
    None
}

fn property(line: &str) -> Option<Property> {
    let head = split_unquoted(line, ':');
    if head.len() < 2 {
        return None;
    }
    let value = &line[head[0].len() + 1..];
    let (name, params) = head[0].split_once(';').unwrap_or((head[0], ""));
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    Some(Property {
        name: name.to_ascii_uppercase(),
        params: params.to_string(),
        value: value.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVENT: &str = "BEGIN:VEVENT\r\nUID:a1\r\nSUMMARY:Lunch\\, with\\nAna\r\nDTSTART;TZID=\"Europe/Madrid\":20270105T140000\r\nX-THEIRS;A=1:kept\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT10M\r\nEND:VALARM\r\nEND:VEVENT\r\n";

    #[test]
    fn a_component_round_trips() {
        let event = parse(EVENT).unwrap();
        assert_eq!(event.name, "VEVENT");
        assert_eq!(event.text("SUMMARY"), "Lunch, with\nAna");
        let start = event.get("DTSTART").unwrap();
        assert_eq!(start.param("TZID"), Some("Europe/Madrid"));
        assert_eq!(start.value, "20270105T140000");
        assert_eq!(event.children[0].text("TRIGGER"), "-PT10M");
        assert_eq!(parse(&event.serialize()).unwrap(), event);
    }

    #[test]
    fn editing_keeps_what_is_not_edited() {
        let mut event = parse(EVENT).unwrap();
        event.set_text("SUMMARY", "Dinner; late");
        event.set_text("LOCATION", "");
        let out = event.serialize();
        assert!(out.contains("SUMMARY:Dinner\\; late\r\n"));
        assert!(out.contains("X-THEIRS;A=1:kept\r\n"));
        assert!(!out.contains("LOCATION"));
    }

    #[test]
    fn long_lines_are_folded_between_characters() {
        let mut event = Component::new("VEVENT");
        event.set_text("DESCRIPTION", &"ñ€".repeat(100));
        let out = event.serialize();
        assert!(out.split("\r\n").all(|l| l.len() <= 75));
        assert_eq!(parse(&out).unwrap(), event);
    }

    #[test]
    fn set_replaces_every_copy_in_place() {
        let mut c = Component::new("VEVENT");
        c.add("A", "", "1");
        c.add("B", "", "2");
        c.add("A", "", "3");
        c.set("A", "", "4");
        let names: Vec<_> = c.properties.iter().map(|p| (&*p.name, &*p.value)).collect();
        assert_eq!(names, [("A", "4"), ("B", "2")]);
    }

    #[test]
    fn broken_input_is_refused() {
        assert!(parse("").is_none());
        assert!(parse("BEGIN:VEVENT\nUID:x\n").is_none());
        assert!(parse("BEGIN:VEVENT\nEND:VTODO\n").is_none());
        assert!(parse("END:VEVENT\n").is_none());
        assert!(parse(&"BEGIN:A\n".repeat(20)).is_none());
    }
}
