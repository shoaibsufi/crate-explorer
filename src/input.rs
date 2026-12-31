//! Mouse, trackpad and keyboard, and the opening of crates.

use std::{
    path::PathBuf,
    pin::Pin,
    sync::{
        Mutex,
        mpsc::{Receiver, Sender, channel},
    },
};

use bevy::{
    ecs::system::NonSendMarker,
    input::{
        gestures::PinchGesture,
        mouse::{MouseMotion, MouseScrollUnit, MouseWheel},
    },
    prelude::*,
    tasks::IoTaskPool,
    window::PrimaryWindow,
};
use bevy_egui::input::EguiWantsInput;

use crate::{
    model::{Role, ThingId, Universe},
    state::{Frame, Mind, Open, Space},
};

/// Moving the pointer further than this while the button is down is a drag, not a click.
const DRAG: f32 = 5.0;
const DOUBLE_CLICK: f32 = 0.45;

type Loaded = Result<Space, String>;

/// Crates are read away from the main thread, so that the window never freezes.
#[derive(Resource)]
pub struct Loading {
    send: Sender<Loaded>,
    receive: Mutex<Receiver<Loaded>>,
    chosen_send: Sender<PathBuf>,
    chosen: Mutex<Receiver<PathBuf>>,
    pub busy: Option<String>,
    /// What was opened last. The inner `None` is the sample crate.
    last: Option<Option<PathBuf>>,
    /// True while the same crate is being read again.
    again: bool,
    /// True while a file is being dragged over the window.
    pub drop_near: bool,
}

impl Default for Loading {
    fn default() -> Self {
        let (send, receive) = channel();
        let (chosen_send, chosen) = channel();
        Loading {
            send,
            receive: Mutex::new(receive),
            chosen_send,
            chosen: Mutex::new(chosen),
            busy: None,
            last: None,
            again: false,
            drop_near: false,
        }
    }
}

/// Asks for the system's file chooser.
#[derive(Message, Clone, Copy)]
pub enum Choose {
    Folder,
    File,
}

pub fn choose(mut asks: MessageReader<Choose>, loading: Res<Loading>, _main_thread: NonSendMarker) {
    for ask in asks.read() {
        let send = loading.chosen_send.clone();
        // On a Mac the chooser must be made on the main thread, but it can be waited for anywhere.
        type Picked = Pin<Box<dyn Future<Output = Option<rfd::FileHandle>> + Send>>;
        let dialog = rfd::AsyncFileDialog::new();
        let picked: Picked = match ask {
            Choose::Folder => Box::pin(dialog.set_title("Open an RO-Crate folder").pick_folder()),
            Choose::File => Box::pin(
                dialog
                    .set_title("Open an RO-Crate file")
                    .add_filter("RO-Crate", &["zip", "json", "jsonld"])
                    .pick_file(),
            ),
        };
        IoTaskPool::get()
            .spawn(async move {
                if let Some(file) = picked.await {
                    // Sending only fails if the app is closing.
                    let _ = send.send(file.path().to_path_buf());
                }
            })
            .detach();
    }
}

pub fn drops(
    mut events: MessageReader<FileDragAndDrop>,
    mut open: MessageWriter<Open>,
    mut loading: ResMut<Loading>,
) {
    for event in events.read() {
        match event {
            FileDragAndDrop::DroppedFile { path_buf, .. } => {
                open.write(Open::Path(path_buf.clone()));
                loading.drop_near = false;
            }
            FileDragAndDrop::HoveredFile { .. } => loading.drop_near = true,
            FileDragAndDrop::HoveredFileCanceled { .. } => loading.drop_near = false,
        }
    }
}

