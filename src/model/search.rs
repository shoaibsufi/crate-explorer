//! Search across every crate at once.
//!
//! Plain words match names, identifiers, types, descriptions and property values. Words can also
//! be narrowed: `type:person`, `is:missing`, `ext:csv`, `size:>10mb`, `in:results`, `uses:mit`.

use super::universe::{FileState, Role, Thing, ThingId, Universe, Value, parse_size};

#[derive(Clone, Debug)]
pub struct Hit {
    pub thing: ThingId,
    pub score: f32,
    /// Where the match was, unless it was in the name.
    pub why: Option<String>,
}

/// Lower-case text for each thing, made once per crate.
pub struct Index {
    entries: Vec<Entry>,
}

struct Entry {
    name: String,
    id: String,
    kinds: String,
    description: String,
    props: Vec<(String, String)>,
}

/// The narrowing words, with an example and what it does.
pub const HELP: [(&str, &str); 8] = [
    ("type:person", "things with this @type or kind"),
    ("ext:csv", "files with this ending"),
    ("size:>10mb", "files larger (or < smaller) than this"),
    ("in:results", "everything inside a dataset or crate"),
    ("uses:mit", "everything that links to a match"),
    ("is:missing", "described, but not in the crate"),
    ("is:undescribed", "in the crate, but not described"),
    ("is:shared", "identifiers used by more than one crate"),
];

enum Term {
    Word(String),
    Type(String),
    Ext(String),
    Bigger(u64),
    Smaller(u64),
    In(String),
    Uses(String),
    Is(String),
}

impl Index {
    pub fn new(u: &Universe) -> Index {
        let entries = u
            .things
            .iter()
            .map(|t| Entry {
                name: t.name.to_lowercase(),
                id: t.id.to_lowercase(),
                kinds: format!("{} {}", t.kind(), t.types.join(" ")).to_lowercase(),
                description: t.description.as_deref().unwrap_or("").to_lowercase(),
                props: t
                    .props
                    .iter()
                    .map(|p| {
                        let text: Vec<&str> = p
                            .values
                            .iter()
                            .filter_map(|v| match v {
                                Value::Text(s) | Value::Dangling(s) => Some(s.as_str()),
                                Value::Thing(_) => None,
                            })
                            .collect();
                        (p.name.clone(), text.join(" ").to_lowercase())
                    })
                    .filter(|(_, text)| !text.is_empty())
                    .collect(),
            })
            .collect();
        Index { entries }
    }

    /// The best matches first.
    pub fn search(&self, u: &Universe, query: &str) -> Vec<Hit> {
        let terms = parse(query);
        if terms.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<Hit> =
            (0..u.things.len()).filter_map(|i| self.score(u, i, &terms)).collect();
        hits.sort_by(|a, b| {
            b.score.total_cmp(&a.score).then_with(|| {
                let (a, b) = (&self.entries[a.thing].name, &self.entries[b.thing].name);
                a.len().cmp(&b.len()).then(a.cmp(b))
            })
        });
        hits
    }

    fn score(&self, u: &Universe, i: ThingId, terms: &[Term]) -> Option<Hit> {
        let t = &u.things[i];
        let mut score = 1.0;
        let mut why = None;
        for term in terms {
            match term {
                Term::Word(w) => {
                    let (s, reason) = self.word(i, w)?;
                    score += s;
                    why = why.or(reason);
                }
                Term::Type(w) => {
                    self.entries[i].kinds.contains(w.as_str()).then_some(())?;
                }
                Term::Ext(w) => {
                    let path = t.path.as_deref().unwrap_or(&t.id).to_lowercase();
                    (t.is_file() && path.ends_with(&format!(".{w}"))).then_some(())?;
                }
                Term::Bigger(n) => (t.size? > *n).then_some(())?,
                Term::Smaller(n) => (t.size? < *n).then_some(())?,
                Term::In(w) => {
                    let mut at = t.parent;
                    loop {
                        let p = at?;
                        if self.entries[p].name.contains(w.as_str()) {
                            break;
                        }
                        at = u.things[p].parent;
                    }
                }
                Term::Uses(w) => {
                    let link = t.out.iter().find(|l| {
                        let e = &self.entries[l.other];
                        e.name.contains(w.as_str()) || e.id.contains(w.as_str())
                    })?;
                    why = Some(format!("{}: {}", link.prop, u.things[link.other].name));
                }
                Term::Is(w) => is(t, w).then_some(())?,
            }
        }
        Some(Hit { thing: i, score, why })
    }

