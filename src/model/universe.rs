//! Turns one crate, and every crate inside it, into a single list of things joined by links.

use std::{
    collections::{BTreeMap, HashMap, HashSet, hash_map::Entry},
    path::Path,
};

use serde_json::{Map, Value as Json};

use super::{
    raw::{Document, Raw},
    source::{Source, Stat, clean_path},
    uri::{self, Sky},
};

pub type ThingId = usize;

/// How many crates deep we follow crates inside crates.
const MAX_DEPTH: usize = 8;
/// Files on disk that the metadata does not mention: at most this many are shown per crate.
const MAX_UNDESCRIBED: usize = 400;
/// This many files from one web site are grouped together.
const WEB_GROUP: usize = 6;

/// Broad file types. Each one has its own shape and colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Family {
    Data,
    Code,
    Image,
    Document,
    Archive,
    Other,
}

impl Family {
    pub const ALL: [Family; 6] = [
        Family::Data,
        Family::Code,
        Family::Image,
        Family::Document,
        Family::Archive,
        Family::Other,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Family::Data => "Data",
            Family::Code => "Code and workflows",
            Family::Image => "Images and media",
            Family::Document => "Documents",
            Family::Archive => "Archives",
            Family::Other => "Other files",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileState {
    /// Found in the crate.
    Present,
    /// Described in the metadata but not in the crate.
    Missing,
    /// In the crate but not mentioned in the metadata.
    Undescribed,
    /// Held on the web.
    Web,
    /// Only the metadata was opened, so we cannot tell.
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// An RO-Crate. The number is its place in [`Universe::crates`].
    Crate(usize),
    /// A crate that is mentioned but whose own metadata is not here to read.
    ClosedCrate,
    /// `implied` folders exist only in file paths; the metadata does not describe them.
    Folder {
        implied: bool,
    },
    File {
        family: Family,
        state: FileState,
    },
    Sky(Sky),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(String),
    Thing(ThingId),
    /// Points at an `@id` that nothing in the crate describes.
    Dangling(String),
}

#[derive(Clone, Debug)]
pub struct Prop {
    pub name: String,
    pub values: Vec<Value>,
}

#[derive(Clone, Debug)]
pub struct Link {
    pub prop: String,
    pub other: ThingId,
}

#[derive(Clone, Debug)]
pub struct Thing {
    /// The `@id` as written in the metadata.
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub types: Vec<String>,
    pub role: Role,
    /// The crate that this belongs to. For a nested crate this is the crate that holds it.
    pub home: usize,
    /// Every crate that mentions it. Only identifiers can have more than one.
    pub crates: Vec<usize>,
    pub parent: Option<ThingId>,
    pub children: Vec<ThingId>,
    pub props: Vec<Prop>,
    pub out: Vec<Link>,
    pub inc: Vec<Link>,
    /// Path inside the home crate.
    pub path: Option<String>,
    pub size: Option<u64>,
    /// False for a URI that is used but has no entity of its own.
    pub described: bool,
    /// A data entity that the root does not reach through `hasPart`.
    pub unlinked: bool,
}

impl Thing {
    pub fn is_sky(&self) -> bool {
        matches!(self.role, Role::Sky(_))
    }
    pub fn is_file(&self) -> bool {
        matches!(self.role, Role::File { .. })
    }
    pub fn is_crate(&self) -> bool {
        matches!(self.role, Role::Crate(_) | Role::ClosedCrate)
    }
    pub fn is_container(&self) -> bool {
        matches!(self.role, Role::Crate(_) | Role::Folder { .. })
    }
    /// A web address that can be opened in a browser.
    pub fn web(&self) -> Option<&str> {
        uri::is_web(&self.id).then_some(self.id.as_str())
    }
    /// What to call this kind of thing in a sentence or a chip.
    pub fn kind(&self) -> &'static str {
        match self.role {
            Role::Crate(_) => "Crate",
            Role::ClosedCrate => "Crate, not included",
            Role::Folder { implied: false } => "Dataset",
            Role::Folder { implied: true } => "Folder",
            Role::File { family, .. } => match family {
                Family::Data => "Data file",
                Family::Code => "Code file",
                Family::Image => "Image or media file",
                Family::Document => "Document",
                Family::Archive => "Archive",
                Family::Other => "File",
            },
            Role::Sky(sky) => sky.one(),
        }
    }
}

#[derive(Clone)]
pub struct CrateInfo {
    pub thing: ThingId,
    pub parent: Option<usize>,
    /// For example `1.2`, taken from `conformsTo` on the metadata descriptor.
    pub spec: Option<String>,
    pub profiles: Vec<String>,
    pub source: Source,
    /// True if we could look for the files that the crate describes.
    pub checked: bool,
    pub document: Document,
    /// Which thing each `@id` in the document stands for, by [`local_key`].
    ids: HashMap<String, ThingId>,
}

#[derive(Clone, Default)]
pub struct Universe {
    pub things: Vec<Thing>,
    pub crates: Vec<CrateInfo>,
    /// Problems worth telling the reader about.
    pub notes: Vec<String>,
}

impl Universe {
    pub fn open(path: &Path) -> Result<Universe, String> {
        let (source, document) = Source::open(path)?;
        Universe::from_source(source, document)
    }

    pub fn from_zip_bytes(bytes: &[u8]) -> Result<Universe, String> {
        let (source, document) =
            Source::from_zip_bytes(bytes.to_vec()).ok_or("This ZIP file holds no RO-Crate.")?;
        Universe::from_source(source, document)
    }

    pub fn from_source(source: Source, document: Document) -> Result<Universe, String> {
        let mut b = Builder::default();
        b.load(source, document, None, None, 0)?;
        Ok(b.finish())
    }

    /// The outermost crate.
    pub fn root(&self) -> ThingId {
        self.crates[0].thing
    }

    /// The crate whose inside you would be in when looking at this thing.
    pub fn crate_of(&self, id: ThingId) -> usize {
        match self.things[id].role {
            Role::Crate(c) => c,
            _ => self.things[id].home,
        }
    }

    /// From the outermost crate down to the thing itself.
    pub fn trail(&self, id: ThingId) -> Vec<ThingId> {
        let mut out = vec![id];
        let mut at = id;
        while let Some(p) = self.things[at].parent {
            out.push(p);
            at = p;
        }
        out.reverse();
        out
    }

    /// A way to find the same thing after the crate has been read again: its `@id`, and those of
    /// everything that holds it.
    pub fn address(&self, t: ThingId) -> Vec<String> {
        self.trail(t).into_iter().map(|t| self.things[t].id.clone()).collect()
    }

    pub fn find(&self, address: &[String]) -> Option<ThingId> {
        let id = address.last()?;
        (0..self.things.len()).find(|&t| self.things[t].id == *id && self.address(t) == address)
    }

    /// True if `inner` is `outer` or is a crate somewhere inside it.
    pub fn crate_within(&self, inner: usize, outer: usize) -> bool {
        let mut at = Some(inner);
        while let Some(c) = at {
            if c == outer {
                return true;
            }
            at = self.crates[c].parent;
        }
        false
    }

