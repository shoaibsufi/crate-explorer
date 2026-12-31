//! The WorkflowHub pane: search for a workflow, read about it, and open its crate.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::Ordering,
        mpsc::{Receiver, Sender, channel},
    },
};

use bevy::prelude::Resource;
use bevy_egui::egui::{
    self, Color32, ComboBox, CornerRadius, FontFamily, FontId, Id, Key, Margin, ProgressBar, Rect,
    RichText, ScrollArea, Sense, Stroke, TextEdit, vec2,
};

use crate::{
    hud::{bytes, clip},
    input::reveal,
    model::hub::{self, Client, Found, KINDS, Progress, Query, Saved, Workflow, address},
    palette::{ACCENT, EDGE, PANEL, QUIET, RAISED, Rgb, TEXT, WARN},
    raw_view::drag_edge,
    state::Mind,
};

const ROW: f32 = 24.0;

enum News {
    /// The number says which search it answers.
    List(u32, Result<Found, String>),
    Details(u32, Result<Workflow, String>),
    Crate(u32, Result<Option<PathBuf>, String>),
}

struct Download {
    serial: u32,
    title: String,
    progress: Arc<Progress>,
}

/// What the WorkflowHub pane knows. It outlives the crate that is open.
#[derive(Resource)]
pub struct Hub {
    client: Arc<Client>,
    folder: Option<PathBuf>,
    send: Sender<News>,
    receive: Mutex<Receiver<News>>,
    /// Counts searches and downloads, so that late answers to old ones can be ignored.
    serial: u32,
    started: bool,
    query: Query,
    /// The search that `list` answers.
    asked: Query,
    /// Set while waiting for a list.
    searching: Option<u32>,
    list: Option<Result<Found, String>>,
    /// Shows the crates that were downloaded before instead of the search.
    show_saved: bool,
    saved: Vec<Saved>,
    chosen: Option<u32>,
    /// The version to open, if it is not the latest.
    version: Option<u32>,
    /// `None` while waiting for the answer.
    details: HashMap<u32, Option<Result<Workflow, String>>>,
    download: Option<Download>,
    problem: Option<String>,
}

impl Default for Hub {
    fn default() -> Self {
        // Another address can be given for testing, or for a WorkflowHub of your own.
        let home = std::env::var("CRATE_EXPLORER_HUB").unwrap_or_else(|_| hub::HOME.into());
        let (send, receive) = channel();
        let folder = hub::folder();
        Hub {
            client: Arc::new(Client::new(&home)),
            saved: folder.as_deref().map(hub::saved).unwrap_or_default(),
            folder,
            send,
            receive: Mutex::new(receive),
            serial: 0,
            started: false,
            query: Query::default(),
            asked: Query::default(),
            searching: None,
            list: None,
            show_saved: false,
            chosen: None,
            version: None,
            details: HashMap::new(),
            download: None,
            problem: None,
        }
    }
}

impl Hub {
    /// Runs something slow away from the main thread and keeps its answer for later.
    fn ask(&self, work: impl FnOnce(&Client) -> News + Send + 'static) {
        let (client, send) = (self.client.clone(), self.send.clone());
        std::thread::spawn(move || {
            // Sending only fails if the app is closing.
            let _ = send.send(work(&client));
        });
    }

    fn next(&mut self) -> u32 {
        self.serial += 1;
        self.serial
    }

    fn search(&mut self) {
        self.show_saved = false;
        self.problem = None;
        if let Some((id, version)) = address(&self.query.words) {
            self.choose(id, version);
            return;
        }
        let serial = self.next();
        self.searching = Some(serial);
        self.asked = self.query.clone();
        let query = self.query.clone();
        self.ask(move |c| News::List(serial, c.search(&query)));
    }

    fn choose(&mut self, id: u32, version: Option<u32>) {
        self.chosen = Some(id);
        self.version = version;
        self.problem = None;
        // Ask again if it did not work last time.
        if !matches!(self.details.get(&id), None | Some(Some(Err(_)))) {
            return;
        }
        self.details.insert(id, None);
        self.ask(move |c| News::Details(id, c.workflow(id)));
    }

    fn fetch(&mut self, id: u32, version: u32, title: String) {
        let Some(folder) = self.folder.clone() else {
            self.problem = Some("There is no folder to save crates in.".into());
            return;
        };
        self.problem = None;
        let serial = self.next();
        let progress = Arc::new(Progress::default());
        self.download = Some(Download { serial, title: title.clone(), progress: progress.clone() });
        self.ask(move |c| News::Crate(serial, c.download(id, version, &title, &folder, &progress)));
    }