pub fn load(
    mut commands: Commands,
    mut asks: MessageReader<Open>,
    mut loading: ResMut<Loading>,
    mut mind: ResMut<Mind>,
    mut window: Single<&mut Window, With<PrimaryWindow>>,
    before: Option<Res<Space>>,
) {
    let chosen: Vec<PathBuf> =
        loading.chosen.get_mut().map(|r| r.try_iter().collect()).unwrap_or_default();
    let last = loading.last.clone();
    let asked = asks.read().filter_map(|a| match a {
        Open::Path(p) => Some((Some(p.clone()), false)),
        Open::Sample => Some((None, false)),
        Open::Again => last.clone().map(|p| (p, true)),
    });
    // If several are dropped at once, open the last one.
    if let Some((path, again)) = asked.chain(chosen.into_iter().map(|p| (Some(p), false))).last() {
        loading.last = Some(path.clone());
        loading.again = again;
        let name = path
            .as_ref()
            .map(|p| p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned())
            .unwrap_or("the sample crate".into());
        loading.busy = Some(name);
        info!("opening {}", loading.busy.as_deref().unwrap_or_default());
        let send = loading.send.clone();
        std::thread::spawn(move || {
            let universe = match &path {
                Some(p) => Universe::open(p),
                None => Universe::from_zip_bytes(crate::SAMPLE),
            };
            let _ = send.send(universe.map(Space::new));
        });
    }
    let done = loading.receive.get_mut().ok().and_then(|r| r.try_iter().last());
    match done {
        None => {}
        Some(Ok(mut space)) => {
            loading.busy = None;
            window.title = format!("{} – Crate Explorer", space.u.things[space.u.root()].name);
            let was = std::mem::take(&mut *mind);
            *mind = Mind {
                moving: was.moving,
                labels: was.labels,
                panel: was.panel,
                raw: was.raw,
                hub: was.hub,
                raw_width: was.raw_width,
                ..Mind::default()
            };
            if loading.again
                && let Some(before) = &before
            {
                // Stay in the same place, as far as it still exists.
                let find = |t: ThingId| space.u.find(&before.u.address(t));
                mind.selected = was.selected.and_then(find);
                if let Some(focus) = find(before.focus) {
                    space.stay_at(focus, &before.eye);
                }
                space.clock = before.clock;
            }
            if !space.u.notes.is_empty() {
                mind.say(space.u.notes.join(" "));
            }
            info!("showing {} things in {} crates", space.u.things.len(), space.u.crates.len());
            commands.insert_resource(space);
        }
        Some(Err(problem)) => {
            loading.busy = None;
            warn!("{problem}");
            mind.say(problem);
        }
    }
}

#[derive(Default)]
pub struct Press {
    down_at: Option<Vec2>,
    dragging: bool,
    last: Option<(ThingId, f32)>,
}

/// Finds the thing under a point on the screen.
pub fn pick(space: &Space, frame: &Frame, at: Vec2) -> Option<ThingId> {
    let mut best: Option<(f32, ThingId)> = None;
    for (t, s) in frame.seen.iter().enumerate() {
        let Some(p) = s.screen else { continue };
        // Small things get a bigger target than they look.
        let target = (s.px * if space.u.things[t].is_sky() { 0.5 } else { 1.0 }).max(6.0) + 3.0;
        let score = p.distance(at) / target;
        if score < 1.0 && best.is_none_or(|(b, _)| score < b) && !covered(frame, t) {
            best = Some((score, t));
        }
    }
    best.map(|(_, t)| t)
}

/// True if something bigger is in front.
pub fn covered(frame: &Frame, t: ThingId) -> bool {
    let s = &frame.seen[t];
    let Some(p) = s.screen else { return true };
    frame.big.iter().any(|&o| {
        let b = &frame.seen[o];
        o != t
            && b.px > s.px
            && b.depth < s.depth
            && b.screen.is_some_and(|q| q.distance(p) < b.px * 0.96)
    })
}