    /// The metadata file of a crate, with the position of everything in it.
    pub fn raw(&self, c: usize) -> Raw {
        let c = &self.crates[c];
        Raw::new(&c.document.text, |id| c.ids.get(&local_key(id)).copied())
    }

    /// The crates whose metadata files could mention a thing. A nested crate is in two: the file
    /// of the crate that holds it, and its own.
    pub fn files_with(&self, t: ThingId) -> Vec<usize> {
        let thing = &self.things[t];
        let mut out = if thing.is_sky() { thing.crates.clone() } else { vec![thing.home] };
        if let Role::Crate(c) = thing.role
            && !out.contains(&c)
        {
            out.push(c);
        }
        out
    }

    /// The start of a text file, for a preview.
    pub fn preview(&self, id: ThingId, limit: u64) -> Option<String> {
        let t = &self.things[id];
        if !matches!(t.role, Role::File { state: FileState::Present | FileState::Undescribed, .. })
        {
            return None;
        }
        let bytes = self.crates[t.home].source.read(t.path.as_deref()?, limit)?;
        // Cutting at `limit` can split a character, so allow a broken one at the very end.
        let text = match std::str::from_utf8(&bytes) {
            Ok(s) => s.to_string(),
            Err(e) if e.valid_up_to() + 4 > bytes.len() && e.valid_up_to() > 0 => {
                String::from_utf8_lossy(&bytes[..e.valid_up_to()]).into_owned()
            }
            Err(_) => return None,
        };
        let odd =
            text.chars().filter(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')).count();
        (odd == 0 && !text.trim().is_empty()).then_some(text)
    }

    /// The shortest chain of links from one thing to another, ends included.
    pub fn connect(&self, from: ThingId, to: ThingId) -> Option<Vec<ThingId>> {
        use std::{cmp::Reverse, collections::BinaryHeap};
        let mut best: HashMap<ThingId, (u32, ThingId)> = HashMap::from([(from, (0, from))]);
        let mut queue = BinaryHeap::from([Reverse((0u32, from))]);
        while let Some(Reverse((cost, at))) = queue.pop() {
            if at == to {
                let mut out = vec![to];
                let mut at = to;
                while at != from {
                    at = best[&at].1;
                    out.push(at);
                }
                out.reverse();
                return Some(out);
            }
            if cost > best[&at].0 {
                continue;
            }
            let t = &self.things[at];
            // Things that nearly everything links to, such as a licence, make poor explanations,
            // so passing through them costs more. So does going up and down folders.
            let busy = ((t.inc.len() + t.out.len()) as f32 + 1.0).log2() as u32;
            // "Both are CSV files" says little, so shared formats and licences are a last resort.
            let weak = matches!(t.role, Role::Sky(Sky::Licences | Sky::Standards));
            let through = if at == from { 0 } else { busy + if weak { 14 } else { 0 } };
            let links = t.out.iter().chain(&t.inc).map(|l| (l.other, 4));
            let folders = t.parent.iter().chain(&t.children).map(|&o| (o, 7));
            for (next, step) in links.chain(folders) {
                let cost = cost + step + through;
                if best.get(&next).is_none_or(|(c, _)| cost < *c) {
                    best.insert(next, (cost, at));
                    queue.push(Reverse((cost, next)));
                }
            }
        }
        None
    }

    /// The smallest dataset or crate that holds all of these. Identifiers have no fixed place, so
    /// they are left out, and `None` means that there was nothing else.
    pub fn holder_of_all(&self, list: &[ThingId]) -> Option<ThingId> {
        let mut shared: Option<Vec<ThingId>> = None;
        for t in list.iter().filter(|t| !self.things[**t].is_sky()) {
            let mut trail = self.trail(*t);
            if self.things[*t].is_file() {
                trail.pop();
            }
            shared = Some(match shared {
                None => trail,
                Some(s) => {
                    s.into_iter().zip(trail).take_while(|(a, b)| a == b).map(|(a, _)| a).collect()
                }
            });
        }
        shared?.pop()
    }

    /// The name of the property that joins two things, if any, and whether it runs `a` to `b`.
    pub fn joined_by(&self, a: ThingId, b: ThingId) -> Option<(&str, bool)> {
        let t = &self.things[a];
        let find = |links: &'_ [Link]| links.iter().position(|l| l.other == b);
        find(&t.out)
            .map(|i| (t.out[i].prop.as_str(), true))
            .or_else(|| find(&t.inc).map(|i| (t.inc[i].prop.as_str(), false)))
    }
}

/// An entity from the `@graph`, before we know where it goes.
struct Entity<'a> {
    id: String,
    types: Vec<String>,
    json: &'a Map<String, Json>,
}

#[derive(Default)]
struct Builder {
    things: Vec<Thing>,
    crates: Vec<CrateInfo>,
    /// Identifiers are shared between crates; this finds one by its URI.
    shared: HashMap<String, ThingId>,
    notes: Vec<String>,
}

const GENERIC_PROFILE: &str = "w3id.org/ro/crate";

impl Builder {
    fn load(
        &mut self,
        source: Source,
        document: Document,
        outer: Option<ThingId>,
        parent: Option<usize>,
        depth: usize,
    ) -> Result<(), String> {
        let json: Json = serde_json::from_str(document.text.trim_start_matches('\u{feff}'))
            .map_err(|e| format!("The metadata is not valid JSON: {e}"))?;
        let graph = json
            .get("@graph")
            .and_then(Json::as_array)
            .ok_or("The metadata has no @graph list, so it is not RO-Crate metadata.")?;

        let mut entities: Vec<Entity> = Vec::new();
        let mut by_key: HashMap<String, usize> = HashMap::new();
        for item in graph {
            collect(item, true, &mut entities, &mut by_key);
        }
        let (descriptor, root) = find_root(&entities, &by_key)
            .ok_or("The metadata does not say which entity is the root of the crate.")?;

        let here = self.crates.len();
        let root_id = entities[root].id.clone();
        let (spec, mut profiles) = descriptor
            .map(|d| split_profiles(entities[d].json.get("conformsTo")))
            .unwrap_or_default();
        for p in split_profiles(entities[root].json.get("conformsTo")).1 {
            if !profiles.contains(&p) {
                profiles.push(p);
            }
        }

        // The root itself. A nested crate already has a thing in the crate that holds it.
        let root_thing = match outer {
            Some(ix) => {
                self.things[ix].role = Role::Crate(here);
                ix
            }
            None => {
                let mut t = blank(&root_id, here);
                t.role = Role::Crate(here);
                self.add(t)
            }
        };
        let mut place: Vec<Option<ThingId>> = vec![None; entities.len()];
        place[root] = Some(root_thing);
        self.fill(root_thing, &entities[root], "RO-Crate");

        // Is the payload beside a metadata document that was opened on its own?
        let mut checked = source.has_payload;
        if !checked {
            checked = entities.iter().enumerate().any(|(i, e)| {
                i != root
                    && Some(i) != descriptor
                    && is_file(&e.types)
                    && !uri::is_absolute(&e.id)
                    && clean_path(&e.id)
                        .is_some_and(|p| !p.is_empty() && source.stat(&p) != Stat::Missing)
            });
        }
        let scan = source.has_payload;
        self.crates.push(CrateInfo {
            thing: root_thing,
            parent,
            spec,
            profiles,
            source: source.clone(),
            checked,
            // A copy, because the entities are still being read from the original.
            document: document.clone(),
            ids: HashMap::from([(local_key(&root_id), root_thing)]),
        });

        let parts = part_lists(&entities, &by_key);
        let mut holders: HashMap<usize, Vec<usize>> = HashMap::new();
        for (holder, list) in &parts {
            for part in list {
                holders.entry(*part).or_default().push(*holder);
            }
        }
        let reached = reachable(root, &parts);

        // Make a thing for each entity.
        for (i, e) in entities.iter().enumerate() {
            if i == root || Some(i) == descriptor || is_descriptor_file(&e.id) {
                continue;
            }
            let path = inner_path(&e.id, &root_id);
            let held = holders.contains_key(&i);
            let is_web = path.is_none() && uri::is_absolute(&e.id);
            let data = (is_folder(&e.types) || is_file(&e.types)) && (held || !is_web);
            if !data {
                place[i] = Some(self.sky(&e.id, &e.types, here));
                self.fill(place[i].unwrap(), e, "");
                continue;
            }
            let mut t = blank(&e.id, here);
            t.path = path.clone().filter(|_| !e.id.starts_with('#'));
            t.unlinked = !reached.contains(&i);
            if is_folder(&e.types) {
                t.role = if says_crate(e.json) {
                    Role::ClosedCrate
                } else {
                    Role::Folder { implied: false }
                };
            } else {
                let on_disk = t.path.as_deref().filter(|_| checked).map(|p| source.stat(p));
                let state = match on_disk {
                    Some(Stat::File(size)) => {
                        t.size = Some(size);
                        FileState::Present
                    }
                    Some(Stat::Folder) => FileState::Present,
                    Some(Stat::Missing) => FileState::Missing,
                    None if is_web => FileState::Web,
                    None => FileState::Unknown,
                };
                t.size = t.size.or_else(|| content_size(e.json.get("contentSize")));
                let format = texts(e.json.get("encodingFormat")).join(" ");
                t.role = Role::File { family: family(&e.id, &format, &e.types), state };
            }
            let ix = self.add(t);
            place[i] = Some(ix);
            self.crates[here].ids.insert(local_key(&e.id), ix);
            self.fill(ix, e, "");
        }

        // Decide what sits inside what.
        let mut folders: BTreeMap<String, ThingId> = BTreeMap::from([(String::new(), root_thing)]);
        for t in place.iter().flatten().copied() {
            if t != root_thing
                && self.things[t].home == here
                && !self.things[t].is_file()
                && !self.things[t].is_sky()
                && let Some(p) = &self.things[t].path
            {
                folders.entry(p.clone()).or_insert(t);
            }
        }
        let mut web: BTreeMap<(ThingId, String), Vec<ThingId>> = BTreeMap::new();
        for (i, t) in place.iter().enumerate() {
            let Some(t) = *t else { continue };
            if t == root_thing || self.things[t].is_sky() {
                continue;
            }
            // Prefer a dataset over the root, because crates often list everything twice.
            let holder = holders.get(&i).and_then(|hs| {
                let best = hs.iter().find(|h| **h != root && **h != i).or(hs.first())?;
                place[*best].filter(|h| !self.things[*h].is_sky())
            });
            let by_path = self.things[t].path.clone();
            let odd_holder = holder.filter(|h| {
                *h != root_thing && self.things[*h].path.is_none() && !self.is_inside(*h, t)
            });
            let parent = if let Some(h) = odd_holder {
                h
            } else if let Some(p) = &by_path {
                self.folder_for(p, here, &mut folders)
            } else {
                let h = holder.filter(|h| !self.is_inside(*h, t)).unwrap_or(root_thing);
                if self.things[t].is_file()
                    && let Some(site) = uri::host(&self.things[t].id)
                {
                    web.entry((h, site.to_string())).or_default().push(t);
                }
                h
            };
            self.things[t].parent = Some(parent);
        }
        for ((holder, site), files) in web {
            if files.len() < WEB_GROUP {
                continue;
            }
            let mut g = blank("", here);
            g.role = Role::Folder { implied: true };
            g.name = format!("Files on {site}");
            g.parent = Some(holder);
            g.described = false;
            let g = self.add(g);
            for f in files {
                self.things[f].parent = Some(g);
            }
        }

        self.link_props(&entities, &by_key, &place, here);
        if scan {
            self.add_undescribed(&source, here, &mut folders);
        }
        self.load_nested(&source, here, depth, &folders);
        Ok(())
    }

