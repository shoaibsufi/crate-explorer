//! The metadata file as text, and where each thing is in it.
//!
//! The file is kept exactly as it was read. Alongside it are the byte positions of every entity
//! and of every reference from one entity to another, which is what joins the text to the view.
//! Changing the file later would need the same positions.

use std::{collections::HashMap, ops::Range};

use super::{ThingId, uri};

/// A metadata document as it was read.
#[derive(Clone, Debug, Default)]
pub struct Document {
    /// For example `ro-crate-metadata.json`.
    pub name: String,
    pub text: String,
}

/// An entity: everything from its `{` to its `}`.
#[derive(Clone, Debug)]
pub struct Block {
    pub span: Range<usize>,
    /// `None` for the metadata descriptor, which has no place in the view.
    pub thing: Option<ThingId>,
}

/// A piece of text that names a thing: its own `@id`, or a reference to it from somewhere else.
/// The quotes are included.
#[derive(Clone, Debug)]
pub struct Mark {
    pub span: Range<usize>,
    pub thing: ThingId,
    /// The entity that this is written in.
    pub block: Option<usize>,
    /// The property that holds the reference. `None` for a thing's own `@id`.
    pub prop: Option<String>,
}

pub struct Raw {
    pub text: String,
    /// Where each line starts.
    pub lines: Vec<usize>,
    /// In the order they appear. An entity written inside another comes after the outer one.
    pub blocks: Vec<Block>,
    pub marks: Vec<Mark>,
    /// Places in `marks` for each thing.
    pub found: HashMap<ThingId, Vec<usize>>,
    /// The entity that describes each thing.
    described: HashMap<ThingId, usize>,
    /// True if the file had no line breaks to speak of, so they were added to make it readable.
    pub tidied: bool,
}

impl Raw {
    /// `find` says which thing an `@id` or web address stands for.
    pub fn new(text: &str, find: impl Fn(&str) -> Option<ThingId>) -> Raw {
        let text = text.trim_start_matches('\u{feff}');
        let breaks = text.bytes().filter(|b| *b == b'\n').count();
        let tidied = text.len() > 400 && text.len() / (breaks + 1) > 400;
        let text = if tidied {
            serde_json::from_str::<serde_json::Value>(text)
                .and_then(|v| serde_json::to_string_pretty(&v))
                .unwrap_or_else(|_| text.to_string())
        } else {
            text.to_string()
        };
        let mut scan =
            Scan { text: &text, at: 0, find: &find, blocks: Vec::new(), marks: Vec::new() };
        scan.value(&Place { block: None, prop: None, in_graph: false, top: true });
        let (blocks, mut marks) = (scan.blocks, scan.marks);
        marks.sort_by_key(|m| m.span.start);
        let mut found: HashMap<ThingId, Vec<usize>> = HashMap::new();
        for (i, m) in marks.iter().enumerate() {
            found.entry(m.thing).or_default().push(i);
        }
        let mut described = HashMap::new();
        for (i, b) in blocks.iter().enumerate() {
            if let Some(t) = b.thing {
                described.entry(t).or_insert(i);
            }
        }
        let lines = std::iter::once(0)
            .chain(text.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i + 1))
            .collect();
        Raw { text, lines, blocks, marks, found, described, tidied }
    }

    pub fn line_of(&self, byte: usize) -> usize {
        self.lines.partition_point(|start| *start <= byte).saturating_sub(1)
    }

    /// The bytes of a line, without its line break.
    pub fn line(&self, line: usize) -> Range<usize> {
        let start = self.lines[line];
        let end = self.lines.get(line + 1).map_or(self.text.len(), |next| next - 1);
        start..start + self.text[start..end].trim_end_matches('\r').len()
    }

    /// The innermost entity at a position.
    pub fn block_at(&self, byte: usize) -> Option<usize> {
        let after = self.blocks.partition_point(|b| b.span.start <= byte);
        // Entities inside entities are rare and shallow, so this looks back only a little way.
        (0..after).rev().take(64).find(|i| self.blocks[*i].span.contains(&byte))
    }

    pub fn mark_at(&self, byte: usize) -> Option<&Mark> {
        let after = self.marks.partition_point(|m| m.span.start <= byte);
        self.marks[..after].last().filter(|m| m.span.contains(&byte))
    }

    /// The marks that touch a stretch of text.
    pub fn marks_in(&self, span: &Range<usize>) -> &[Mark] {
        let from = self.marks.partition_point(|m| m.span.end <= span.start);
        let to = self.marks.partition_point(|m| m.span.start < span.end);
        &self.marks[from..to.max(from)]
    }

    /// The entity that describes a thing.
    pub fn block_of(&self, t: ThingId) -> Option<usize> {
        self.described.get(&t).copied()
    }

    /// References to a thing from other entities.
    pub fn references(&self, t: ThingId) -> impl Iterator<Item = &Mark> {
        let all = self.found.get(&t).map(Vec::as_slice).unwrap_or_default();
        all.iter().map(|m| &self.marks[*m]).filter(|m| m.prop.is_some())
    }
}