    /// How well one word matches one thing.
    fn word(&self, i: ThingId, w: &str) -> Option<(f32, Option<String>)> {
        let e = &self.entries[i];
        if e.name == w {
            return Some((100.0, None));
        }
        if e.name.starts_with(w) {
            return Some((70.0, None));
        }
        if let Some(at) = e.name.find(w) {
            let starts_word = !e.name[..at].chars().next_back().is_some_and(char::is_alphanumeric);
            return Some((if starts_word { 55.0 } else { 40.0 }, None));
        }
        if e.id.contains(w) {
            return Some((32.0, Some("in its identifier".into())));
        }
        if e.kinds.contains(w) {
            return Some((26.0, Some("in its type".into())));
        }
        if e.description.contains(w) {
            return Some((18.0, Some("in its description".into())));
        }
        if let Some((name, _)) = e.props.iter().find(|(_, text)| text.contains(w)) {
            return Some((12.0, Some(format!("in {name}"))));
        }
        // Allow one slip in longer words.
        if w.chars().count() >= 5
            && e.name.split(|c: char| !c.is_alphanumeric()).any(|n| one_slip(n, w))
        {
            return Some((8.0, Some("close spelling".into())));
        }
        None
    }
}

fn is(t: &Thing, w: &str) -> bool {
    let state = |s: FileState| matches!(t.role, Role::File { state, .. } if state == s);
    match w {
        "missing" => state(FileState::Missing),
        "undescribed" => state(FileState::Undescribed),
        "web" => state(FileState::Web),
        "unlinked" => t.unlinked,
        "shared" => t.is_sky() && t.crates.len() > 1,
        "crate" => t.is_crate(),
        "file" => t.is_file(),
        "dataset" | "folder" => matches!(t.role, Role::Folder { .. }),
        "identifier" | "uri" => t.is_sky() && super::uri::is_absolute(&t.id),
        _ => false,
    }
}

/// True if the words differ by one added, dropped, changed or swapped letter.
fn one_slip(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let (ra, rb) = (&a[same..], &b[same..]);
    match (ra, rb) {
        ([], _) | (_, []) => true,
        _ => {
            ra[1..] == rb[1..]
                || ra[1..] == *rb
                || *ra == rb[1..]
                || (ra.len() > 1
                    && rb.len() > 1
                    && ra[0] == rb[1]
                    && ra[1] == rb[0]
                    && ra[2..] == rb[2..])
        }
    }
}

fn parse(query: &str) -> Vec<Term> {
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    for c in query.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => words.push(std::mem::take(&mut word)),
            c => word.extend(c.to_lowercase()),
        }
    }
    words.push(word);
    words
        .into_iter()
        .filter(|w| !w.is_empty())
        .filter_map(|w| {
            let Some((key, rest)) = w.split_once(':') else { return Some(Term::Word(w)) };
            let known = matches!(key, "type" | "ext" | "size" | "in" | "uses" | "is");
            if !known {
                return Some(Term::Word(w));
            }
            // A narrowing word that is still being typed should not hide everything.
            if rest.is_empty() {
                return None;
            }
            let rest = rest.to_string();
            match key {
                "type" => Some(Term::Type(rest)),
                "ext" => Some(Term::Ext(rest.trim_start_matches('.').to_string())),
                "in" => Some(Term::In(rest)),
                "uses" => Some(Term::Uses(rest)),
                "is" => Some(Term::Is(rest)),
                _ => match rest.strip_prefix('<') {
                    Some(r) => parse_size(r).map(Term::Smaller),
                    None => parse_size(rest.trim_start_matches('>')).map(Term::Bigger),
                },
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slips() {
        assert!(one_slip("salinity", "salinty"));
        assert!(one_slip("salinity", "sailnity"));
        assert!(one_slip("salinity", "salinitty"));
        assert!(!one_slip("salinity", "satiety"));
    }
}
