//! Finding and downloading crates from WorkflowHub.
//!
//! Nothing here runs unless the person asks for it, and nothing about them or their crates is
//! sent: only the search words, the filters and the number of the workflow. There is no sign-in,
//! so only public workflows can be found.

use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    time::Duration,
};

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::Value;
use ureq::{Agent, http::Response};

use super::source::Source;

pub const HOME: &str = "https://workflowhub.eu";
/// The largest crate we download.
pub const MAX_DOWNLOAD: u64 = 500 * 1024 * 1024;
const MAX_JSON: u64 = 64 * 1024 * 1024;
/// The most pages of a list that we follow.
const MAX_PAGES: usize = 50;
const ENDING: &str = ".crate.zip";

/// The kinds of workflow that can be asked for: the word WorkflowHub uses, and its name.
pub const KINDS: [(&str, &str); 5] = [
    ("cwl", "Common Workflow Language"),
    ("galaxy", "Galaxy"),
    ("knime", "KNIME"),
    ("nextflow", "Nextflow"),
    ("snakemake", "Snakemake"),
];

/// One line in a list of workflows. WorkflowHub's lists hold only these two things.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: u32,
    pub title: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Workflow {
    pub id: u32,
    pub title: String,
    pub description: String,
    pub kind: Option<String>,
    pub licence: Option<String>,
    pub tags: Vec<String>,
    pub creators: String,
    /// The oldest first. There is always at least one.
    pub versions: Vec<u32>,
    pub latest: u32,
    /// The day of the last change, such as `2026-05-13`.
    pub updated: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    pub words: String,
    /// One of the first words in [`KINDS`].
    pub kind: Option<&'static str>,
    pub tag: String,
}

impl Query {
    pub fn is_empty(&self) -> bool {
        self.words.trim().is_empty() && self.kind.is_none() && self.tag.trim().is_empty()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Found {
    pub entries: Vec<Entry>,
    /// Something the reader should know about the list.
    pub note: Option<String>,
}

/// How far a download has got. Shared with the thread that is doing it.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    /// 0 if WorkflowHub did not say how large the crate is.
    pub total: AtomicU64,
    pub cancel: AtomicBool,
}

/// A crate that was downloaded before.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    pub id: u32,
    pub version: u32,
    pub title: String,
    pub path: PathBuf,
}

pub struct Client {
    agent: Agent,
    home: String,
    /// How many workflows there are with no filter, once that is known.
    everything: Mutex<Option<usize>>,
}

impl Client {
    pub fn new(home: &str) -> Client {
        // `ring` needs only Apple's command line tools to build, for either kind of Mac. This fails
        // only if it has been done before, which is fine.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let agent = Agent::config_builder()
            .user_agent(concat!("crate-explorer/", env!("CARGO_PKG_VERSION")))
            .https_only(home.starts_with("https:"))
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_recv_body(Some(Duration::from_secs(60 * 60)))
            .build()
            .into();
        Client { agent, home: home.trim_end_matches('/').into(), everything: Mutex::new(None) }
    }

    pub fn page(&self, id: u32) -> String {
        format!("{}/workflows/{id}", self.home)
    }

    fn get(&self, url: &str, accept: &str) -> Result<Response<ureq::Body>, String> {
        let answer = self.agent.get(url).header("Accept", accept).call().map_err(|e| {
            format!("Could not reach WorkflowHub. Check your internet connection. ({e})")
        })?;
        match answer.status().as_u16() {
            200..=299 => Ok(answer),
            401 | 403 => Err("WorkflowHub does not let everyone see this.".into()),
            404 => Err("WorkflowHub has no public workflow at this address.".into()),
            429 => Err("WorkflowHub is asking for fewer requests. Try again in a minute.".into()),
            code @ 500..=599 => Err(format!(
                "WorkflowHub is not available at the moment (error {code}). Try again later."
            )),
            code => Err(format!("WorkflowHub gave an answer that was not expected ({code}).")),
        }
    }

    fn json(&self, url: &str) -> Result<Value, String> {
        let mut answer = self.get(url, "application/json")?;
        let text = answer
            .body_mut()
            .with_config()
            .limit(MAX_JSON)
            .read_to_string()
            .map_err(|e| format!("The answer from WorkflowHub was cut short. ({e})"))?;
        serde_json::from_str(&text)
            .map_err(|_| "WorkflowHub's answer was not in the form that was expected.".into())
    }