    /// Opens every crate that sits inside this one.
    fn load_nested(
        &mut self,
        source: &Source,
        here: usize,
        depth: usize,
        folders: &BTreeMap<String, ThingId>,
    ) {
        if depth + 1 >= MAX_DEPTH {
            return;
        }
        let mut found = Vec::new();
        for (path, &t) in folders {
            if !path.is_empty()
                && self.things[t].home == here
                && let Some(document) = source.sub(path).metadata()
            {
                found.push((t, source.sub(path), document));
            }
        }
        for (t, thing) in self.things.iter().enumerate() {
            if thing.home != here || !thing.is_file() {
                continue;
            }
            let Some(path) = &thing.path else { continue };
            let looks_right = path.ends_with(".crate.zip")
                || (path.ends_with(".zip")
                    && thing.props.iter().any(|p| {
                        p.name == "conformsTo"
                            && p.values.iter().any(|v| match v {
                                Value::Thing(_) => false,
                                Value::Text(s) | Value::Dangling(s) => is_generic(s),
                            })
                    }));
            if looks_right && let Some((inner, document)) = source.open_inner_zip(path) {
                found.push((t, inner, document));
            }
        }
        for (t, inner, document) in found {
            let was = self.things[t].role;
            if let Err(e) = self.load(inner, document, Some(t), Some(here), depth + 1) {
                self.things[t].role = was;
                let name = self.things[t].name.clone();
                self.notes.push(format!("The crate inside {name} could not be read. {e}"));
            }
        }
    }

