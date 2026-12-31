//! What is open, what is selected, and where everything is on the screen in this frame.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
};

use bevy::{math::DVec3, prelude::*};

use crate::{
    camera::Eye,
    layout::{Layout, Placed},
    model::{
        Role, ThingId, Universe,
        search::{Hit, Index},
    },
    sky::SkyMap,
};

/// How many crates have been opened.
static OPENED: AtomicU32 = AtomicU32::new(1);

/// How many search results can be gathered in front of the camera.
pub const GATHER: usize = 60;

/// The crate that is open, and everything worked out from it.
#[derive(Resource)]
pub struct Space {
    pub u: Universe,
    pub layout: Layout,
    pub index: Index,
    pub placed: Vec<Placed>,
    /// Seconds of movement so far. Stands still while movement is paused.
    pub clock: f64,
    pub focus: ThingId,
    pub eye: Eye,
    pub sky: SkyMap,
    /// Set until the 3D objects for this crate have been made.
    pub fresh: bool,
    /// Different each time a crate is opened, even if it is the same one again.
    pub serial: u32,
}

impl Space {
    pub fn new(u: Universe) -> Space {
        let layout = Layout::new(&u);
        let index = Index::new(&u);
        let focus = u.root();
        let mut placed = Vec::new();
        layout.place(&u, 0.0, &mut placed);
        let width = layout.spots[focus].extent * 1.04;
        let mut eye = Eye::new(width * 2.4);
        eye.want_yaw = eye.yaw + 0.35;
        eye.fly(DVec3::ZERO, width, false);
        let sky = SkyMap::new(u.things.len());
        Space {
            u,
            layout,
            index,
            placed,
            clock: 0.0,
            focus,
            eye,
            sky,
            fresh: true,
            serial: OPENED.fetch_add(1, Ordering::Relaxed),
        }
    }

    /// The crate that we are inside.
    pub fn here(&self) -> usize {
        self.u.crate_of(self.focus)
    }

    /// The width of view that shows a thing well.
    pub fn good_width(&self, t: ThingId) -> f64 {
        let (spot, placed) = (&self.layout.spots[t], &self.placed[t]);
        match self.u.things[t].role {
            Role::File { .. } => {
                // Close enough to see the file, far enough to see its neighbours.
                let parent = self.u.things[t].parent.map_or(placed.scale, |p| self.placed[p].scale);
                (placed.scale * 7.0).max(parent * 0.9)
            }
            Role::ClosedCrate => placed.scale * spot.body * 4.0,
            _ => placed.scale * (spot.extent * 1.04).max(spot.body * 1.8),
        }
    }

    pub fn look_point(&self) -> DVec3 {
        self.placed[self.focus].pos + self.eye.offset
    }

    /// Moves the focus without moving the view, so that scrolling can carry on smoothly.
    pub fn refocus(&mut self, t: ThingId) {
        let point = self.look_point();
        self.focus = t;
        self.eye.offset = point - self.placed[t].pos;
    }

    /// Looks at a thing from the same angle as before, with no flight.
    pub fn stay_at(&mut self, t: ThingId, before: &Eye) {
        self.focus = t;
        self.eye = *before;
        self.eye.flight = None;
        self.eye.offset = DVec3::ZERO;
        self.eye.width = self.good_width(t);
        self.eye.want_width = self.eye.width;
    }

    pub fn fly_to(&mut self, t: ThingId, brisk: bool) {
        let t = if self.u.things[t].is_sky() { self.nearest_crate_with(t) } else { t };
        if t == self.focus && self.u.things[t].is_crate() && self.eye.flight.is_some() {
            return;
        }
        let offset = self.look_point() - self.placed[t].pos;
        self.focus = t;
        self.eye.fly(offset, self.good_width(t), brisk);
    }

    /// Identifiers are not in one place, so go to a crate that uses this one. Stay put if the
    /// crate we are in already does.
    fn nearest_crate_with(&self, sky: ThingId) -> ThingId {
        if self.in_sky_here(sky) {
            return self.focus;
        }
        let crates = &self.u.things[sky].crates;
        crates.iter().map(|c| self.u.crates[*c].thing).next().unwrap_or(self.u.root())
    }

