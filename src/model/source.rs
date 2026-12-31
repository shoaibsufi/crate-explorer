//! Reading files from a crate, whether it is a folder, a ZIP file or a ZIP inside a crate.
//!
//! Crates come from other people, so nothing here trusts the paths inside them: absolute paths
//! and paths that climb out of the crate with `..` are never opened.

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{BufReader, Cursor, Read, Seek},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use percent_encoding::percent_decode_str;
use zip::ZipArchive;

use super::raw::Document;

/// The most files we list from one crate, so that a huge folder cannot stall the app.
pub const MAX_LISTED: usize = 20_000;
/// The largest metadata document we read.
const MAX_METADATA: u64 = 256 * 1024 * 1024;
/// The largest ZIP inside a crate that we open in memory.
const MAX_INNER_ZIP: u64 = 256 * 1024 * 1024;

trait ReadSeek: Read + Seek + Send {}
impl<T: Read + Seek + Send> ReadSeek for T {}

struct ZipStore {
    archive: Mutex<ZipArchive<Box<dyn ReadSeek>>>,
    /// Path inside the archive, archive index and size, for files only.
    files: BTreeMap<String, (usize, u64)>,
}

#[derive(Clone)]
enum Store {
    Folder(PathBuf),
    Zip(Arc<ZipStore>),
}

/// A place that holds a crate's files.
#[derive(Clone)]
pub struct Source {
    store: Store,
    /// Folder inside the store, either empty or ending in `/`.
    prefix: String,
    /// False when only a metadata document was opened and its files are not beside it.
    pub has_payload: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stat {
    File(u64),
    Folder,
    Missing,
}

/// Decodes `%20` and similar, drops `./`, and refuses anything that would leave the crate.
pub fn clean_path(id: &str) -> Option<String> {
    let decoded = percent_decode_str(id).decode_utf8().ok()?;
    if decoded.starts_with('/') || decoded.contains('\\') || decoded.contains('\0') {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in decoded.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            // `C:` would start again from another drive on Windows.
            p if p.len() == 2 && p.ends_with(':') => return None,
            p => parts.push(p),
        }
    }
    Some(parts.join("/"))
}