    /// Adds files that are in the crate but not in its metadata.
    fn add_undescribed(
        &mut self,
        source: &Source,
        here: usize,
        folders: &mut BTreeMap<String, ThingId>,
    ) {
        let (files, cut) = source.list();
        let known: HashSet<&str> = self
            .things
            .iter()
            .filter(|t| t.home == here)
            .filter_map(|t| t.path.as_deref())
            .collect();
        // Files inside a nested crate are that crate's business.
        let nested: Vec<String> = files
            .iter()
            .filter_map(|(p, _)| {
                p.strip_suffix("ro-crate-metadata.json")
                    .or_else(|| p.strip_suffix("ro-crate-metadata.jsonld"))
            })
            .filter(|p| p.ends_with('/'))
            .map(str::to_string)
            .collect();
        let extra: Vec<(String, u64)> = files
            .iter()
            .filter(|(p, _)| {
                !known.contains(p.as_str())
                    && !is_crate_furniture(p)
                    && !nested.iter().any(|n| p.starts_with(n.as_str()))
            })
            .cloned()
            .collect();
        for folder in &nested {
            let folder = folder.trim_end_matches('/');
            // A crate inside a deeper nested crate is found when that one is opened.
            let inside_other = nested.iter().any(|n| folder.starts_with(n.as_str()));
            if !folders.contains_key(folder) && !inside_other {
                let t = self.folder_for(&format!("{folder}/x"), here, folders);
                self.things[t].described = false;
            }
        }
        if cut || extra.len() > MAX_UNDESCRIBED {
            let name = self.things[self.crates[here].thing].name.clone();
            self.notes.push(format!(
                "{name} has more files that its metadata does not describe than can be shown. \
                 The first {} are here.",
                extra.len().min(MAX_UNDESCRIBED)
            ));
        }
        for (path, size) in extra.into_iter().take(MAX_UNDESCRIBED) {
            let mut t = blank(&path, here);
            t.name = uri::last_segment(&path).to_string();
            t.size = Some(size);
            t.described = false;
            t.role = Role::File { family: family(&path, "", &[]), state: FileState::Undescribed };
            t.parent = Some(self.folder_for(&path, here, folders));
            t.path = Some(path);
            self.add(t);
        }
    }

    /// The folder that a path sits in. Folders that only exist in paths are made as needed.
    fn folder_for(
        &mut self,
        path: &str,
        here: usize,
        folders: &mut BTreeMap<String, ThingId>,
    ) -> ThingId {
        let dir = path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        if let Some(t) = folders.get(dir) {
            return *t;
        }
        let parent = self.folder_for(dir, here, folders);
        let mut t = blank(&format!("{dir}/"), here);
        t.name = uri::last_segment(dir).to_string();
        t.role = Role::Folder { implied: true };
        t.path = Some(dir.to_string());
        t.parent = Some(parent);
        t.described = false;
        let t = self.add(t);
        folders.insert(dir.to_string(), t);
        t
    }

    fn is_inside(&self, mut at: ThingId, outer: ThingId) -> bool {
        loop {
            if at == outer {
                return true;
            }
            match self.things[at].parent {
                Some(p) => at = p,
                None => return false,
            }
        }
    }

    fn add(&mut self, t: Thing) -> ThingId {
        self.things.push(t);
        self.things.len() - 1
    }

    /// Finds or makes an identifier or other contextual thing.
    fn sky(&mut self, id: &str, types: &[String], here: usize) -> ThingId {
        let t = self.shared_thing(id, types, here);
        self.crates[here].ids.insert(local_key(id), t);
        t
    }

    fn shared_thing(&mut self, id: &str, types: &[String], here: usize) -> ThingId {
        // `#anna` in one crate is not `#anna` in another, but a full URI is the same everywhere.
        let key = if uri::is_absolute(id) { uri::same_key(id) } else { format!("{here} {id}") };
        if let Some(&t) = self.shared.get(&key) {
            if !self.things[t].crates.contains(&here) {
                self.things[t].crates.push(here);
            }
            if !types.is_empty() && self.things[t].types.is_empty() {
                self.things[t].role = Role::Sky(uri::sky_for(types, id));
            }
            return t;
        }
        let mut t = blank(id, here);
        t.role = Role::Sky(uri::sky_for(types, id));
        t.described = !types.is_empty();
        t.name = if uri::is_absolute(id) {
            uri::short_label(id)
        } else {
            uri::last_segment(id).trim_start_matches(['#', '_', ':']).to_string()
        };
        let t = self.add(t);
        self.shared.insert(key, t);
        t
    }

    /// Copies the plain facts about an entity onto its thing.
    fn fill(&mut self, ix: ThingId, e: &Entity, fallback: &str) {
        let name =
            texts(e.json.get("name")).into_iter().find(|n| !n.trim().is_empty()).or_else(|| {
                let given = texts(e.json.get("givenName")).join(" ");
                let family = texts(e.json.get("familyName")).join(" ");
                let full = format!("{given} {family}").trim().to_string();
                (!full.is_empty()).then_some(full)
            });
        let description = texts(e.json.get("description")).into_iter().next();
        let t = &mut self.things[ix];
        t.described = true;
        for ty in &e.types {
            if !t.types.contains(ty) {
                t.types.push(ty.clone());
            }
        }
        if let Some(n) = name {
            t.name = n.split_whitespace().collect::<Vec<_>>().join(" ");
        } else if t.name.is_empty() {
            let from_path = uri::last_segment(t.path.as_deref().unwrap_or(&t.id));
            t.name = match from_path {
                "" | "." => fallback.to_string(),
                p => p.to_string(),
            };
        }
        if description.is_some() {
            t.description = description;
        }
    }

    /// Turns every property into text or links.
    fn link_props(
        &mut self,
        entities: &[Entity],
        by_key: &HashMap<String, usize>,
        place: &[Option<ThingId>],
        here: usize,
    ) {
        for (i, e) in entities.iter().enumerate() {
            let Some(from) = place[i] else { continue };
            for (name, json) in e.json {
                if name.starts_with('@') || name == "name" || name == "description" {
                    continue;
                }
                let mut values = Vec::new();
                for item in items(json) {
                    let value = match item {
                        Json::Object(o) if o.contains_key("@id") => {
                            let id = o["@id"].as_str().unwrap_or_default();
                            if is_generic(id) {
                                // This only says "I am an RO-Crate", which is shown in other ways.
                                values.push(Value::Text(id.to_string()));
                                continue;
                            }
                            match by_key.get(&local_key(id)).and_then(|&j| place[j]) {
                                Some(t) => Value::Thing(t),
                                None if uri::is_absolute(id) => {
                                    Value::Thing(self.sky(id, &[], here))
                                }
                                None => Value::Dangling(id.to_string()),
                            }
                        }
                        other => {
                            let Some(text) = text_of(other) else { continue };
                            let trimmed = text.trim();
                            let linkable = uri::is_web(trimmed)
                                || ["doi:", "urn:uuid:", "swh:"]
                                    .iter()
                                    .any(|p| trimmed.starts_with(p));
                            if linkable && uri::same_key(trimmed) != uri::same_key(&e.id) {
                                match by_key.get(&local_key(trimmed)).and_then(|&j| place[j]) {
                                    Some(t) => Value::Thing(t),
                                    None => Value::Thing(self.sky(trimmed, &[], here)),
                                }
                            } else {
                                Value::Text(text)
                            }
                        }
                    };
                    if value != Value::Thing(from) && !values.contains(&value) {
                        values.push(value);
                    }
                }
                if values.is_empty() {
                    continue;
                }
                // The same person can be described in several crates, so join the facts up.
                let props = &mut self.things[from].props;
                match props.iter_mut().find(|p| &p.name == name) {
                    Some(p) => {
                        for v in values {
                            if !p.values.contains(&v) {
                                p.values.push(v);
                            }
                        }
                    }
                    None => props.push(Prop { name: name.clone(), values }),
                }
            }
        }
    }