    /// True if an identifier is used by the crate we are in, or by one inside it.
    pub fn in_sky_here(&self, t: ThingId) -> bool {
        let here = self.here();
        self.u.things[t].crates.iter().any(|c| self.u.crate_within(*c, here))
    }
}

/// How a thing stands out from the rest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    #[default]
    Normal,
    Dim,
    Bright,
}

/// What the person is doing.
#[derive(Resource)]
pub struct Mind {
    pub selected: Option<ThingId>,
    pub hovered: Option<ThingId>,
    pub query: String,
    /// The query that `hits` belongs to.
    pub searched: String,
    pub hits: Vec<Hit>,
    /// Matches inside each container, however deep.
    pub hits_inside: HashMap<ThingId, usize>,
    /// The result that the arrow keys have reached.
    pub cursor: usize,
    pub gather: bool,
    /// Set while choosing the second end of a connection.
    pub connect_from: Option<ThingId>,
    pub path: Vec<ThingId>,
    /// Asks for the view to move so that all of `path` can be seen.
    pub show_path: bool,
    pub back: Vec<ThingId>,
    pub moving: bool,
    pub labels: bool,
    pub help: bool,
    /// Whether the panel with the details is open.
    pub panel: bool,
    pub show_results: bool,
    /// Puts the typing cursor in the search box in the next frame.
    pub focus_search: bool,
    pub message: Option<(String, f32)>,
    /// Width of the details on the right, or 0 if they are closed.
    pub panel_width: f32,
    /// Whether the developer view is open.
    pub raw: bool,
    /// Whether the WorkflowHub pane is open. It shares its place with the developer view, so
    /// only one of them is open at a time.
    pub hub: bool,
    /// Puts the typing cursor in the WorkflowHub search box in the next frame.
    pub focus_hub: bool,
    /// The width that was chosen for the panel on the left.
    pub raw_width: f32,
    /// Width of the panel on the left, or 0 if it is closed.
    pub left_width: f32,
    /// The thing named by whatever is under the pointer in a panel.
    pub pointed: Option<ThingId>,
    pub looks: Vec<Look>,
}

impl Default for Mind {
    fn default() -> Self {
        Mind {
            selected: None,
            hovered: None,
            query: String::new(),
            searched: String::new(),
            hits: Vec::new(),
            hits_inside: HashMap::new(),
            cursor: 0,
            gather: false,
            connect_from: None,
            path: Vec::new(),
            show_path: false,
            back: Vec::new(),
            moving: true,
            labels: true,
            help: false,
            panel: true,
            show_results: false,
            focus_search: false,
            message: None,
            panel_width: 0.0,
            raw: false,
            hub: false,
            focus_hub: false,
            raw_width: 440.0,
            left_width: 0.0,
            pointed: None,
            looks: Vec::new(),
        }
    }
}

impl Mind {
    pub fn say(&mut self, text: impl Into<String>) {
        self.message = Some((text.into(), 7.0));
    }

    pub fn show_raw(&mut self, on: bool) {
        self.raw = on;
        self.hub &= !on;
    }

    pub fn show_hub(&mut self, on: bool) {
        self.hub = on;
        self.focus_hub = on;
        self.raw &= !on;
    }

    /// Selects a thing, or finishes choosing a connection if one was started.
    pub fn select(&mut self, space: &Space, t: ThingId) {
        if let Some(from) = self.connect_from.take() {
            if from == t {
                return;
            }
            match space.u.connect(from, t) {
                Some(path) => {
                    self.path = path;
                    self.show_path = true;
                    // The search may have been used to pick the second end. It has done its job.
                    self.query.clear();
                    self.gather = false;
                    self.selected = Some(from);
                }
                None => self.say(format!(
                    "Nothing in this crate connects {} to {}.",
                    space.u.things[from].name, space.u.things[t].name
                )),
            }
            return;
        }
        if self.selected == Some(t) {
            return;
        }
        if let Some(was) = self.selected {
            self.back.push(was);
        }
        if !self.path.contains(&t) {
            self.path.clear();
        }
        self.selected = Some(t);
    }

    /// Steps back out: first whatever is being chosen, then the selection. Returns false if
    /// there was nothing to undo.
    pub fn escape(&mut self) -> bool {
        if self.help {
            self.help = false;
        } else if self.connect_from.take().is_some() {
        } else if !self.path.is_empty() {
            self.path.clear();
        } else if !self.query.is_empty() {
            self.query.clear();
            self.gather = false;
        } else if self.selected.take().is_some() {
            self.back.clear();
        } else {
            return false;
        }
        true
    }