    /// Takes in the answers that have come. Returns a crate that is ready to open.
    pub fn listen(&mut self) -> Option<PathBuf> {
        let news: Vec<News> =
            self.receive.get_mut().map(|r| r.try_iter().collect()).unwrap_or_default();
        let mut ready = None;
        for n in news {
            match n {
                News::List(serial, list) if self.searching == Some(serial) => {
                    self.searching = None;
                    self.list = Some(list);
                }
                News::Details(id, answer) => {
                    self.details.insert(id, Some(answer));
                }
                News::Crate(serial, answer)
                    if self.download.as_ref().is_some_and(|d| d.serial == serial) =>
                {
                    self.download = None;
                    self.saved = self.folder.as_deref().map(hub::saved).unwrap_or_default();
                    match answer {
                        Ok(path) => ready = path,
                        Err(e) => self.problem = Some(e),
                    }
                }
                News::List(..) | News::Crate(..) => {}
            }
        }
        ready
    }

    /// Draws the pane. Returns a crate to open.
    pub fn show(&mut self, ctx: &egui::Context, mind: &mut Mind, window: Rect) -> Option<PathBuf> {
        if !self.started {
            // The whole list first, so that there is something to look through.
            self.started = true;
            self.search();
        }
        let mut open = None;
        let width = mind.left_width;
        egui::Area::new(Id::new("hub")).fixed_pos(window.min).show(ctx, |ui| {
            egui::Frame::new()
                .fill(PANEL.ui())
                .stroke(Stroke::new(1.0, EDGE.ui()))
                .inner_margin(Margin { left: 12, right: 12, top: 12, bottom: 8 })
                .show(ui, |ui| {
                    ui.set_width(width - 24.0);
                    ui.set_height(window.height() - 20.0);
                    self.top(ui, mind);
                    let chosen = self.chosen.filter(|_| !self.show_saved);
                    let about = if chosen.is_some() { ui.available_height() * 0.5 } else { 0.0 };
                    let foot =
                        if self.download.is_some() || self.problem.is_some() { 64.0 } else { 0.0 };
                    let tall = (ui.available_height() - about - foot).max(60.0);
                    ui.allocate_ui(vec2(ui.available_width(), tall), |ui| {
                        ui.set_min_height(tall);
                        if self.show_saved {
                            self.kept(ui, &mut open);
                        } else {
                            self.results(ui);
                        }
                    });
                    self.state(ui);
                    if let Some(id) = chosen {
                        ui.separator();
                        self.about(ui, id, &mut open);
                    }
                });
            drag_edge(ui, "hub-edge", window, width, mind);
        });
        open
    }