    fn finish(mut self) -> Universe {
        self.fold_chains();
        for t in &mut self.things {
            if t.crates.is_empty() {
                t.crates.push(t.home);
            }
        }
        for i in 0..self.things.len() {
            if let Some(p) = self.things[i].parent {
                self.things[p].children.push(i);
            }
            let out: Vec<Link> = self.things[i]
                .props
                .iter()
                .flat_map(|p| {
                    p.values.iter().filter_map(|v| match v {
                        Value::Thing(o) => Some(Link { prop: p.name.clone(), other: *o }),
                        _ => None,
                    })
                })
                .collect();
            for l in &out {
                self.things[l.other].inc.push(Link { prop: l.prop.clone(), other: i });
            }
            self.things[i].out = out;
        }
        // Folders first, then files, each in name order.
        let order: Vec<(bool, String)> =
            self.things.iter().map(|t| (t.is_file(), t.name.to_lowercase())).collect();
        for t in &mut self.things {
            t.children.sort_by(|a, b| order[*a].cmp(&order[*b]));
        }
        self.sort_sky_by_use();
        Universe { things: self.things, crates: self.crates, notes: self.notes }
    }

    /// How a URI is used often says more about it than its address does.
    fn sort_sky_by_use(&mut self) {
        for i in 0..self.things.len() {
            let Role::Sky(sky) = self.things[i].role else { continue };
            let used = |names: &[&str]| {
                self.things[i].inc.iter().any(|l| names.contains(&l.prop.as_str()))
            };
            let vague = matches!(sky, Sky::Web | Sky::Other);
            let new = if used(&["license"]) && !matches!(sky, Sky::People | Sky::Organisations) {
                Sky::Licences
            } else if vague && used(&["author", "creator", "contributor", "agent"]) {
                Sky::People
            } else if vague && used(&["affiliation", "publisher", "funder", "sourceOrganization"]) {
                Sky::Organisations
            } else if vague && used(&["citation"]) {
                Sky::Publications
            } else if vague && used(&["encodingFormat", "conformsTo", "inDefinedTermSet"]) {
                Sky::Standards
            } else if vague && used(&["programmingLanguage", "softwareRequirements", "instrument"])
            {
                Sky::Software
            } else {
                continue;
            };
            self.things[i].role = Role::Sky(new);
        }
    }

    /// Joins `a`, `a/b` and `a/b/c` into one folder when nothing else is in between.
    fn fold_chains(&mut self) {
        let mut children: Vec<Vec<ThingId>> = vec![Vec::new(); self.things.len()];
        for (i, t) in self.things.iter().enumerate() {
            if let Some(p) = t.parent {
                children[p].push(i);
            }
        }
        let mut gone = vec![false; self.things.len()];
        for i in 0..self.things.len() {
            if self.things[i].role != (Role::Folder { implied: true }) || gone[i] {
                continue;
            }
            // Folders are made parents first, so follow the chain down from its top.
            let mut at = i;
            let mut label = self.things[i].name.clone();
            while let [only] = children[at][..] {
                let next = &self.things[only];
                if !matches!(next.role, Role::Folder { .. }) {
                    break;
                }
                let described = next.described;
                let part = uri::last_segment(next.path.as_deref().unwrap_or(&next.name));
                label = format!("{label}/{part}");
                gone[at] = true;
                self.things[only].parent = self.things[at].parent;
                at = only;
                if described {
                    break;
                }
            }
            if at != i && !self.things[at].described {
                self.things[at].name = label;
            }
        }
        // Renumber everything that is left.
        let mut new_ix = vec![0; self.things.len()];
        let mut next = 0;
        for (i, g) in gone.iter().enumerate() {
            new_ix[i] = next;
            next += usize::from(!g);
        }
        let mut keep = gone.iter().map(|g| !g);
        self.things.retain(|_| keep.next().unwrap());
        for t in &mut self.things {
            t.parent = t.parent.map(|p| new_ix[p]);
            for v in t.props.iter_mut().flat_map(|p| &mut p.values) {
                if let Value::Thing(o) = v {
                    *o = new_ix[*o];
                }
            }
        }
        for c in &mut self.crates {
            c.thing = new_ix[c.thing];
            c.ids.values_mut().for_each(|t| *t = new_ix[*t]);
        }
    }
}

fn blank(id: &str, home: usize) -> Thing {
    Thing {
        id: id.to_string(),
        name: String::new(),
        description: None,
        types: Vec::new(),
        role: Role::Folder { implied: false },
        home,
        crates: vec![home],
        parent: None,
        children: Vec::new(),
        props: Vec::new(),
        out: Vec::new(),
        inc: Vec::new(),
        path: None,
        size: None,
        described: true,
        unlinked: false,
    }
}

/// Gathers entities, including any that were written inside another instead of in the list.
fn collect<'a>(
    json: &'a Json,
    top: bool,
    out: &mut Vec<Entity<'a>>,
    by_key: &mut HashMap<String, usize>,
) {
    match json {
        Json::Array(a) => a.iter().for_each(|j| collect(j, top, out, by_key)),
        Json::Object(o) => {
            if let Some(id) = o.get("@id").and_then(Json::as_str)
                && (top || o.len() > 1)
            {
                let key = local_key(id);
                if let Entry::Vacant(place) = by_key.entry(key) {
                    place.insert(out.len());
                    out.push(Entity { id: id.to_string(), types: texts(o.get("@type")), json: o });
                }
            }
            o.values().for_each(|j| collect(j, false, out, by_key));
        }
        _ => {}
    }
}

/// `data`, `data/` and `./data/` are the same thing inside one crate.
fn local_key(id: &str) -> String {
    if uri::is_absolute(id) {
        uri::same_key(id)
    } else if id.starts_with('#') || id.starts_with("_:") {
        id.to_string()
    } else {
        clean_path(id).unwrap_or_else(|| id.to_string())
    }
}

fn is_descriptor_file(id: &str) -> bool {
    matches!(id.trim_start_matches("./"), "ro-crate-metadata.json" | "ro-crate-metadata.jsonld")
}

/// Files that belong to RO-Crate itself, not to the data.
fn is_crate_furniture(path: &str) -> bool {
    is_descriptor_file(path)
        || path.ends_with("-ro-crate-metadata.json")
        || path == "ro-crate-preview.html"
        || path.starts_with("ro-crate-preview_files/")
}