#[allow(clippy::too_many_arguments)]
pub fn pointer(
    time: Res<Time>,
    window: Single<&Window, With<PrimaryWindow>>,
    buttons: Res<ButtonInput<MouseButton>>,
    mut motion: MessageReader<MouseMotion>,
    mut wheel: MessageReader<MouseWheel>,
    mut pinch: MessageReader<PinchGesture>,
    wants: Res<EguiWantsInput>,
    space: Option<ResMut<Space>>,
    mut mind: ResMut<Mind>,
    frame: Res<Frame>,
    mut press: Local<Press>,
) {
    let moved: Vec2 = motion.read().map(|m| m.delta).sum();
    let mut zoom: f32 = wheel
        .read()
        .map(|w| match w.unit {
            MouseScrollUnit::Line => w.y * 0.17,
            MouseScrollUnit::Pixel => w.y * 0.0045,
        })
        .sum();
    zoom += pinch.read().map(|p| p.0 * 1.6).sum::<f32>();
    let Some(mut space) = space else { return };
    if frame.seen.len() != space.u.things.len() {
        return;
    }
    let over_ui = wants.wants_any_pointer_input();
    let cursor = window.cursor_position();

    let hovered = match cursor {
        Some(at) if !over_ui && !press.dragging => frame
            .edge
            .iter()
            .find(|(r, _)| r.contains(at))
            .map(|(_, t)| *t)
            .or_else(|| pick(&space, &frame, at)),
        // Names in the panels light up the things that they stand for.
        Some(_) if over_ui => mind.pointed.filter(|t| *t < frame.seen.len()),
        _ => None,
    };
    if mind.hovered != hovered {
        mind.hovered = hovered;
    }

    for button in [MouseButton::Left, MouseButton::Right] {
        if buttons.just_pressed(button) && !over_ui {
            press.down_at = cursor;
            press.dragging = false;
        }
        if buttons.pressed(button)
            && let (Some(from), Some(at)) = (press.down_at, cursor)
        {
            if from.distance(at) > DRAG {
                press.dragging = true;
            }
            if press.dragging {
                space.eye.want_yaw += moved.x * 0.0055;
                space.eye.want_pitch = (space.eye.want_pitch + moved.y * 0.0045).clamp(-0.35, 1.5);
            }
        }
        if buttons.just_released(button) && press.down_at.take().is_some() {
            let was_drag = std::mem::take(&mut press.dragging);
            if was_drag || button != MouseButton::Left {
                continue;
            }
            let now = time.elapsed_secs();
            match hovered {
                Some(t) if press.last.is_some_and(|(l, at)| l == t && now - at < DOUBLE_CLICK) => {
                    space.fly_to(t, false);
                    press.last = None;
                }
                Some(t) => {
                    mind.select(&space, t);
                    press.last = Some((t, now));
                }
                None => {
                    if !mind.searching() && mind.connect_from.is_none() {
                        mind.selected = None;
                        mind.path.clear();
                    }
                    press.last = None;
                }
            }
        }
    }

    if zoom != 0.0 && !over_ui {
        scroll(&mut space, zoom, hovered.filter(|t| frame.seen[*t].pull == 0.0));
    }
}

/// Scrolling in goes towards whatever is under the pointer, and scrolling out climbs back through
/// the things that hold it, so one gesture crosses every level of nesting.
fn scroll(space: &mut Space, zoom: f32, under: Option<ThingId>) {
    if space.eye.flight.take().is_some() {
        space.eye.want_width = space.eye.width;
    }
    if zoom > 0.0
        && let Some(t) = under
        && t != space.focus
        && !space.u.things[t].is_sky()
    {
        space.refocus(t);
    }
    let focus = space.focus;
    let size = space.placed[focus].scale * space.layout.spots[focus].body;
    let most = space.good_width(space.u.root()) * 2.2;
    space.eye.want_width = (space.eye.want_width * f64::from(-zoom).exp()).clamp(size * 1.5, most);
    if zoom < 0.0
        && let Some(p) = space.u.things[focus].parent
        && space.eye.want_width > space.good_width(focus) * 1.7
    {
        space.refocus(p);
    }
}