/// Where the scanner is.
#[derive(Clone)]
struct Place {
    block: Option<usize>,
    prop: Option<String>,
    /// Directly inside the `@graph` list.
    in_graph: bool,
    /// The outermost object of the file.
    top: bool,
}

/// Reads JSON that is already known to be valid, noting positions as it goes.
struct Scan<'a, F: Fn(&str) -> Option<ThingId>> {
    text: &'a str,
    at: usize,
    find: &'a F,
    blocks: Vec<Block>,
    marks: Vec<Mark>,
}

impl<F: Fn(&str) -> Option<ThingId>> Scan<'_, F> {
    fn peek(&mut self) -> u8 {
        let bytes = self.text.as_bytes();
        while bytes.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
        bytes.get(self.at).copied().unwrap_or(0)
    }

    /// Steps over a string and returns where it was, quotes included.
    fn string(&mut self) -> Range<usize> {
        let start = self.at;
        let bytes = self.text.as_bytes();
        self.at += 1;
        while let Some(b) = bytes.get(self.at) {
            self.at += 1;
            match b {
                b'\\' => self.at += 1,
                b'"' => break,
                _ => {}
            }
        }
        self.at = self.at.min(bytes.len());
        start..self.at
    }

    fn read(&self, span: &Range<usize>) -> String {
        serde_json::from_str(&self.text[span.clone()]).unwrap_or_default()
    }

    /// Steps over anything without looking inside.
    fn skip(&mut self) {
        let mut depth = 0usize;
        loop {
            match self.peek() {
                0 => return,
                b'"' => {
                    self.string();
                }
                b'{' | b'[' => {
                    depth += 1;
                    self.at += 1;
                }
                b'}' | b']' => {
                    depth = depth.saturating_sub(1);
                    self.at += 1;
                }
                b',' | b':' => self.at += 1,
                _ => self.word(),
            }
            if depth == 0 {
                return;
            }
        }
    }

    /// Steps over a number, `true`, `false` or `null`.
    fn word(&mut self) {
        let bytes = self.text.as_bytes();
        while bytes.get(self.at).is_some_and(|b| !b",]}: \t\r\n".contains(b)) {
            self.at += 1;
        }
    }

    fn value(&mut self, place: &Place) {
        match self.peek() {
            b'{' => self.object(place),
            b'[' => {
                self.at += 1;
                loop {
                    match self.peek() {
                        b']' | 0 => break,
                        b',' => self.at += 1,
                        _ => self.value(place),
                    }
                }
                self.at += 1;
            }
            b'"' => {
                let span = self.string();
                // A web address written as plain text is a link too.
                if place.prop.as_deref().is_some_and(|p| !p.starts_with('@')) {
                    let text = self.read(&span);
                    let text = text.trim();
                    let link = uri::is_web(text)
                        || ["doi:", "urn:uuid:", "swh:"].iter().any(|p| text.starts_with(p));
                    if link {
                        self.mark(span, text, place);
                    }
                }
            }
            0 => {}
            _ => self.word(),
        }
    }

    fn mark(&mut self, span: Range<usize>, id: &str, place: &Place) {
        let Some(thing) = (self.find)(id) else { return };
        // An address that repeats the entity's own `@id` is not a link to somewhere else.
        let own = place.block.is_some_and(|b| self.blocks[b].thing == Some(thing));
        if !own || place.prop.is_none() {
            self.marks.push(Mark { span, thing, block: place.block, prop: place.prop.clone() });
        }
    }

    fn object(&mut self, place: &Place) {
        let start = self.at;
        // First find the keys, because `@id` need not come first.
        self.at += 1;
        let mut members: Vec<(String, usize)> = Vec::new();
        let mut id: Option<Range<usize>> = None;
        loop {
            match self.peek() {
                b'}' | 0 => break,
                b',' => self.at += 1,
                b'"' => {
                    let key = self.string();
                    let key = self.read(&key);
                    self.peek();
                    self.at += 1;
                    self.peek();
                    let value = self.at;
                    self.skip();
                    if key == "@id" && self.text.as_bytes().get(value) == Some(&b'"') {
                        id = Some(value..self.at);
                    }
                    members.push((key, value));
                }
                // Not valid JSON, so give up on this object.
                _ => {
                    self.at = self.text.len();
                    return;
                }
            }
        }
        let end = (self.at + 1).min(self.text.len());

        let mut inner = Place { in_graph: false, top: false, ..place.clone() };
        if let Some(span) = id {
            let name = self.read(&span);
            if place.in_graph || members.len() > 1 {
                if place.prop.is_some() {
                    // Written inside another entity, so this is a reference as well.
                    self.mark(span.clone(), &name, place);
                }
                let block = self.blocks.len();
                let thing = (self.find)(&name);
                self.blocks.push(Block { span: start..end, thing });
                inner = Place { block: Some(block), prop: None, in_graph: false, top: false };
                if place.prop.is_none() {
                    self.mark(span, &name, &inner);
                }
            } else {
                self.mark(span, &name, place);
            }
        }
        for (key, value) in members {
            if matches!(key.as_str(), "@id" | "@type" | "@context") {
                continue;
            }
            self.at = value;
            let graph = place.top && key == "@graph";
            let prop = if graph { None } else { Some(key) };
            self.value(&Place { prop, in_graph: graph, ..inner.clone() });
        }
        self.at = end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Things are numbered by their place in `names`.
    fn scan(text: &str, names: &[&str]) -> Raw {
        Raw::new(text, |id| names.iter().position(|n| *n == id))
    }

    const TEXT: &str = r##"{ "@context": "https://example.org/context",
  "@graph": [
    {"name": "A \"quoted\" } name", "@id": "a.csv", "author": [{"@id": "#x"}, {"@id": "#y"}]},
    {"@id": "ro-crate-metadata.json", "about": {"@id": "./"}},
    {"@id": "#x", "url": "https://example.org/y", "size": 12e3,
     "address": {"@id": "#place", "name": "Here", "near": {"@id": "a.csv"}}}
  ] }"##;

    #[test]
    fn positions_match_the_text() {
        let raw = scan(TEXT, &["a.csv", "#x", "#y", "https://example.org/y", "#place", "./"]);
        let marks: Vec<_> = raw
            .marks
            .iter()
            .map(|m| (&raw.text[m.span.clone()], m.thing, m.prop.as_deref()))
            .collect();
        assert_eq!(
            marks,
            [
                (r#""a.csv""#, 0, None),
                (r##""#x""##, 1, Some("author")),
                (r##""#y""##, 2, Some("author")),
                (r#""./""#, 5, Some("about")),
                (r##""#x""##, 1, None),
                (r#""https://example.org/y""#, 3, Some("url")),
                (r##""#place""##, 4, Some("address")),
                (r#""a.csv""#, 0, Some("near")),
            ]
        );
        for b in &raw.blocks {
            let whole = &raw.text[b.span.clone()];
            assert!(serde_json::from_str::<serde_json::Value>(whole).is_ok(), "{whole}");
        }
        assert_eq!(raw.blocks.len(), 4);
        assert!(!raw.tidied);
    }

    #[test]
    fn a_position_leads_back_to_the_innermost_entity() {
        let raw = scan(TEXT, &["a.csv", "#x", "#y", "", "#place", "./"]);
        let at = |needle: &str| {
            raw.block_at(raw.text.find(needle).unwrap()).map(|b| raw.blocks[b].thing)
        };
        assert_eq!(at("quoted"), Some(Some(0)));
        assert_eq!(at("12e3"), Some(Some(1)));
        assert_eq!(at("Here"), Some(Some(4)));
        assert_eq!(at("about"), Some(None));
        assert_eq!(at("@context"), None);
        assert_eq!(raw.mark_at(raw.text.find("#y").unwrap()).unwrap().thing, 2);
        let line = raw.line_of(raw.text.find("12e3").unwrap());
        assert_eq!(line, 4);
        assert!(raw.text[raw.line(line)].trim_start().starts_with(r##"{"@id": "#x""##));
    }

    #[test]
    fn a_file_on_one_line_is_laid_out() {
        let long =
            format!(r##"{{"@graph":[{{"@id":"a","text":"{}"}},{{"@id":"b"}}]}}"##, "x".repeat(900));
        let raw = scan(&long, &["a", "b"]);
        assert!(raw.tidied);
        assert!(raw.lines.len() > 5);
        assert_eq!(raw.blocks.len(), 2);
    }
}