    pub fn search(&mut self, space: &Space) {
        if self.query == self.searched {
            return;
        }
        self.searched = self.query.clone();
        self.hits = space.index.search(&space.u, &self.query);
        self.cursor = 0;
        self.hits_inside.clear();
        for hit in &self.hits {
            let mut at = space.u.things[hit.thing].parent;
            while let Some(p) = at {
                *self.hits_inside.entry(p).or_default() += 1;
                at = space.u.things[p].parent;
            }
        }
        if self.hits.is_empty() {
            self.gather = false;
        }
    }

    pub fn searching(&self) -> bool {
        !self.searched.trim().is_empty()
    }

    /// Works out what should stand out and what should fade.
    pub fn update_looks(&mut self, space: &Space) {
        let u = &space.u;
        self.looks.clear();
        if self.searching() {
            self.looks.resize(u.things.len(), Look::Dim);
            // Gathered matches are in front of everything, so what is behind can stay faded.
            if !self.gather {
                for t in self.hits_inside.keys() {
                    self.looks[*t] = Look::Normal;
                }
            }
            for h in &self.hits {
                self.looks[h.thing] = Look::Bright;
            }
        } else if !self.path.is_empty() {
            self.looks.resize(u.things.len(), Look::Dim);
            for t in &self.path {
                for up in u.trail(*t) {
                    self.looks[up] = Look::Normal;
                }
            }
            for t in &self.path {
                self.looks[*t] = Look::Bright;
            }
        } else if let Some(s) = self.selected {
            let sky = u.things[s].is_sky();
            self.looks.extend(
                u.things.iter().map(|t| if sky || t.is_sky() { Look::Dim } else { Look::Normal }),
            );
            for l in links(u, s) {
                self.looks[l.other] = Look::Bright;
                if sky {
                    for up in u.trail(l.other).into_iter().rev().skip(1) {
                        if self.looks[up] == Look::Dim {
                            self.looks[up] = Look::Normal;
                        }
                    }
                }
            }
            self.looks[s] = Look::Bright;
        } else {
            self.looks.resize(u.things.len(), Look::Normal);
        }
    }
}

pub struct Joined<'a> {
    pub prop: &'a str,
    pub other: ThingId,
    /// True if the property belongs to the first thing and points at the other.
    pub outward: bool,
}

/// Everything that a thing links to or is linked from, apart from what sits inside it.
pub fn links(u: &Universe, t: ThingId) -> impl Iterator<Item = Joined<'_>> {
    let thing = &u.things[t];
    let nesting = |p: &str| matches!(p, "hasPart" | "hasMember" | "isPartOf");
    let out = thing.out.iter().map(|l| Joined { prop: &l.prop, other: l.other, outward: true });
    let inc = thing.inc.iter().map(|l| Joined { prop: &l.prop, other: l.other, outward: false });
    out.chain(inc).filter(move |l| !nesting(l.prop) && l.other != t)
}

/// Where a thing is in this frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seen {
    pub pos: Vec3,
    pub radius: f32,
    /// Position on screen in points, or `None` if it is behind the camera or not shown.
    pub screen: Option<Vec2>,
    /// Radius on screen in points.
    pub px: f32,
    pub depth: f32,
    /// How far a search result has moved from its place towards the gathering, from 0 to 1.
    pub pull: f32,
    pub on: bool,
}

#[derive(Resource, Default)]
pub struct Frame {
    pub seen: Vec<Seen>,
    /// Bodies large enough on screen to hide something behind them.
    pub big: Vec<ThingId>,
    /// Screen units for each unit of the crate.
    pub k: f64,
    /// Space on screen that the panels leave free.
    pub free: Rect,
    /// Labels at the edge of the screen that stand for things out of view.
    pub edge: Vec<(Rect, ThingId)>,
}

/// Something to open: from the command line, a drop, or a file chooser.
#[derive(Message)]
pub enum Open {
    Path(PathBuf),
    Sample,
    /// Reads the crate that is open once more, after its files have been changed.
    Again,
}