    fn top(&mut self, ui: &mut egui::Ui, mind: &mut Mind) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("WorkflowHub").size(17.0).family(bold()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Close").on_hover_text("Close this pane (W)").clicked() {
                    mind.hub = false;
                }
                let word = if self.show_saved {
                    "Back to search".to_string()
                } else {
                    format!("Downloaded ({})", self.saved.len())
                };
                if ui.button(word).clicked() {
                    self.show_saved = !self.show_saved;
                }
            });
        });
        if self.show_saved {
            return;
        }
        ui.add_space(4.0);
        let mut go = false;
        ui.horizontal(|ui| {
            let button = 64.0;
            let text = ui.add(
                TextEdit::singleline(&mut self.query.words)
                    .id(Id::new("hub-words"))
                    .hint_text(
                        RichText::new("Words, or a WorkflowHub link or DOI").color(QUIET.ui()),
                    )
                    .font(FontId::proportional(15.0))
                    .margin(Margin::symmetric(6, 4))
                    .desired_width(ui.available_width() - button - 20.0),
            );
            if std::mem::take(&mut mind.focus_hub) {
                text.request_focus();
            }
            go |= text.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            go |= ui.add(egui::Button::new("Search").min_size(vec2(button, 0.0))).clicked();
        });
        ui.horizontal(|ui| {
            let name = |k: Option<&str>| {
                KINDS.iter().find(|(key, _)| Some(*key) == k).map_or("Any type", |(_, name)| name)
            };
            let before = self.query.kind;
            ComboBox::from_id_salt("hub-kind")
                .selected_text(clip(name(self.query.kind), 16))
                .width(132.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.query.kind, None, "Any type");
                    for (key, name) in KINDS {
                        ui.selectable_value(&mut self.query.kind, Some(key), name);
                    }
                });
            go |= before != self.query.kind;
            let tag = ui.add(
                TextEdit::singleline(&mut self.query.tag)
                    .id(Id::new("hub-tag"))
                    .hint_text(RichText::new("Tag").color(QUIET.ui()))
                    .margin(Margin::symmetric(6, 3))
                    .desired_width((ui.available_width() - 74.0).max(40.0)),
            );
            go |= tag.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if !self.query.is_empty() && ui.button("Clear").clicked() {
                self.query = Query::default();
                go = true;
            }
        });
        if go {
            self.search();
        }
        ui.add_space(4.0);
    }

    fn results(&mut self, ui: &mut egui::Ui) {
        if self.searching.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                quiet(ui, "Asking WorkflowHub…");
            });
            return;
        }
        let mut choose = None;
        let mut again = false;
        match &self.list {
            None => {}
            Some(Err(problem)) => {
                say(ui, problem, WARN);
                again = ui.button("Try again").clicked();
                if !self.saved.is_empty() {
                    quiet(ui, "Crates that you downloaded before can still be opened.");
                }
            }
            Some(Ok(found)) => {
                let n = found.entries.len();
                quiet(
                    ui,
                    &match (n, self.asked.is_empty()) {
                        (0, _) => "No public workflow matches.".to_string(),
                        (1, false) => "1 workflow matches".into(),
                        (n, false) => format!("{n} workflows match"),
                        (n, true) => format!("{n} public workflows"),
                    },
                );
                if let Some(note) = &found.note {
                    say(ui, note, WARN);
                }
                let letters = (ui.available_width() / 7.2) as usize;
                ui.spacing_mut().item_spacing.y = 0.0;
                ScrollArea::vertical()
                    .id_salt(("hub-list", self.serial))
                    .auto_shrink([false, false])
                    .show_rows(ui, ROW, n, |ui, rows| {
                        for e in &found.entries[rows] {
                            let title = clip(&e.title, letters.max(12));
                            if line(ui, &title, &e.title, self.chosen == Some(e.id)) {
                                choose = Some(e.id);
                            }
                        }
                    });
            }
        }
        if again {
            self.search();
        }
        if let Some(id) = choose {
            self.choose(id, None);
        }
    }

    /// The crates that were downloaded before.
    fn kept(&mut self, ui: &mut egui::Ui, open: &mut Option<PathBuf>) {
        if self.saved.is_empty() {
            quiet(
                ui,
                "Crates that you open from WorkflowHub are kept here, so that you can open \
                       them again without the internet.",
            );
            return;
        }
        ui.horizontal(|ui| {
            quiet(ui, "Click one to open it.");
            let word = if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in folder" };
            if ui.button(word).on_hover_text("To delete any you do not need").clicked() {
                reveal(&self.saved[0].path);
            }
        });
        let letters = (ui.available_width() / 7.2) as usize;
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical().id_salt("hub-kept").auto_shrink([false, false]).show_rows(
            ui,
            ROW,
            self.saved.len(),
            |ui, rows| {
                for s in &self.saved[rows] {
                    let version = format!(" (version {})", s.version);
                    let most = letters.saturating_sub(version.len()).max(12);
                    if line(ui, &(clip(&s.title, most) + &version), &s.title, false) {
                        *open = Some(s.path.clone());
                    }
                }
            },
        );
    }

    /// A download that is running, or what went wrong with the last one.
    fn state(&mut self, ui: &mut egui::Ui) {
        if let Some(d) = &self.download {
            let done = d.progress.done.load(Ordering::Relaxed);
            let total = d.progress.total.load(Ordering::Relaxed);
            quiet(ui, &format!("Downloading {}", clip(&d.title, 44)));
            let mut stop = false;
            ui.horizontal(|ui| {
                stop = ui.button("Cancel").clicked();
                if total > 0 {
                    let text = format!("{} of {}", bytes(done), bytes(total));
                    let part = done as f32 / total as f32;
                    ui.add(ProgressBar::new(part).text(text).fill(EDGE.ui()));
                } else {
                    ui.spinner();
                    ui.label(bytes(done));
                }
            });
            if stop {
                d.progress.cancel.store(true, Ordering::Relaxed);
                self.download = None;
            }
        } else if let Some(problem) = &self.problem {
            ScrollArea::vertical().id_salt("hub-problem").max_height(56.0).show(ui, |ui| {
                say(ui, problem, WARN);
            });
        }
    }

    /// The workflow that is chosen.
    fn about(&mut self, ui: &mut egui::Ui, id: u32, open: &mut Option<PathBuf>) {
        let w = match self.details.get(&id) {
            Some(Some(Ok(w))) => w.clone(),
            Some(Some(Err(problem))) => {
                say(ui, problem, WARN);
                if ui.button("Try again").clicked() {
                    self.choose(id, self.version);
                }
                return;
            }
            _ => {
                ui.spinner();
                return;
            }
        };
        ui.label(RichText::new(clip(&w.title, 160)).size(16.0).family(bold()));
        let mut version = self.version.filter(|v| w.versions.contains(v)).unwrap_or(w.latest);
        if self.version.is_some_and(|v| v != version) {
            quiet(ui, "That version is not listed, so this is the latest one.");
        }
        ui.horizontal_wrapped(|ui| {
            let kept = self.saved.iter().find(|s| s.id == id && s.version == version);
            let tip = match kept {
                Some(_) => "It is already on this computer",
                None => "Download the crate and fly into it",
            };
            let button = egui::Button::new(RichText::new("Open crate").color(ACCENT.ui()));
            let button = ui.add_enabled(self.download.is_none(), button).on_hover_text(tip);
            let kept = kept.map(|s| s.path.clone());
            if button.clicked() {
                match kept {
                    Some(path) => *open = Some(path),
                    None => self.fetch(id, version, w.title.clone()),
                }
            }
            if w.versions.len() > 1 {
                ComboBox::from_id_salt("hub-version")
                    .selected_text(format!("Version {version}"))
                    .width(96.0)
                    .show_ui(ui, |ui| {
                        for v in w.versions.iter().rev() {
                            ui.selectable_value(&mut version, *v, format!("Version {v}"));
                        }
                    });
                self.version = Some(version).filter(|v| *v != w.latest);
            }
            let page = self.client.page(id);
            if ui.button("Open in browser").on_hover_text(&page).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(page));
            }
        });
        let mut tag = None;
        ScrollArea::vertical().id_salt(("hub-about", id)).auto_shrink([false, false]).show(
            ui,
            |ui| {
                let facts = [
                    ("Type", w.kind.as_deref()),
                    ("Licence", w.licence.as_deref()),
                    ("Updated", w.updated.as_deref()),
                    ("Creators", Some(w.creators.as_str()).filter(|c| !c.is_empty())),
                ];
                for (name, value) in facts {
                    let Some(value) = value else { continue };
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(RichText::new(name).size(13.0).color(QUIET.ui()));
                        ui.label(RichText::new(clip(value, 300)).size(13.0));
                    });
                }
                if !w.tags.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                        ui.label(RichText::new("Tags").size(13.0).color(QUIET.ui()));
                        for t in &w.tags {
                            let button = ui.small_button(clip(t, 40));
                            if button.on_hover_text("Find others with this tag").clicked() {
                                tag = Some(t.clone());
                            }
                        }
                    });
                }
                ui.add_space(4.0);
                if w.description.is_empty() {
                    quiet(ui, "It has no description.");
                }
                ui.label(clip(&w.description, 4000));
            },
        );
        if let Some(tag) = tag {
            self.query = Query { tag, ..Query::default() };
            self.search();
        }
    }
}

fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}

fn quiet(ui: &mut egui::Ui, text: &str) {
    say(ui, text, QUIET);
}

fn say(ui: &mut egui::Ui, text: &str, colour: Rgb) {
    ui.add(egui::Label::new(RichText::new(text).size(13.0).color(colour.ui())).wrap());
}

/// One row of a list. True if it was clicked.
fn line(ui: &mut egui::Ui, text: &str, whole: &str, on: bool) -> bool {
    let (rect, row) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    let fill = if on || row.hovered() { RAISED.ui() } else { Color32::TRANSPARENT };
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.rect_filled(rect, CornerRadius::same(3), fill);
    let colour = if on { ACCENT } else { TEXT };
    painter.text(
        rect.left_center() + vec2(5.0, 0.0),
        egui::Align2::LEFT_CENTER,
        text,
        FontId::proportional(14.0),
        colour.ui(),
    );
    let row = if text == whole { row } else { row.on_hover_text(whole) };
    row.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}