/// Goes up one level, to whatever holds the thing in focus.
pub fn climb(space: &mut Space) {
    if let Some(p) = space.u.things[space.focus].parent {
        space.fly_to(p, true);
    } else {
        let root = space.u.root();
        space.fly_to(root, true);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn keys(
    keys: Res<ButtonInput<KeyCode>>,
    typed: Res<ButtonInput<bevy::input::keyboard::Key>>,
    wants: Res<EguiWantsInput>,
    space: Option<ResMut<Space>>,
    mut mind: ResMut<Mind>,
    mut choose: MessageWriter<Choose>,
    mut open: MessageWriter<Open>,
) {
    use bevy::input::keyboard::Key;
    let command = keys.any_pressed([
        KeyCode::SuperLeft,
        KeyCode::SuperRight,
        KeyCode::ControlLeft,
        KeyCode::ControlRight,
    ]);
    let letter = |c: &str| typed.just_pressed(Key::Character(c.into()));
    if command && letter("o") {
        choose.write(Choose::Folder);
    }
    if command && letter("f") {
        mind.focus_search = true;
    }
    if command && letter("r") {
        open.write(Open::Again);
    }
    let Some(mut space) = space else { return };
    if wants.wants_any_keyboard_input() || command {
        return;
    }
    if letter("/") {
        mind.focus_search = true;
    }
    if letter("?") {
        mind.help = !mind.help;
    }
    if keys.just_pressed(KeyCode::Escape) && !mind.escape() {
        climb(&mut space);
    }
    if keys.just_pressed(KeyCode::Backspace) {
        climb(&mut space);
    }
    if keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter])
        && let Some(t) = mind.selected
    {
        space.fly_to(t, false);
    }
    if letter("g") && !mind.hits.is_empty() {
        mind.gather = !mind.gather;
    }
    if letter("p") || keys.just_pressed(KeyCode::Space) {
        mind.moving = !mind.moving;
    }
    if letter("l") {
        mind.labels = !mind.labels;
    }
    if letter("i") {
        mind.panel = !mind.panel;
    }
    if letter("d") {
        let on = !mind.raw;
        mind.show_raw(on);
    }
    if letter("w") {
        let on = !mind.hub;
        mind.show_hub(on);
    }
    if letter("c")
        && let Some(t) = mind.selected
    {
        mind.connect_from = Some(t);
    }
    for (key, yaw, pitch) in [
        (KeyCode::ArrowLeft, -1.0, 0.0),
        (KeyCode::ArrowRight, 1.0, 0.0),
        (KeyCode::ArrowUp, 0.0, 1.0),
        (KeyCode::ArrowDown, 0.0, -1.0),
    ] {
        if keys.pressed(key) {
            space.eye.want_yaw += yaw * 0.03;
            space.eye.want_pitch = (space.eye.want_pitch + pitch * 0.02).clamp(-0.35, 1.5);
        }
    }
}

/// True if the file can be shown in the Finder or another file manager.
pub fn on_disk(space: &Space, t: ThingId) -> Option<PathBuf> {
    let thing = &space.u.things[t];
    if matches!(thing.role, Role::Sky(_)) {
        return None;
    }
    let source = &space.u.crates[thing.home].source;
    let path = source.disk_path(thing.path.as_deref().unwrap_or(""))?;
    (thing.path.is_some() || thing.is_crate()).then_some(path).filter(|p| p.exists())
}

/// Shows a file in the Finder. It is never opened, because crates come from other people.
pub fn reveal(path: &std::path::Path) {
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open").arg("-R").arg(path).spawn();
    #[cfg(not(target_os = "macos"))]
    let result = std::process::Command::new("xdg-open").arg(path.parent().unwrap_or(path)).spawn();
    if let Err(e) = result {
        warn!("could not show {}: {e}", path.display());
    }
}