impl Source {
    /// Opens a folder, a ZIP file or a metadata document. Also returns the metadata.
    pub fn open(path: &Path) -> Result<(Source, Document), String> {
        let meta =
            fs::metadata(path).map_err(|e| format!("Could not open {}: {e}", path.display()))?;
        if meta.is_dir() {
            let source = Source::folder(path.to_path_buf());
            return source.find_crate().ok_or_else(|| {
                format!(
                    "{} has no ro-crate-metadata.json file, so it is not an RO-Crate.",
                    path.display()
                )
            });
        }
        let mut magic = [0u8; 4];
        let is_zip = File::open(path).and_then(|mut f| f.read_exact(&mut magic)).is_ok()
            && &magic == b"PK\x03\x04";
        if is_zip {
            let file = File::open(path).map_err(|e| e.to_string())?;
            let source = Source::zip(Box::new(BufReader::new(file)))
                .ok_or_else(|| format!("{} is not a ZIP file that can be read.", path.display()))?;
            return source.find_crate().ok_or_else(|| {
                format!("{} has no ro-crate-metadata.json file inside it.", path.display())
            });
        }
        if meta.len() > MAX_METADATA {
            return Err(format!("{} is too large to be a metadata file.", path.display()));
        }
        let bytes =
            fs::read(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
        let text = String::from_utf8(bytes).map_err(|_| {
            format!("{} is not a text file, a ZIP file or a folder.", path.display())
        })?;
        let folder = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let mut source = Source::folder(folder);
        source.has_payload = false;
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        Ok((source, Document { name, text }))
    }

    /// Opens a ZIP held in memory.
    pub fn from_zip_bytes(bytes: Vec<u8>) -> Option<(Source, Document)> {
        Source::zip(Box::new(Cursor::new(bytes)))?.find_crate()
    }

    fn folder(path: PathBuf) -> Source {
        Source { store: Store::Folder(path), prefix: String::new(), has_payload: true }
    }

    fn zip(reader: Box<dyn ReadSeek>) -> Option<Source> {
        let mut archive = ZipArchive::new(reader).ok()?;
        let mut files = BTreeMap::new();
        for i in 0..archive.len() {
            let Ok(entry) = archive.by_index_raw(i) else { continue };
            if entry.is_dir() {
                continue;
            }
            let path = entry.name().ok().and_then(|n| clean_path_raw(&n));
            if let Some(path) = path {
                files.insert(path, (i, entry.size()));
            }
        }
        let store = Store::Zip(Arc::new(ZipStore { archive: Mutex::new(archive), files }));
        Some(Source { store, prefix: String::new(), has_payload: true })
    }

    /// Looks for the metadata document here, in a BagIt `data` folder, or in a single top folder.
    fn find_crate(self) -> Option<(Source, Document)> {
        if let Some(document) = self.metadata() {
            return Some((self, document));
        }
        let mut tries = vec!["data".to_string()];
        if let Store::Zip(zip) = &self.store {
            let mut tops: Vec<&str> =
                zip.files.keys().filter_map(|p| p.split_once('/').map(|(a, _)| a)).collect();
            tops.dedup();
            tops.retain(|t| *t != "__MACOSX");
            if let [only] = tops[..] {
                tries.push(only.to_string());
                tries.push(format!("{only}/data"));
            }
        }
        tries.into_iter().find_map(|t| {
            let inner = self.sub(&t);
            inner.metadata().map(|document| (inner, document))
        })
    }

    /// The metadata document at the top of this source.
    pub fn metadata(&self) -> Option<Document> {
        ["ro-crate-metadata.json", "ro-crate-metadata.jsonld"]
            .into_iter()
            .map(str::to_string)
            .chain(self.prefixed_metadata_name())
            .find_map(|name| {
                let bytes = self.read(&name, MAX_METADATA)?;
                Some(Document { text: String::from_utf8(bytes).ok()?, name })
            })
    }

    /// Detached crates may be saved as, for example, `survey-ro-crate-metadata.json`.
    fn prefixed_metadata_name(&self) -> Option<String> {
        let is_match = |n: &str| n.ends_with("-ro-crate-metadata.json");
        match &self.store {
            Store::Folder(root) => fs::read_dir(root.join(&self.prefix))
                .ok()?
                .flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .find(|n| is_match(n)),
            Store::Zip(zip) => zip
                .files
                .keys()
                .filter_map(|p| p.strip_prefix(&self.prefix))
                .find(|n| !n.contains('/') && is_match(n))
                .map(str::to_string),
        }
    }

    /// The same store, seen from a folder inside it.
    pub fn sub(&self, folder: &str) -> Source {
        let folder = folder.trim_matches('/');
        let prefix = if folder.is_empty() {
            self.prefix.clone()
        } else {
            format!("{}{folder}/", self.prefix)
        };
        Source { store: self.store.clone(), prefix, has_payload: true }
    }

    /// `path` must come from [`clean_path`].
    pub fn stat(&self, path: &str) -> Stat {
        let full = format!("{}{path}", self.prefix);
        match &self.store {
            Store::Folder(root) => match fs::metadata(root.join(&full)) {
                Ok(m) if m.is_dir() => Stat::Folder,
                Ok(m) => Stat::File(m.len()),
                Err(_) => Stat::Missing,
            },
            Store::Zip(zip) => {
                if let Some((_, size)) = zip.files.get(&full) {
                    return Stat::File(*size);
                }
                let folder = format!("{full}/");
                let has_children = zip
                    .files
                    .range(folder.clone()..)
                    .next()
                    .is_some_and(|(p, _)| p.starts_with(&folder));
                if has_children { Stat::Folder } else { Stat::Missing }
            }
        }
    }

    /// Reads up to `limit` bytes. Returns `None` if the file is missing.
    pub fn read(&self, path: &str, limit: u64) -> Option<Vec<u8>> {
        let full = format!("{}{path}", self.prefix);
        let mut out = Vec::new();
        match &self.store {
            Store::Folder(root) => {
                File::open(root.join(&full)).ok()?.take(limit).read_to_end(&mut out).ok()?;
            }
            Store::Zip(zip) => {
                let (index, _) = *zip.files.get(&full)?;
                let mut archive = zip.archive.lock().ok()?;
                archive.by_index(index).ok()?.take(limit).read_to_end(&mut out).ok()?;
            }
        }
        Some(out)
    }

    /// Opens a ZIP file that sits inside this crate, if it holds a crate itself.
    pub fn open_inner_zip(&self, path: &str) -> Option<(Source, Document)> {
        match self.stat(path) {
            Stat::File(size) if size <= MAX_INNER_ZIP => {}
            _ => return None,
        }
        if !self.read(path, 4)?.starts_with(b"PK\x03\x04") {
            return None;
        }
        Source::from_zip_bytes(self.read(path, MAX_INNER_ZIP)?)
    }

    /// Every file under this source with its size, sorted by path. The flag is true if the list
    /// was cut short at [`MAX_LISTED`].
    pub fn list(&self) -> (Vec<(String, u64)>, bool) {
        let mut out = Vec::new();
        let mut cut = false;
        match &self.store {
            Store::Folder(root) => {
                let base = root.join(&self.prefix);
                let mut stack = vec![(base, String::new())];
                while let Some((dir, rel)) = stack.pop() {
                    let Ok(entries) = fs::read_dir(&dir) else { continue };
                    for entry in entries.flatten() {
                        let Ok(name) = entry.file_name().into_string() else { continue };
                        // `file_type` does not follow links, so a link cannot cause a loop.
                        let Ok(kind) = entry.file_type() else { continue };
                        if is_clutter(&name) {
                            continue;
                        }
                        let path = format!("{rel}{name}");
                        if kind.is_dir() {
                            stack.push((entry.path(), format!("{path}/")));
                        } else if kind.is_file() {
                            if out.len() >= MAX_LISTED {
                                cut = true;
                                stack.clear();
                                break;
                            }
                            out.push((path, entry.metadata().map(|m| m.len()).unwrap_or(0)));
                        }
                    }
                }
                out.sort();
            }
            Store::Zip(zip) => {
                for (path, (_, size)) in zip.files.range(self.prefix.clone()..) {
                    let Some(rel) = path.strip_prefix(&self.prefix) else { break };
                    if rel.split('/').any(is_clutter) {
                        continue;
                    }
                    if out.len() >= MAX_LISTED {
                        cut = true;
                        break;
                    }
                    out.push((rel.to_string(), *size));
                }
            }
        }
        (out, cut)
    }

    /// Where the file is on disk, if the crate is a folder.
    pub fn disk_path(&self, path: &str) -> Option<PathBuf> {
        match &self.store {
            Store::Folder(root) => Some(root.join(&self.prefix).join(path)),
            Store::Zip(_) => None,
        }
    }
}

/// ZIP entry names are not percent-encoded, so they are cleaned without decoding.
fn clean_path_raw(name: &str) -> Option<String> {
    clean_path(&name.replace('%', "%25"))
}

fn is_clutter(name: &str) -> bool {
    matches!(name, ".git" | ".DS_Store" | "__MACOSX" | "Thumbs.db")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_cannot_leave_the_crate() {
        assert_eq!(clean_path("./a/../b/c%20d.txt").as_deref(), Some("b/c d.txt"));
        assert_eq!(clean_path("data/"), Some("data".into()));
        assert_eq!(clean_path("../secret"), None);
        assert_eq!(clean_path("a/../../secret"), None);
        assert_eq!(clean_path("a/%2e%2e/%2e%2e/secret"), None);
        assert_eq!(clean_path("/etc/passwd"), None);
        assert_eq!(clean_path("C:/Windows"), None);
    }
}