/// Follows the specification: the descriptor's `about` names the root. The later steps are for
/// crates that do not quite follow it.
fn find_root(
    entities: &[Entity],
    by_key: &HashMap<String, usize>,
) -> Option<(Option<usize>, usize)> {
    let about = |i: usize| {
        let about = items(entities[i].json.get("about")?).next()?;
        let id = about.get("@id").and_then(Json::as_str).or(about.as_str())?;
        by_key.get(&local_key(id)).copied()
    };
    let descriptors = ["ro-crate-metadata.json", "ro-crate-metadata.jsonld"]
        .iter()
        .filter_map(|n| by_key.get(*n).copied())
        .chain((0..entities.len()).filter(|&i| {
            let id = &entities[i].id;
            id.ends_with("ro-crate-metadata.json") || id.ends_with("ro-crate-metadata.jsonld")
        }))
        .chain(
            (0..entities.len())
                .filter(|&i| !is_folder(&entities[i].types) && says_crate(entities[i].json)),
        );
    for d in descriptors {
        if let Some(root) = about(d) {
            return Some((Some(d), root));
        }
    }
    let plain = by_key.get("").copied().filter(|&i| is_folder(&entities[i].types))?;
    Some((None, plain))
}

fn part_lists(entities: &[Entity], by_key: &HashMap<String, usize>) -> BTreeMap<usize, Vec<usize>> {
    let mut out = BTreeMap::new();
    for (i, e) in entities.iter().enumerate() {
        if !is_folder(&e.types) {
            continue;
        }
        let list: Vec<usize> = ["hasPart", "hasMember"]
            .iter()
            .filter_map(|p| e.json.get(*p))
            .flat_map(items)
            .filter_map(|v| v.get("@id").and_then(Json::as_str).or(v.as_str()))
            .filter_map(|id| by_key.get(&local_key(id)).copied())
            .filter(|&j| j != i)
            .collect();
        out.insert(i, list);
    }
    out
}

fn reachable(root: usize, parts: &BTreeMap<usize, Vec<usize>>) -> HashSet<usize> {
    let mut seen = HashSet::from([root]);
    let mut stack = vec![root];
    while let Some(i) = stack.pop() {
        for &j in parts.get(&i).into_iter().flatten() {
            if seen.insert(j) {
                stack.push(j);
            }
        }
    }
    seen
}

/// The path inside the crate, or `None` for something on the web or a `#name`.
fn inner_path(id: &str, root_id: &str) -> Option<String> {
    if id.starts_with('#') || id.starts_with("_:") {
        return None;
    }
    if uri::is_absolute(id) {
        // In a detached crate the root is itself a web address.
        let base = uri::is_absolute(root_id).then(|| root_id.trim_end_matches('/'))?;
        let rest = id.strip_prefix(base)?.strip_prefix('/')?;
        return clean_path(rest).filter(|p| !p.is_empty());
    }
    clean_path(id).filter(|p| !p.is_empty())
}

fn has_type(types: &[String], names: &[&str]) -> bool {
    types.iter().any(|t| {
        let short = t.rsplit([':', '/', '#']).next().unwrap_or(t);
        names.contains(&short)
    })
}

fn is_folder(types: &[String]) -> bool {
    has_type(types, &["Dataset", "RepositoryCollection", "RepositoryObject"])
}

fn is_file(types: &[String]) -> bool {
    has_type(types, &["File", "MediaObject"])
}

fn is_generic(uri: &str) -> bool {
    let key = uri::same_key(uri);
    key == GENERIC_PROFILE
        || key
            .strip_prefix(GENERIC_PROFILE)
            .and_then(|r| r.strip_prefix('/'))
            .is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit()) && !v.contains('/'))
}

fn says_crate(json: &Map<String, Json>) -> bool {
    json.get("conformsTo").is_some_and(|c| ids(c).iter().any(|id| is_generic(id)))
}

/// Splits `conformsTo` into the RO-Crate version and any other profiles.
fn split_profiles(json: Option<&Json>) -> (Option<String>, Vec<String>) {
    let mut version = None;
    let mut others = Vec::new();
    for id in json.map(ids).unwrap_or_default() {
        if is_generic(&id) {
            let tail = uri::last_segment(&id);
            if tail != "crate" {
                version = Some(tail.to_string());
            }
        } else {
            others.push(id);
        }
    }
    (version, others)
}

fn items(json: &Json) -> impl Iterator<Item = &Json> {
    let list = match json {
        Json::Array(a) => a.as_slice(),
        Json::Object(o) if o.contains_key("@list") => {
            o["@list"].as_array().map(Vec::as_slice).unwrap_or_default()
        }
        other => std::slice::from_ref(other),
    };
    list.iter()
}

fn ids(json: &Json) -> Vec<String> {
    items(json)
        .filter_map(|v| v.get("@id").and_then(Json::as_str).or(v.as_str()))
        .map(str::to_string)
        .collect()
}