    /// Lists the workflows that match, or all of them if the query is empty.
    pub fn search(&self, query: &Query) -> Result<Found, String> {
        let mut entries = Vec::new();
        let mut next = Some(format!("{}{}", self.home, list_path(query)));
        let mut pages = 0;
        while let Some(url) = next.take() {
            let page = self.json(&url)?;
            entries.extend(read_list(&page)?);
            pages += 1;
            if pages < MAX_PAGES {
                next = page["links"]["next"].as_str().and_then(|n| self.on_site(n));
                // A page that names itself as the next one would never end.
                next = next.filter(|n| *n != url);
            }
        }
        let mut everything = self.everything.lock().unwrap_or_else(|e| e.into_inner());
        if query.is_empty() {
            *everything = Some(entries.len());
            return Ok(Found { entries, note: None });
        }
        // If WorkflowHub did not understand a filter it may leave it out and return everything.
        // Showing that as the result would be wrong.
        if everything.is_some_and(|n| n > 0 && entries.len() >= n) {
            let words = query.words.to_lowercase();
            let words: Vec<&str> = words.split_whitespace().collect();
            entries.retain(|e| {
                let title = e.title.to_lowercase();
                words.iter().all(|w| title.contains(w))
            });
            let mut note = String::from("WorkflowHub did not narrow its list.");
            if !words.is_empty() {
                note += " These are the matches in titles only.";
            }
            if query.kind.is_some() || !query.tag.trim().is_empty() {
                note += " The type and tag were not used.";
            }
            return Ok(Found { entries, note: Some(note) });
        }
        Ok(Found { entries, note: None })
    }

    /// A full address on WorkflowHub, or `None` if it leads somewhere else.
    fn on_site(&self, link: &str) -> Option<String> {
        if link.starts_with('/') && !link.starts_with("//") {
            return Some(format!("{}{link}", self.home));
        }
        link.strip_prefix(&self.home)?.starts_with('/').then(|| link.to_string())
    }

    pub fn workflow(&self, id: u32) -> Result<Workflow, String> {
        let answer = self.json(&format!("{}/workflows/{id}.json", self.home))?;
        read_workflow(id, &answer)
            .ok_or("WorkflowHub's answer was not in the form that was expected.".into())
    }

    /// Downloads a crate into `folder`. Returns `None` if it was cancelled.
    pub fn download(
        &self,
        id: u32,
        version: u32,
        title: &str,
        folder: &Path,
        progress: &Progress,
    ) -> Result<Option<PathBuf>, String> {
        static PART: AtomicU32 = AtomicU32::new(0);
        let url = format!("{}/workflows/{id}/ro_crate?version={version}", self.home);
        let answer = self.get(&url, "application/zip, */*;q=0.5")?;
        let too_large = || {
            let most = MAX_DOWNLOAD / 1024 / 1024;
            format!("This crate is larger than {most} MB, so it was not downloaded.")
        };
        if let Some(total) = answer.body().content_length() {
            if total > MAX_DOWNLOAD {
                return Err(too_large());
            }
            progress.total.store(total, Ordering::Relaxed);
        }
        let on_disk = |e: std::io::Error| format!("Could not save the crate: {e}");
        fs::create_dir_all(folder).map_err(on_disk)?;
        let part = Part(folder.join(format!(
            "download-{}-{}.part",
            std::process::id(),
            PART.fetch_add(1, Ordering::Relaxed)
        )));
        let mut file = File::create(&part.0).map_err(on_disk)?;
        let mut body = answer.into_body().into_reader();
        let mut buffer = vec![0; 64 * 1024];
        let mut done = 0;
        loop {
            if progress.cancel.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let n = body
                .read(&mut buffer)
                .map_err(|e| format!("The download stopped before the end. ({e})"))?;
            if n == 0 {
                break;
            }
            done += n as u64;
            if done > MAX_DOWNLOAD {
                return Err(too_large());
            }
            file.write_all(&buffer[..n]).map_err(on_disk)?;
            progress.done.store(done, Ordering::Relaxed);
        }
        file.sync_all().map_err(on_disk)?;
        drop(file);
        // `Source::open` also reads metadata files that are not in a ZIP, but this has to be one.
        let mut start = [0; 4];
        let read = File::open(&part.0).and_then(|mut f| f.read_exact(&mut start));
        if read.is_err() || &start != b"PK\x03\x04" {
            return Err("WorkflowHub did not send a ZIP file for this workflow.".into());
        }
        // Only keep it if it can be opened.
        if let Err(e) = Source::open(&part.0) {
            let what = e.replace(&part.0.display().to_string(), "The download");
            return Err(format!("WorkflowHub did not send an RO-Crate for this workflow. {what}"));
        }
        if progress.cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let path = folder.join(file_name(id, version));
        fs::rename(&part.0, &path).map_err(on_disk)?;
        // The title is only for the list of saved crates, which can do without it.
        let _ = fs::write(path.with_extension("title"), title);
        Ok(Some(path))
    }
}

/// An unfinished download. The file is removed when this goes, unless it has been renamed.
struct Part(PathBuf);

impl Drop for Part {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn file_name(id: u32, version: u32) -> String {
    format!("workflow-{id}-v{version}{ENDING}")
}

/// The crates in `folder`, the newest workflow first.
pub fn saved(folder: &Path) -> Vec<Saved> {
    let Ok(files) = fs::read_dir(folder) else { return Vec::new() };
    let mut out: Vec<Saved> = files
        .flatten()
        .filter_map(|f| {
            let name = f.file_name().into_string().ok()?;
            let numbers = name.strip_prefix("workflow-")?.strip_suffix(ENDING)?;
            let (id, version) = numbers.split_once("-v")?;
            let (id, version) = (id.parse().ok()?, version.parse().ok()?);
            let title = fs::read_to_string(f.path().with_extension("title")).ok();
            let title = title.filter(|t| !t.trim().is_empty());
            let title = title.unwrap_or_else(|| format!("Workflow {id}"));
            Some(Saved { id, version, title, path: f.path() })
        })
        .collect();
    out.sort_by_key(|s| std::cmp::Reverse((s.id, s.version)));
    out
}

/// Where downloaded crates are kept.
pub fn folder() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let data = if cfg!(target_os = "macos") {
        var("HOME")?.join("Library/Application Support")
    } else if cfg!(windows) {
        var("APPDATA")?
    } else {
        var("XDG_DATA_HOME").or_else(|| Some(var("HOME")?.join(".local/share")))?
    };
    Some(data.join("Crate Explorer").join("WorkflowHub"))
}

/// The address of a list of workflows, without the site.
fn list_path(query: &Query) -> String {
    let filters = [
        ("query", query.words.trim()),
        ("workflow_type", query.kind.unwrap_or("")),
        ("tag", query.tag.trim()),
    ];
    let filters: Vec<String> = filters
        .iter()
        .filter(|(_, value)| !value.is_empty())
        .map(|(name, value)| {
            format!("filter%5B{name}%5D={}", utf8_percent_encode(value, NON_ALPHANUMERIC))
        })
        .collect();
    let mark = if filters.is_empty() { "" } else { "?" };
    format!("/workflows.json{mark}{}", filters.join("&"))
}

/// Finds the workflow, and the version if there is one, in a WorkflowHub link or DOI.
pub fn address(text: &str) -> Option<(u32, Option<u32>)> {
    let text = text.trim();
    let lower = text.to_lowercase();
    if let Some((before, rest)) = lower.split_once("10.48546/workflowhub.workflow.") {
        let known = ["", "doi:", "https://doi.org/", "http://doi.org/", "https://dx.doi.org/"];
        if !known.contains(&before) {
            return None;
        }
        let mut numbers = rest.trim_end_matches('/').split('.');
        let id = numbers.next()?.parse().ok()?;
        return Some((id, numbers.next().and_then(|v| v.parse().ok())));
    }
    let rest = lower.strip_prefix("https://").or(lower.strip_prefix("http://")).unwrap_or(&lower);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let rest = rest.strip_prefix("workflowhub.eu/").or(rest.strip_prefix("workflowhub.org/"))?;
    let rest = rest.strip_prefix("workflows/")?;
    let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    let (id, rest) = rest.split_at(digits);
    let version = rest.split_once("version=").and_then(|(_, v)| {
        let end = v.find(|c: char| !c.is_ascii_digit()).unwrap_or(v.len());
        v[..end].parse().ok()
    });
    Some((id.parse().ok()?, version))
}

/// Numbers may be written as text.
fn number(v: &Value) -> Option<u32> {
    match v {
        Value::String(s) => s.parse().ok(),
        v => u32::try_from(v.as_u64()?).ok(),
    }
}