fn text_of(json: &Json) -> Option<String> {
    match json {
        Json::Null => None,
        Json::String(s) => Some(s.clone()),
        Json::Bool(b) => Some(if *b { "yes" } else { "no" }.to_string()),
        Json::Number(n) => Some(n.to_string()),
        Json::Array(a) => Some(a.iter().filter_map(text_of).collect::<Vec<_>>().join(", ")),
        Json::Object(o) => match o.get("@value") {
            Some(v) => text_of(v),
            None => Some(
                o.iter()
                    .filter(|(k, _)| !k.starts_with('@'))
                    .filter_map(|(k, v)| Some(format!("{k}: {}", text_of(v)?)))
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
        },
    }
}

fn texts(json: Option<&Json>) -> Vec<String> {
    json.map(|j| items(j).filter(|v| v.get("@id").is_none()).filter_map(text_of).collect())
        .unwrap_or_default()
}

/// `contentSize` is meant to be bytes, but crates also hold values such as `12.5 MB`.
fn content_size(json: Option<&Json>) -> Option<u64> {
    parse_size(texts(json).first()?)
}

pub fn parse_size(text: &str) -> Option<u64> {
    let text = text.trim().replace(',', "");
    let split = text.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(text.len());
    let number: f64 = text[..split].parse().ok()?;
    let unit = text[split..].trim().to_lowercase();
    let scale = match unit.as_str() {
        "" | "b" | "byte" | "bytes" => 1.0,
        "k" | "kb" => 1e3,
        "kib" => 1024.0,
        "m" | "mb" => 1e6,
        "mib" => 1024.0 * 1024.0,
        "g" | "gb" => 1e9,
        "gib" => 1024f64.powi(3),
        "t" | "tb" => 1e12,
        "tib" => 1024f64.powi(4),
        _ => return None,
    };
    Some((number * scale) as u64)
}

fn family(id: &str, format: &str, types: &[String]) -> Family {
    if has_type(types, &["ComputationalWorkflow", "SoftwareSourceCode", "HowTo"]) {
        return Family::Code;
    }
    if has_type(types, &["ImageObject", "VideoObject", "AudioObject"]) {
        return Family::Image;
    }
    let name = uri::last_segment(id).split(['?', '#']).next().unwrap_or("").to_lowercase();
    // `reads.fastq.gz` is data that happens to be compressed.
    let bare =
        [".gz", ".bz2", ".xz", ".zst"].iter().find_map(|z| name.strip_suffix(z)).unwrap_or(&name);
    let ext = bare.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    let packed = bare.len() < name.len();
    match ext {
        "csv" | "tsv" | "json" | "jsonld" | "geojson" | "xml" | "rdf" | "ttl" | "nt" | "nq"
        | "yaml" | "yml" | "toml" | "xlsx" | "xls" | "ods" | "parquet" | "feather" | "h5"
        | "hdf5" | "nc" | "npy" | "npz" | "mat" | "rds" | "rdata" | "db" | "sqlite" | "fasta"
        | "fa" | "fastq" | "fq" | "bam" | "sam" | "cram" | "vcf" | "bed" | "gtf" | "gff"
        | "gff3" | "bw" | "bigwig" | "bai" | "pdb" | "mol" | "sdf" | "mzml" | "dat" | "grid"
        | "sav" | "shp" | "gpkg" | "eaf" | "arff" | "buf" | "hdr" => return Family::Data,
        "py" | "r" | "rmd" | "ipynb" | "jl" | "js" | "ts" | "java" | "c" | "h" | "cpp" | "hpp"
        | "cc" | "rs" | "go" | "rb" | "pl" | "pm" | "sh" | "bash" | "cwl" | "nf" | "wdl"
        | "smk" | "ga" | "gxwf" | "sql" | "m" | "f90" | "scala" | "kt" | "swift" | "php"
        | "css" | "knwf" | "cmd" | "groovy" => return Family::Code,
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "tif" | "tiff" | "webp" | "bmp" | "eps"
        | "mp3" | "wav" | "flac" | "ogg" | "mp4" | "mov" | "avi" | "mkv" | "webm" | "dcm"
        | "czi" | "nii" => return Family::Image,
        "md" | "txt" | "pdf" | "doc" | "docx" | "odt" | "rtf" | "html" | "htm" | "tex" | "rst"
        | "ppt" | "pptx" | "odp" | "epub" | "log" | "bib" | "cff" => return Family::Document,
        "zip" | "tar" | "tgz" | "7z" | "rar" | "sif" | "img" => return Family::Archive,
        _ => {}
    }
    let format = format.to_lowercase();
    let any = |keys: &[&str]| keys.iter().any(|k| format.contains(k));
    if any(&["image/", "video/", "audio/"]) {
        Family::Image
    } else if any(&["zip", "x-tar", "gzip"]) && !packed {
        Family::Archive
    } else if any(&["python", "javascript", "x-sh", "workflow", "source"]) {
        Family::Code
    } else if any(&["csv", "json", "xml", "yaml", "spreadsheet", "excel", "hdf", "netcdf"]) {
        Family::Data
    } else if any(&["text/", "pdf", "word", "document"]) {
        Family::Document
    } else if packed {
        Family::Archive
    } else {
        Family::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::search::Index;

    fn sample() -> Universe {
        Universe::from_zip_bytes(crate::SAMPLE).unwrap()
    }

    fn named(u: &Universe, name: &str) -> ThingId {
        let found: Vec<_> = (0..u.things.len()).filter(|&t| u.things[t].name == name).collect();
        assert_eq!(found.len(), 1, "{name}");
        found[0]
    }

    fn json_crate(graph: &str) -> Universe {
        let source =
            Source::open(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml").as_path())
                .unwrap()
                .0;
        let text = format!(r#"{{"@graph": [{graph}]}}"#);
        Universe::from_source(source, Document { name: String::new(), text }).unwrap()
    }

    const TOP: &str = r#"{"@id": "ro-crate-metadata.json", "about": {"@id": "./"},
        "conformsTo": {"@id": "https://w3id.org/ro/crate/1.1"}}"#;

    #[test]
    fn crates_inside_crates_are_opened() {
        let u = sample();
        assert_eq!(u.crates.len(), 4);
        let card = named(&u, "Model card");
        let trail: Vec<_> = u.trail(card).iter().map(|t| u.things[*t].name.as_str()).collect();
        assert_eq!(
            trail,
            ["Rock pool survey", "Diversity analysis", "Prediction model", "Model card"]
        );
        assert_eq!(u.crates[0].spec.as_deref(), Some("1.2"));
        assert!(u.notes.is_empty(), "{:?}", u.notes);
    }

    #[test]
    fn an_identifier_is_one_thing_however_many_crates_use_it() {
        let u = sample();
        let sofia = &u.things[named(&u, "Sofia Marchetti")];
        assert_eq!(sofia.crates.len(), 2);
        let fair = &u.things[named(
            &u,
            "The FAIR Guiding Principles for scientific data management and stewardship",
        )];
        assert_eq!(fair.crates.len(), 2);
        assert_eq!(fair.inc.iter().filter(|l| l.prop == "citation").count(), 2);
        assert_eq!(u.things[named(&u, "CC0 1.0")].role, Role::Sky(Sky::Licences));
    }

    #[test]
    fn the_file_and_the_view_agree() {
        let u = sample();
        for c in 0..u.crates.len() {
            let raw = u.raw(c);
            check_raw(&u, c, &raw);
        }
        // A nested crate is described twice, under a different name each time.
        let nested = named(&u, "Diversity analysis");
        assert_eq!(u.files_with(nested), [0, u.crate_of(nested)]);
        for (c, id) in [(0, r#""analysis/""#), (u.crate_of(nested), r#""./""#)] {
            let raw = u.raw(c);
            let block = &raw.blocks[raw.block_of(nested).unwrap()];
            assert!(raw.text[block.span.clone()].contains(id));
        }
        let raw = u.raw(0);
        let len = named(&u, "Len Hartley");
        assert!(raw.references(len).any(|m| m.prop.as_deref() == Some("author")));
        assert!(!raw.found.contains_key(&named(&u, "counts-draft-old.csv")));
    }

    /// Every described thing can be found in its file, and every link in the view is a reference
    /// in the text.
    fn check_raw(u: &Universe, c: usize, raw: &Raw) {
        for (t, thing) in u.things.iter().enumerate() {
            if thing.described && !thing.is_sky() && thing.home == c && !thing.is_crate() {
                let block =
                    raw.block_of(t).unwrap_or_else(|| panic!("{} is in the file", thing.id));
                assert_eq!(raw.blocks[block].thing, Some(t));
                for l in &thing.out {
                    let written = raw.references(l.other).any(|m| {
                        m.block == Some(block) && m.prop.as_deref() == Some(l.prop.as_str())
                    });
                    assert!(written, "{} {} {}", thing.id, l.prop, u.things[l.other].id);
                }
            }
        }
    }

    #[test]
    fn missing_and_undescribed_files_are_found() {
        let u = sample();
        let with = |s: FileState| -> Vec<&str> {
            u.things
                .iter()
                .filter(|t| matches!(t.role, Role::File { state, .. } if state == s))
                .map(|t| t.name.as_str())
                .collect()
        };
        assert_eq!(with(FileState::Missing), ["Acidity"]);
        assert_eq!(with(FileState::Undescribed), ["counts-draft-old.csv"]);
        let old = named(&u, "counts-draft-old.csv");
        assert_eq!(u.things[u.things[old].parent.unwrap()].name, "Survey counts");
    }

    #[test]
    fn a_folder_opens_the_same_as_its_zip() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("sample");
        let (a, b) = (Universe::open(&folder).unwrap(), sample());
        let names = |u: &Universe| -> Vec<String> {
            let mut v: Vec<_> =
                u.things.iter().map(|t| format!("{} {:?}", t.name, t.size)).collect();
            v.sort();
            v
        };
        assert_eq!(names(&a), names(&b));
        // The same place can be found in both.
        for t in 0..b.things.len() {
            let there = a.find(&b.address(t)).unwrap();
            assert_eq!(a.address(there), b.address(t));
        }
    }

    #[test]
    fn connections_are_found() {
        let u = sample();
        let path = u.connect(named(&u, "Weights"), named(&u, "Brown University")).unwrap();
        let names: Vec<_> = path.iter().map(|t| u.things[*t].name.as_str()).collect();
        assert_eq!(names, ["Weights", "Sofia Marchetti", "Brown University"]);
        assert_eq!(u.joined_by(path[0], path[1]), Some(("author", true)));
        assert_eq!(u.holder_of_all(&path), Some(named(&u, "Prediction model")));

        // A person is a better explanation than a shared file format.
        let path = u.connect(named(&u, "Autumn counts"), named(&u, "Brown University")).unwrap();
        let names: Vec<_> = path.iter().map(|t| u.things[*t].name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Autumn counts",
                "Survey counts",
                "Rock pool survey",
                "Josiah Carberry",
                "Brown University"
            ]
        );
        assert_eq!(u.holder_of_all(&path), Some(u.root()));
    }

    #[test]
    fn searches() {
        let u = sample();
        let index = Index::new(&u);
        let find = |q: &str| -> Vec<&str> {
            index.search(&u, q).iter().map(|h| u.things[h.thing].name.as_str()).collect()
        };
        assert_eq!(find("salinity")[0], "Salinity");
        assert_eq!(find("salinty")[0], "Salinity");
        assert_eq!(find("is:missing"), ["Acidity"]);
        assert_eq!(find("0000-0002-1825-0097"), ["Josiah Carberry"]);
        assert_eq!(find("type:person sofia"), ["Sofia Marchetti"]);
        assert_eq!(find("ext:md in:analysis"), ["Model card"]);
        assert_eq!(find("uses:apache"), ["Diversity analysis"]);
        assert_eq!(find("size:>3kb").len(), 2);
        assert!(find("is:shared").contains(&"Josiah Carberry"));
        assert!(find("zzzzzz").is_empty());
        // Half-typed narrowing words do not hide the rest of the search.
        assert_eq!(find("salinity type:")[0], "Salinity");
    }

    #[test]
    fn folders_come_from_paths_when_the_metadata_has_none() {
        let u = json_crate(&format!(
            r#"{TOP}, {{"@id": "./", "@type": "Dataset", "hasPart": [{{"@id": "a/b/one.csv"}}, {{"@id": "a/b/two.csv"}}]}},
            {{"@id": "a/b/one.csv", "@type": "File"}}, {{"@id": "a/b/two.csv", "@type": "File"}}"#
        ));
        let folder = named(&u, "a/b");
        assert_eq!(u.things[folder].children.len(), 2);
        assert_eq!(u.things[folder].parent, Some(u.root()));
        assert_eq!(u.things[folder].role, Role::Folder { implied: true });
    }

    #[test]
    fn datasets_that_hold_each_other_do_not_cause_a_loop() {
        let u = json_crate(&format!(
            r##"{TOP}, {{"@id": "./", "@type": "Dataset", "hasPart": {{"@id": "#a"}}}},
            {{"@id": "#a", "@type": "Dataset", "hasPart": {{"@id": "#b"}}}},
            {{"@id": "#b", "@type": "Dataset", "hasPart": [{{"@id": "#a"}}, {{"@id": "./"}}]}}"##
        ));
        for t in 0..u.things.len() {
            assert_eq!(u.trail(t)[0], u.root());
        }
    }

    #[test]
    fn a_crate_that_is_only_mentioned_stays_closed() {
        let u = json_crate(&format!(
            r#"{TOP}, {{"@id": "./", "@type": "Dataset", "hasPart": {{"@id": "https://example.org/other/"}}}},
            {{"@id": "https://example.org/other/", "@type": "Dataset", "name": "Other",
              "conformsTo": {{"@id": "https://w3id.org/ro/crate"}}}}"#
        ));
        assert_eq!(u.things[named(&u, "Other")].role, Role::ClosedCrate);
        assert_eq!(u.crates.len(), 1);
    }

    #[test]
    fn broken_metadata_gives_a_reason() {
        let source =
            Source::open(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml").as_path())
                .unwrap()
                .0;
        let open = |text: &str| {
            let document = Document { name: String::new(), text: text.to_string() };
            Universe::from_source(source.clone(), document).err().unwrap()
        };
        assert!(open("{").contains("not valid JSON"));
        assert!(open("{}").contains("@graph"));
        assert!(open(r#"{"@graph": []}"#).contains("root"));
    }

    /// Opens every crate under a folder. Run it with
    /// `CRATES=/some/folder cargo test corpus -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs a folder of crates"]
    fn corpus() {
        let mut stack = vec![std::path::PathBuf::from(std::env::var_os("CRATES").unwrap())];
        while let Some(at) = stack.pop() {
            for entry in std::fs::read_dir(&at).unwrap().flatten() {
                let path = entry.path();
                if entry.file_type().unwrap().is_dir() {
                    stack.push(path);
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.ends_with("ro-crate-metadata.json")
                    && !name.ends_with("ro-crate-metadata.jsonld")
                {
                    continue;
                }
                for target in [at.clone(), path.clone()] {
                    let start = std::time::Instant::now();
                    match Universe::open(&target) {
                        Err(e) => println!("FAIL {} {e}", target.display()),
                        Ok(u) => {
                            let layout = crate::layout::Layout::new(&u);
                            assert_eq!(
                                layout.bodies().len(),
                                u.things.iter().filter(|t| !t.is_sky()).count(),
                                "every file and dataset has a place"
                            );
                            for c in 0..u.crates.len() {
                                check_raw(&u, c, &u.raw(c));
                            }
                            let files = u.things.iter().filter(|t| t.is_file()).count();
                            println!(
                                "ok {:>5} things {files:>4} files {:>2} crates {:>4} ms  {}",
                                u.things.len(),
                                u.crates.len(),
                                start.elapsed().as_millis(),
                                target.display()
                            );
                        }
                    }
                }
            }
        }
    }
}