fn read_list(answer: &Value) -> Result<Vec<Entry>, String> {
    let data = answer["data"]
        .as_array()
        .ok_or("WorkflowHub's answer was not in the form that was expected.")?;
    Ok(data
        .iter()
        .filter(|d| d["type"].as_str().is_none_or(|t| t == "workflows"))
        .filter_map(|d| {
            let id = number(&d["id"])?;
            let title = one_line(d["attributes"]["title"].as_str().unwrap_or(""));
            Some(Entry {
                id,
                title: if title.is_empty() { format!("Workflow {id}") } else { title },
            })
        })
        .collect())
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn read_workflow(id: u32, answer: &Value) -> Option<Workflow> {
    let a = &answer["data"]["attributes"];
    a.as_object()?;
    let text = |v: &Value| v.as_str().map(one_line).filter(|s| !s.is_empty());
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let mut versions: Vec<u32> =
        list(&a["versions"]).iter().filter_map(|v| number(&v["version"])).collect();
    let latest = number(&a["latest_version"]).or(versions.iter().max().copied()).unwrap_or(1);
    versions.push(latest);
    versions.sort_unstable();
    versions.dedup();
    let mut creators: Vec<String> = list(&a["creators"])
        .iter()
        .filter_map(|c| {
            let name = ["given_name", "family_name"].iter().filter_map(|k| text(&c[*k]));
            text(&Value::String(name.collect::<Vec<_>>().join(" ")))
        })
        .collect();
    creators.extend(text(&a["other_creators"]));
    Some(Workflow {
        id,
        title: text(&a["title"]).unwrap_or_else(|| format!("Workflow {id}")),
        description: a["description"].as_str().unwrap_or("").trim().to_string(),
        kind: text(&a["workflow_class"]["title"]),
        licence: text(&a["license"]),
        tags: list(&a["tags"]).iter().filter_map(text).collect(),
        creators: creators.join(", "),
        versions,
        latest,
        updated: text(&a["updated_at"]).map(|d| d.chars().take(10).collect()),
    })
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
        sync::Arc,
    };

    use super::*;

    type Reply = (u16, Vec<u8>);

    /// A small web server that stands in for WorkflowHub. It keeps the paths it was asked for.
    fn stand_in(answer: fn(&str) -> Reply) -> (Client, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let home = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let first = lines.next().unwrap().unwrap();
                while lines.next().is_some_and(|l| !l.unwrap().is_empty()) {}
                let path = first.split(' ').nth(1).unwrap().to_string();
                let (code, body) = answer(&path);
                log.lock().unwrap().push(path);
                let head = format!(
                    "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        (Client::new(&home), asked)
    }

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("crate-hub-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        folder
    }

    fn list(entries: &[(u32, &str)]) -> Vec<u8> {
        let data: Vec<String> = entries
            .iter()
            .map(|(id, title)| {
                format!(
                    r#"{{"id":"{id}","type":"workflows","attributes":{{"title":"{title}"}},"links":{{"self":"/workflows/{id}"}}}}"#
                )
            })
            .collect();
        format!(r#"{{"data":[{}]}}"#, data.join(",")).into_bytes()
    }

    fn words(words: &str) -> Query {
        Query { words: words.into(), ..Query::default() }
    }

    #[test]
    fn links_and_dois() {
        assert_eq!(address("https://workflowhub.eu/workflows/419?version=2"), Some((419, Some(2))));
        assert_eq!(address(" workflowhub.org/workflows/419 "), Some((419, None)));
        assert_eq!(
            address("https://workflowhub.eu/workflows/419/ro_crate?version=1"),
            Some((419, Some(1)))
        );
        assert_eq!(
            address("https://doi.org/10.48546/WORKFLOWHUB.WORKFLOW.419.3"),
            Some((419, Some(3)))
        );
        assert_eq!(address("covid 19"), None);
        assert_eq!(address("https://example.org/workflowhub.eu/workflows/4"), None);
        assert_eq!(address("https://workflowhub.eu/workflows/"), None);
        assert_eq!(address("https://workflowhub.eu/data_files/24"), None);
    }

    #[test]
    fn a_search_asks_for_what_was_typed() {
        let (client, asked) = stand_in(|path| {
            let all = [(3, "Salmon"), (2, "RNA & reads"), (1, "Assembly")];
            (200, list(if path.contains('?') { &all[1..2] } else { &all }))
        });
        assert_eq!(client.search(&Query::default()).unwrap().entries.len(), 3);
        let query =
            Query { words: " RNA & reads ".into(), kind: Some("galaxy"), tag: "covid-19".into() };
        let found = client.search(&query).unwrap();
        assert_eq!(found.entries, [Entry { id: 2, title: "RNA & reads".into() }]);
        assert!(found.note.is_none());
        assert_eq!(
            asked.lock().unwrap()[1],
            "/workflows.json?filter%5Bquery%5D=RNA%20%26%20reads\
             &filter%5Bworkflow_type%5D=galaxy&filter%5Btag%5D=covid%2D19"
        );
    }

    #[test]
    fn a_list_that_was_not_narrowed_is_not_shown_as_the_result() {
        let (client, _) = stand_in(|_| (200, list(&[(2, "RNA reads"), (1, "Assembly")])));
        client.search(&Query::default()).unwrap();
        let found = client.search(&words("rna")).unwrap();
        assert_eq!(found.entries.len(), 1);
        assert!(found.note.unwrap().contains("titles only"));
    }

    #[test]
    fn every_page_is_read_but_only_from_the_same_site() {
        let (client, asked) = stand_in(|path| {
            let next = match path {
                "/workflows.json" => "/workflows.json?page=2",
                _ => "https://example.org/workflows.json?page=3",
            };
            let body = format!(
                r#"{{"data":[{{"id":"1","type":"workflows"}}],"links":{{"next":"{next}"}}}}"#
            );
            (200, body.into_bytes())
        });
        assert_eq!(client.search(&Query::default()).unwrap().entries.len(), 2);
        assert_eq!(asked.lock().unwrap().len(), 2);
    }

    #[test]
    fn details_are_read() {
        let (client, _) = stand_in(|_| {
            let body = r#"{"data":{"id":"2","type":"workflows","attributes":{
                "title":"Genomics - Read pre-processing","license":"MIT","description":"Reads.",
                "latest_version":2,"tags":["covid-19"],"versions":[{"version":2},{"version":1}],
                "updated_at":"2026-05-13T13:00:16.000Z","creators":[],"other_creators":"A, B",
                "workflow_class":{"title":"Galaxy","key":"galaxy","description":null}}}}"#;
            (200, body.as_bytes().to_vec())
        });
        let w = client.workflow(2).unwrap();
        assert_eq!((w.kind.as_deref(), w.licence.as_deref()), (Some("Galaxy"), Some("MIT")));
        assert_eq!((w.versions, w.latest), (vec![1, 2], 2));
        assert_eq!((w.creators.as_str(), w.tags), ("A, B", vec!["covid-19".to_string()]));
        assert_eq!(w.updated.as_deref(), Some("2026-05-13"));
    }

    #[test]
    fn being_offline_is_explained() {
        let (client, _) = stand_in(|_| (503, b"<html>Holiday</html>".to_vec()));
        assert!(client.search(&words("rna")).unwrap_err().contains("not available"));
        let nobody = Client::new("http://127.0.0.1:1");
        assert!(nobody.search(&words("rna")).unwrap_err().contains("Could not reach"));
        // The secure connection must be ready to use, even if there is no one to talk to.
        let nobody = Client::new("https://127.0.0.1:1");
        assert!(nobody.search(&words("rna")).unwrap_err().contains("Could not reach"));
    }

    #[test]
    fn a_crate_is_downloaded_and_kept() {
        let (client, asked) = stand_in(|_| (200, crate::SAMPLE.to_vec()));
        let folder = folder("kept");
        let progress = Progress::default();
        let path = client.download(419, 2, "Rock pools", &folder, &progress).unwrap().unwrap();
        assert_eq!(asked.lock().unwrap()[0], "/workflows/419/ro_crate?version=2");
        assert_eq!(progress.done.load(Ordering::Relaxed), crate::SAMPLE.len() as u64);
        assert_eq!(progress.total.load(Ordering::Relaxed), crate::SAMPLE.len() as u64);
        assert_eq!(fs::read(&path).unwrap(), crate::SAMPLE);
        let kept = saved(&folder);
        assert_eq!(kept, [Saved { id: 419, version: 2, title: "Rock pools".into(), path }]);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_bad_or_cancelled_download_leaves_nothing_behind() {
        let (client, _) = stand_in(|_| (200, b"<html>Sign in</html>".to_vec()));
        let folder = folder("bad");
        let progress = Progress::default();
        assert!(client.download(1, 1, "", &folder, &progress).is_err());
        progress.cancel.store(true, Ordering::Relaxed);
        assert_eq!(client.download(1, 1, "", &folder, &progress), Ok(None));
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        fs::remove_dir_all(folder).unwrap();
    }
}
