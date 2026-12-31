//! Everything drawn flat on top of the 3D view: names, search, details and the key.

use std::collections::HashMap;

use bevy::prelude::*;
use bevy_egui::{
    EguiContexts,
    egui::{
        self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Id,
        Key, Margin, Order, Pos2, RichText, Sense, Stroke, TextStyle, pos2, vec2,
    },
};

use crate::{
    hub_view::Hub,
    input::{Choose, Loading, climb, covered, on_disk, reveal},
    model::{
        Family, FileState, Role, Thing, ThingId, Universe, Value, search,
        uri::{self, scheme},
    },
    palette::{self, ACCENT, EDGE, INK, PANEL, QUIET, RAISED, Rgb, TEXT, WARN},
    raw_view::{NARROWEST, RawView},
    state::{Frame, GATHER, Look, Mind, Open, Space, links},
};

const PANEL_WIDTH: f32 = 344.0;
/// Below this width the panel would leave too little room for the crate.
const NARROW: f32 = 760.0;
/// The least room to leave for the 3D view between two panels.
const LEAST: f32 = 340.0;

fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}

/// Sets the fonts and colours. Runs once.
pub fn dress(ctx: &egui::Context, wide_font: Option<Vec<u8>>) {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8]| {
        fonts.font_data.insert(name.into(), FontData::from_static(bytes).into());
    };
    add("next", include_bytes!("../assets/fonts/hyperlegible-next-400-latin.ttf"));
    add("next-ext", include_bytes!("../assets/fonts/hyperlegible-next-400-latin-ext.ttf"));
    add("bold", include_bytes!("../assets/fonts/hyperlegible-next-700-latin.ttf"));
    add("bold-ext", include_bytes!("../assets/fonts/hyperlegible-next-700-latin-ext.ttf"));
    add("mono", include_bytes!("../assets/fonts/hyperlegible-mono-400-latin.ttf"));
    add("mono-ext", include_bytes!("../assets/fonts/hyperlegible-mono-400-latin-ext.ttf"));
    let mut last: Vec<String> = Vec::new();
    if let Some(bytes) = wide_font {
        fonts.font_data.insert("wide".into(), FontData::from_owned(bytes).into());
        last.push("wide".into());
    }
    let built_in = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let list = |own: [&str; 2]| -> Vec<String> {
        own.iter().map(|s| s.to_string()).chain(built_in.clone()).chain(last.clone()).collect()
    };
    fonts.families.insert(FontFamily::Proportional, list(["next", "next-ext"]));
    fonts.families.insert(FontFamily::Monospace, list(["mono", "mono-ext"]));
    fonts.families.insert(bold(), list(["bold", "bold-ext"]));
    ctx.set_fonts(fonts);

    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, FontId::new(21.0, bold())),
            (TextStyle::Body, FontId::new(14.5, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(14.0, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(12.5, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(12.5, FontFamily::Monospace)),
        ]
        .into();
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.button_padding = vec2(9.0, 5.0);
        style.interaction.selectable_labels = true;
        let v = &mut style.visuals;
        *v = egui::Visuals::dark();
        v.override_text_color = Some(TEXT.ui());
        v.panel_fill = PANEL.ui();
        v.window_fill = PANEL.ui();
        v.extreme_bg_color = INK.ui();
        v.selection.bg_fill = Rgb(94, 72, 34).ui();
        v.selection.stroke = Stroke::new(1.0, ACCENT.ui());
        v.hyperlink_color = ACCENT.ui();
        for (w, fill, edge) in [
            (&mut v.widgets.inactive, RAISED, EDGE),
            (&mut v.widgets.hovered, Rgb(38, 52, 62), QUIET),
            (&mut v.widgets.active, Rgb(48, 64, 75), ACCENT),
            (&mut v.widgets.open, RAISED, QUIET),
        ] {
            w.bg_fill = fill.ui();
            w.weak_bg_fill = fill.ui();
            w.bg_stroke = Stroke::new(1.0, edge.ui());
            w.corner_radius = CornerRadius::same(4);
            w.expansion = 0.0;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, EDGE.ui());
    });
}

/// Crates can hold names in any script. macOS comes with one font that covers most of them.
fn wide_font(u: &Universe) -> Option<Vec<u8>> {
    let needs = |t: &Thing| {
        let text = t.name.chars().chain(t.description.iter().flat_map(|d| d.chars()));
        text.into_iter().any(|c| c as u32 > 0x24f && !(0x2000..0x2200).contains(&(c as u32)))
    };
    if !u.things.iter().any(needs) {
        return None;
    }
    [
        "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
        "/Library/Fonts/Arial Unicode.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ]
    .iter()
    .find_map(|p| std::fs::read(p).ok())
}

#[derive(Default)]
pub struct Memory {
    dressed: bool,
    /// The crate that the fonts were last checked for.
    fonts_for: Option<u32>,
    raw: RawView,
    preview: Option<(ThingId, Option<String>)>,
    open_lists: HashMap<(ThingId, String), bool>,
    /// Top of the key and trail in the last frame, so that names can stay clear of them.
    corner: f32,
}

/// What the person asked for in this frame. Collected first and done at the end.
#[derive(Default)]
struct Wish {
    select: Option<ThingId>,
    fly: Option<ThingId>,
    query: Option<String>,
    climb: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn draw(
    mut contexts: EguiContexts,
    space: Option<ResMut<Space>>,
    mut mind: ResMut<Mind>,
    mut frame: ResMut<Frame>,
    loading: Res<Loading>,
    mut hub: ResMut<Hub>,
    camera: Single<&Transform, With<Camera3d>>,
    time: Res<Time>,
    mut choose: MessageWriter<Choose>,
    mut open: MessageWriter<Open>,
    mut memory: Local<Memory>,
) -> Result {
    let ctx = contexts.ctx_mut()?.clone();
    if !memory.dressed {
        dress(&ctx, None);
        memory.dressed = true;
        // New fonts can only be used from the next frame.
        return Ok(());
    }
    let window = ctx.content_rect();
    let mut wish = Wish::default();
    let nothing_open = space.is_none();

    if let Some(mut space) = space
        && frame.seen.len() == space.u.things.len()
        && mind.looks.len() == space.u.things.len()
    {
        if memory.fonts_for != Some(space.serial) {
            memory.fonts_for = Some(space.serial);
            memory.raw.reset();
            memory.preview = None;
            memory.open_lists.clear();
            if let Some(font) = wide_font(&space.u) {
                dress(&ctx, Some(font));
                return Ok(());
            }
        }

        // Share out the width before anything is drawn.
        mind.panel_width = if mind.panel && window.width() > NARROW { PANEL_WIDTH } else { 0.0 };
        mind.left_width = 0.0;
        if mind.raw || mind.hub {
            if window.width() - mind.panel_width < NARROWEST + LEAST {
                mind.panel_width = 0.0;
            }
            let most = (window.width() - mind.panel_width - LEAST).max(NARROWEST);
            mind.raw_width = mind.raw_width.max(NARROWEST);
            mind.left_width = mind.raw_width.min(most);
        }
        let free = egui::Rect::from_min_max(
            pos2(window.min.x + mind.left_width, window.min.y),
            pos2(window.max.x - mind.panel_width, window.max.y),
        );

        frame.edge.clear();
        marks(&ctx, &space, &mind, &mut frame, &camera, memory.corner);
        let mut from_text = None;
        if mind.raw {
            let asked = memory.raw.show(&ctx, &space, &mut mind, window);
            wish.select = asked.select;
            wish.fly = asked.fly;
            from_text = asked.select;
        }
        search_box(&ctx, &space, &mut mind, &mut wish, free);
        if mind.panel_width > 0.0 {
            details(&ctx, &space, &mut mind, &mut memory, &mut wish, window);
        }
        let top = key(&ctx, &space, &mind, &mut wish, free);
        memory.corner = trail(&ctx, &space, &mut wish, pos2(free.min.x, top));
        controls(&ctx, &mut mind, free);
        // Without much room, keep the connection clear of the trail and the key.
        let low = if free.width() < 760.0 { memory.corner - 8.0 } else { free.max.y - 54.0 };
        story(&ctx, &space, &mut mind, &mut wish, free, low);
        if mind.help {
            help(&ctx, &mut mind, free);
        }

        if let Some(q) = wish.query {
            mind.query = q;
            mind.show_results = true;
        }
        mind.search(&space);
        if let Some(t) = wish.select {
            mind.select(&space, t);
        }
        // Something picked from the text may be too small to see from here, or out of view.
        if let Some(t) = from_text.filter(|_| mind.path.is_empty()) {
            let s = &frame.seen[t];
            let inside = s.screen.is_some_and(|p| free.shrink(24.0).contains(point(p)));
            if space.u.things[t].is_sky() && space.in_sky_here(t) {
                // Go back to the whole crate if a planet is in the way.
                if covered(&frame, t) {
                    wish.fly = Some(space.u.crates[space.here()].thing);
                }
            } else if !inside || s.px < 2.5 {
                wish.fly = Some(t);
            }
        }
        if let Some(t) = wish.fly {
            space.fly_to(t, false);
        }
        if wish.climb {
            climb(&mut space);
        }
    }

    mind.pointed = ctx.data_mut(|d| d.remove_temp(pointed_id()));
    if nothing_open && mind.hub {
        mind.left_width = mind.raw_width.min((window.width() - LEAST).max(NARROWEST));
    }
    // A download can finish while the pane is closed.
    let mut ready = hub.listen();
    if mind.hub && mind.left_width > 0.0 {
        ready = hub.show(&ctx, &mut mind, window).or(ready);
    }
    if let Some(path) = ready {
        open.write(Open::Path(path));
    }
    open_menu(&ctx, &mut mind, &mut choose, &mut open);

    // Messages, and what is happening with files.
    let dt = time.delta_secs();
    if let Some((_, left)) = &mut mind.message
        && !nothing_open
    {
        *left -= dt;
    }
    mind.message = mind.message.take().filter(|(_, left)| *left > 0.0);
    let notice = if loading.drop_near {
        Some(("Drop it here to open it".to_string(), ACCENT))
    } else if let Some(name) = &loading.busy {
        Some((format!("Opening {name}…"), TEXT))
    } else if let Some((m, _)) = &mind.message {
        Some((m.clone(), TEXT))
    } else if nothing_open {
        Some(("Open a crate with the button at the top left, or drop one here.".to_string(), TEXT))
    } else {
        None
    };
    if let Some((text, colour)) = notice {
        egui::Area::new(Id::new("notice"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_CENTER, vec2((mind.left_width - mind.panel_width) / 2.0, 0.0))
            .interactable(false)
            .show(&ctx, |ui| {
                plate().inner_margin(Margin::symmetric(20, 14)).show(ui, |ui| {
                    ui.set_max_width(440.0);
                    ui.label(RichText::new(text).size(16.0).color(colour.ui()));
                });
            });
    }
    Ok(())
}

fn plate() -> egui::Frame {
    egui::Frame::new()
        .fill(PANEL.ui())
        .stroke(Stroke::new(1.0, EDGE.ui()))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::same(8))
}

fn point(v: Vec2) -> Pos2 {
    pos2(v.x, v.y)
}

/// Shortens text to about `most` characters, keeping whole characters.
pub fn clip(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_string();
    }
    let cut: String = text.chars().take(most - 1).collect();
    format!("{}…", cut.trim_end())
}

/// Like [`clip`], but keeps the end of a web address, because that is the part that differs.
fn short(name: &str, most: usize) -> String {
    let Some((_, rest)) = name.split_once("://") else { return clip(name, most) };
    let n = rest.chars().count();
    if n <= most {
        return rest.to_string();
    }
    let tail: String = rest.chars().skip(n - most + 1).collect();
    format!("…{tail}")
}

struct Label {
    rank: f32,
    text: String,
    at: Pos2,
    align: Align2,
    colour: Rgb,
    alpha: f32,
    size: f32,
    strong: bool,
    always: bool,
}

/// Names, rings and edge markers over the 3D view.
fn marks(
    ctx: &egui::Context,
    space: &Space,
    mind: &Mind,
    frame: &mut Frame,
    camera: &Transform,
    corner: f32,
) {
    let u = &space.u;
    let free = egui::Rect::from_min_max(
        pos2(frame.free.min.x, frame.free.min.y),
        pos2(frame.free.max.x, frame.free.max.y),
    );
    let painter = ctx.layer_painter(egui::LayerId::background()).with_clip_rect(free);
    let mut labels: Vec<Label> = Vec::new();

    for g in &space.sky.groups {
        // Find the group on screen from one of its members.
        let Some(top) = sky_point(space, frame, g.top) else { continue };
        labels.push(Label {
            rank: 700.0,
            text: if g.count > 7 {
                format!("{} {}", g.sky.title(), g.count)
            } else {
                g.sky.title().into()
            },
            at: top,
            align: Align2::CENTER_BOTTOM,
            colour: palette::sky(g.sky),
            alpha: if mind.gather { 0.25 } else { 0.78 },
            size: 12.5,
            strong: false,
            always: false,
        });
    }

    let joined: HashMap<ThingId, ()> = mind
        .selected
        .filter(|_| !mind.gather && mind.path.is_empty())
        .map(|s| links(u, s).map(|l| (l.other, ())).collect())
        .unwrap_or_default();
    let ranks: HashMap<ThingId, usize> =
        mind.hits.iter().take(GATHER).enumerate().map(|(i, h)| (h.thing, i)).collect();

    for (t, s) in frame.seen.iter().enumerate() {
        let Some(at) = s.screen else { continue };
        let thing = &u.things[t];
        let look = mind.looks[t];
        let (is_selected, is_hovered) = (mind.selected == Some(t), mind.hovered == Some(t));
        let on_path = mind.path.contains(&t);
        let is_sky = thing.is_sky();
        let hidden = s.pull < 0.5 && !is_selected && !is_hovered && covered(frame, t);
        if hidden {
            continue;
        }
        let colour = palette::thing(thing);
        let edge = if is_sky { s.px * 0.30 } else { s.px };

        // Rings.
        if is_selected || on_path {
            painter.circle_stroke(point(at), edge + 6.0, Stroke::new(2.0, ACCENT.ui()));
        } else if is_hovered {
            painter.circle_stroke(point(at), edge + 5.0, Stroke::new(1.5, TEXT.ui_a(0.9)));
        } else if look == Look::Bright && mind.searching() && !is_sky && s.pull < 0.5 {
            painter.circle_stroke(point(at), edge + 4.0, Stroke::new(1.3, ACCENT.ui_a(0.75)));
        }
        if matches!(thing.role, Role::File { state: FileState::Missing, .. }) && s.px > 2.0 {
            painter.circle_stroke(point(at), s.px + 1.0, Stroke::new(1.2, WARN.ui()));
        }

        // Names. Whatever matters most is placed first, and the rest fit in around it.
        let reach = s.px / space.layout.spots[t].body as f32 * space.layout.spots[t].extent as f32;
        let container = thing.is_container() || thing.role == Role::ClosedCrate;
        let few =
            thing.parent.is_some_and(|p| p == space.focus && u.things[p].children.len() <= 48);
        let rank = if is_hovered {
            20_000.0
        } else if is_selected {
            10_000.0
        } else if on_path {
            9_000.0
        } else if let Some(i) = ranks.get(&t) {
            5_000.0 - *i as f32
        } else if joined.contains_key(&t) {
            2_000.0 + thing.inc.len() as f32
        } else if !mind.labels || look == Look::Dim || mind.gather {
            continue;
        } else if container && reach > 13.0 {
            1_000.0 + s.px
        } else if is_sky && space.sky.named[t] && s.radius > 0.03 {
            200.0 + (thing.inc.len() as f32).min(90.0)
        } else if thing.is_file() && (s.px > 3.4 || (few && s.px > 1.6)) {
            100.0 + s.px
        } else {
            continue;
        };
        let mut text = short(&thing.name, if is_hovered || is_selected { 64 } else { 30 });
        if container && mind.searching() && !mind.gather {
            let inside = mind.hits_inside.get(&t).copied().unwrap_or(0);
            if inside > 0 && reach < 160.0 {
                text = format!("{text} ({inside})");
            }
        }
        let beside = is_sky && s.pull < 0.5;
        labels.push(Label {
            rank,
            text,
            at: if beside { pos2(at.x + edge + 5.0, at.y) } else { pos2(at.x, at.y + edge + 6.0) },
            align: if beside { Align2::LEFT_CENTER } else { Align2::CENTER_TOP },
            colour: if container || is_selected || is_hovered { TEXT } else { colour },
            alpha: if is_sky { 0.88 * space.sky.shown[t].max(s.pull) } else { 0.95 },
            size: if container { (12.5 + s.px * 0.05).min(16.0) } else { 12.5 },
            strong: container || is_selected || is_hovered,
            always: is_hovered || is_selected,
        });
    }

    // Say which property makes each step of a connection.
    for pair in mind.path.windows(2) {
        let (Some(a), Some(b)) = (frame.seen[pair[0]].screen, frame.seen[pair[1]].screen) else {
            continue;
        };
        let word = match u.joined_by(pair[0], pair[1]) {
            Some((prop, _)) => plain(prop),
            None => "inside".into(),
        };
        labels.push(Label {
            rank: 8_000.0,
            text: word,
            at: point((a + b) / 2.0 - Vec2::Y * a.distance(b) * 0.06),
            align: Align2::CENTER_CENTER,
            colour: ACCENT,
            alpha: 1.0,
            size: 12.5,
            strong: false,
            always: false,
        });
    }

    labels.sort_by(|a, b| b.rank.total_cmp(&a.rank));
    // Keep names out from under the trail, the search box and the key.
    let mut taken = vec![
        egui::Rect::from_min_size(free.min, vec2(free.width(), 52.0)),
        egui::Rect::from_min_max(pos2(free.min.x, corner), pos2(free.min.x + 210.0, free.max.y)),
    ];
    for l in labels.iter().take(260) {
        let family = if l.strong { bold() } else { FontFamily::Proportional };
        let font = FontId::new(l.size, family);
        let galley = painter.layout_no_wrap(l.text.clone(), font, l.colour.ui_a(l.alpha));
        let mut rect = l.align.anchor_size(l.at, galley.size());
        if l.always {
            // Slide it back in if it would run off the edge.
            let shift = vec2(
                (free.min.x + 6.0 - rect.min.x).max(0.0) - (rect.max.x - free.max.x + 6.0).max(0.0),
                0.0,
            );
            rect = rect.translate(shift);
        }
        let room = rect.expand2(vec2(3.0, 0.0));
        if !l.always
            && (taken.iter().any(|r| r.intersects(room)) || !free.shrink(4.0).contains_rect(rect))
        {
            continue;
        }
        taken.push(room);
        if l.always {
            painter.rect_filled(
                rect.expand2(vec2(6.0, 3.0)),
                CornerRadius::same(3),
                INK.ui_a(0.86),
            );
        } else {
            // A dark edge keeps the name readable over a bright planet.
            for (x, y) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
                painter.galley_with_override_text_color(
                    rect.min + vec2(x, y),
                    galley.clone(),
                    INK.ui_a(0.75 * l.alpha),
                );
            }
        }
        painter.galley(rect.min, galley, l.colour.ui());
    }

    // Links that lead out of view get a marker at the edge of the window.
    let Some(selected) = mind.selected.filter(|_| !mind.gather && mind.path.is_empty()) else {
        return;
    };
    let (right, up) = (camera.rotation * Vec3::X, camera.rotation * Vec3::Y);
    let inner = free.shrink2(vec2(20.0, 66.0));
    let origin = frame.seen[selected].screen.map_or(inner.center(), point);
    let origin = inner.clamp(origin);
    let mut seen_before: Vec<ThingId> = Vec::new();
    for l in links(u, selected) {
        let t = l.other;
        let out = |s: &crate::state::Seen| s.screen.is_none_or(|p| !free.contains(point(p)));
        if u.things[t].is_sky() || seen_before.contains(&t) || !out(&frame.seen[t]) {
            continue;
        }
        if frame.seen[t].px <= 0.45 && frame.seen[t].depth > 0.0 && {
            // Too small to draw is not the same as out of view.
            let p = frame.seen[t].pos;
            p.dot(right).abs() < 6.0 && p.dot(up).abs() < 4.0
        } {
            continue;
        }
        seen_before.push(t);
        if seen_before.len() > 6 {
            break;
        }
        let p = frame.seen[t].pos;
        let way = vec2(p.dot(right), -p.dot(up)).normalized();
        let far = [
            if way.x > 0.0 { inner.max.x - origin.x } else { inner.min.x - origin.x } / way.x,
            if way.y > 0.0 { inner.max.y - origin.y } else { inner.min.y - origin.y } / way.y,
        ];
        let at = origin + way * far[0].abs().min(far[1].abs());
        let word = if l.outward { plain(l.prop) } else { format!("{} of", plain(l.prop)) };
        let text = format!("{word}: {}", short(&u.things[t].name, 26));
        let galley = painter.layout_no_wrap(text, FontId::proportional(12.5), TEXT.ui());
        let size = galley.size() + vec2(18.0, 8.0);
        let mut rect = egui::Rect::from_center_size(at, size);
        rect = rect.translate(vec2(
            (inner.min.x - rect.min.x).max(0.0) - (rect.max.x - inner.max.x).max(0.0),
            0.0,
        ));
        while let Some(other) = frame
            .edge
            .iter()
            .find(|(r, _)| egui::Rect::from_min_max(point(r.min), point(r.max)).intersects(rect))
        {
            rect = rect.translate(vec2(0.0, other.0.max.y - rect.min.y + 4.0));
        }
        let colour = palette::thing(&u.things[t]);
        painter.rect(
            rect,
            CornerRadius::same(4),
            PANEL.ui_a(0.95),
            Stroke::new(1.0, colour.ui()),
            egui::StrokeKind::Inside,
        );
        painter.galley(rect.min + vec2(9.0, 4.0), galley, TEXT.ui());
        frame.edge.push((Rect::new(rect.min.x, rect.min.y, rect.max.x, rect.max.y), t));
    }
}

/// Where a point in the band of identifiers is on screen, worked out from two known ones.
fn sky_point(space: &Space, frame: &Frame, p: Vec2) -> Option<Pos2> {
    // The band is flat and faces the camera, so screen position is linear in band position.
    let half = frame.free.width() / 2.0;
    let x = frame.free.min.x + half + p.x * half * 0.96;
    let height = frame.free.height();
    let y = height / 2.0 - height / 2.0 * (0.30 + 0.50 * p.y);
    (!space.sky.groups.is_empty()).then_some(pos2(x, y))
}

/// `datePublished` becomes `date published`.
pub fn plain(prop: &str) -> String {
    let short = prop.rsplit([':', '/', '#']).next().unwrap_or(prop);
    let mut out = String::new();
    let mut before = ' ';
    for c in short.chars() {
        if c.is_uppercase() && before.is_lowercase() {
            out.push(' ');
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
        before = c;
    }
    out
}

/// A small mark in the same shape and colour as the thing on the stage.
pub fn mark(ui: &mut egui::Ui, thing: &Thing) {
    let shape = match thing.role {
        Role::File { family, .. } => Some(family),
        _ => None,
    };
    draw_mark(ui, shape, palette::thing(thing), thing.is_sky(), thing.is_crate());
}

fn draw_mark(ui: &mut egui::Ui, family: Option<Family>, colour: Rgb, sky: bool, star: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(13.0, 15.0), Sense::hover());
    let (p, c, fill) = (ui.painter(), rect.center(), colour.ui());
    let poly = |points: Vec<Pos2>| {
        p.add(egui::Shape::convex_polygon(points, fill, Stroke::NONE));
    };
    let ring = |n: usize, r: f32, turn: f32| -> Vec<Pos2> {
        (0..n)
            .map(|i| {
                let a = turn + i as f32 / n as f32 * std::f32::consts::TAU;
                c + vec2(a.cos(), a.sin()) * r
            })
            .collect()
    };
    if sky {
        for (w, h) in [(5.6, 1.3), (1.3, 5.6)] {
            poly(vec![c + vec2(-w, 0.0), c + vec2(0.0, -h), c + vec2(w, 0.0), c + vec2(0.0, h)]);
        }
        return;
    }
    if star {
        p.circle_filled(c, 6.0, colour.ui_a(0.25));
        p.circle_filled(c, 3.4, fill);
        return;
    }
    match family {
        Some(Family::Code) => poly(ring(4, 5.6, 0.0)),
        Some(Family::Image) => poly(ring(6, 5.2, 0.5)),
        Some(Family::Document) => {
            p.rect_filled(
                egui::Rect::from_center_size(c, vec2(10.0, 6.0)),
                CornerRadius::same(2),
                fill,
            );
        }
        Some(Family::Archive) => {
            p.rect_filled(
                egui::Rect::from_center_size(c, vec2(8.6, 8.6)),
                CornerRadius::ZERO,
                fill,
            );
        }
        Some(_) => {
            p.circle_filled(c, 4.6, fill);
        }
        None => {
            p.circle_filled(c, 5.0, colour.ui_a(0.75));
        }
    }
}

/// An arrow in the accent colour. The fonts have none.
fn arrow(ui: &mut egui::Ui, right: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(17.0, 15.0), Sense::hover());
    let way = if right { 1.0 } else { -1.0 };
    let (p, c, line) = (ui.painter(), rect.center(), Stroke::new(1.4, ACCENT.ui()));
    let tip = c + vec2(7.0 * way, 0.0);
    p.line_segment([c - vec2(7.0 * way, 0.0), tip], line);
    p.line_segment([tip - vec2(4.0 * way, 3.5), tip], line);
    p.line_segment([tip - vec2(4.0 * way, -3.5), tip], line);
}

/// A line that names a thing and can be clicked. Returns true when it is.
fn row(ui: &mut egui::Ui, u: &Universe, t: ThingId, note: Option<&str>) -> bool {
    let thing = &u.things[t];
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        mark(ui, thing);
        let mut text = egui::text::LayoutJob::default();
        text.append(
            &thing.name,
            0.0,
            egui::TextFormat::simple(FontId::proportional(14.0), TEXT.ui()),
        );
        if let Some(note) = note {
            text.append(
                note,
                7.0,
                egui::TextFormat::simple(FontId::proportional(12.5), QUIET.ui()),
            );
        }
        let label =
            ui.add(egui::Label::new(text).truncate().selectable(false).sense(Sense::click()));
        if label.hovered() {
            let r = label.rect;
            ui.painter().hline(r.x_range(), r.max.y, Stroke::new(1.0, ACCENT.ui()));
            point_at(ui.ctx(), t);
        }
        label.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
    })
    .inner
}

fn pointed_id() -> Id {
    Id::new("pointed")
}

/// Says that the pointer is over a name for a thing, so that the thing itself can be lit up.
pub fn point_at(ctx: &egui::Context, t: ThingId) {
    ctx.data_mut(|d| d.insert_temp(pointed_id(), t));
}

/// Top left: how to open something else.
fn open_menu(
    ctx: &egui::Context,
    mind: &mut Mind,
    choose: &mut MessageWriter<Choose>,
    open: &mut MessageWriter<Open>,
) {
    egui::Area::new(Id::new("open")).fixed_pos(pos2(mind.left_width + 12.0, 11.0)).show(
        ctx,
        |ui| {
            ui.menu_button("Open", |ui| {
                ui.set_min_width(170.0);
                if ui.button("Crate folder…").clicked() {
                    choose.write(Choose::Folder);
                    ui.close();
                }
                if ui.button("ZIP or metadata file…").clicked() {
                    choose.write(Choose::File);
                    ui.close();
                }
                if ui.button("Find on WorkflowHub…").on_hover_text("Search the web (W)").clicked()
                {
                    mind.show_hub(true);
                    ui.close();
                }
                let again = ui.button("Reload").on_hover_text("Read the files again (Cmd R)");
                if again.clicked() {
                    open.write(Open::Again);
                    ui.close();
                }
                if ui.button("Sample crate").clicked() {
                    open.write(Open::Sample);
                    ui.close();
                }
            });
        },
    );
}

/// How many kinds of file the crate we are in has, for the key.
fn families(space: &Space) -> HashMap<Family, usize> {
    let here = space.here();
    let mut counts = HashMap::new();
    for t in &space.u.things {
        if let Role::File { family, .. } = t.role
            && space.u.crate_within(t.home, here)
        {
            *counts.entry(family).or_default() += 1;
        }
    }
    counts
}

/// Bottom left: the things that hold where you are, above the key.
fn trail(ctx: &egui::Context, space: &Space, wish: &mut Wish, corner: Pos2) -> f32 {
    let steps = space.u.trail(space.focus);
    if steps.len() < 2 {
        return corner.y;
    }
    let area = egui::Area::new(Id::new("trail"))
        .pivot(Align2::LEFT_BOTTOM)
        .fixed_pos(corner + vec2(14.0, -14.0))
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 3.0);
            ui.label(RichText::new("You are in").size(12.5).color(QUIET.ui()));
            for (i, &t) in steps.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.add_space(i as f32 * 11.0);
                    let last = i + 1 == steps.len();
                    let text = RichText::new(clip(&space.u.things[t].name, 30)).size(13.0);
                    let text = text.color(if last { ACCENT.ui() } else { TEXT.ui() });
                    mark(ui, &space.u.things[t]);
                    let label =
                        ui.add(egui::Label::new(text).selectable(false).sense(Sense::click()));
                    if label.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !last {
                        wish.fly = Some(t);
                    }
                });
            }
        });
    area.response.rect.min.y
}

fn search_box(
    ctx: &egui::Context,
    space: &Space,
    mind: &mut Mind,
    wish: &mut Wish,
    free: egui::Rect,
) {
    let wide = (free.width() - 180.0).clamp(200.0, 470.0);
    let left = free.min.x + ((free.width() - wide) / 2.0).max(90.0);
    let id = Id::new("search-text");
    let frame = plate().inner_margin(Margin::symmetric(10, 6));
    let shown = egui::Area::new(Id::new("search"))
        .order(Order::Foreground)
        .fixed_pos(pos2(left, 9.0))
        .show(ctx, |ui| {
            frame
                .show(ui, |ui| {
                    ui.set_width(wide - 20.0);
                    ui.horizontal(|ui| {
                        let searching = mind.searching();
                        let tail = if searching { 178.0 } else { 0.0 };
                        let text = ui.add(
                            egui::TextEdit::singleline(&mut mind.query)
                                .id(id)
                                .frame(egui::Frame::NONE)
                                .hint_text(
                                    RichText::new("Search files, people, DOIs, licences…")
                                        .color(QUIET.ui()),
                                )
                                .font(FontId::proportional(15.0))
                                .desired_width(ui.available_width() - tail),
                        );
                        if searching {
                            let n = mind.hits.len();
                            let word = if n == 1 { "match" } else { "matches" };
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if n > 0 {
                                        let on = mind.gather;
                                        let b = egui::Button::new(
                                            RichText::new(if on { "Put back" } else { "Gather" })
                                                .size(12.5)
                                                .color(if on { ACCENT.ui() } else { TEXT.ui() }),
                                        )
                                        .min_size(vec2(66.0, 0.0));
                                        if ui
                                            .add(b)
                                            .on_hover_text(
                                                "Bring the matches together in front of you (G)",
                                            )
                                            .clicked()
                                        {
                                            mind.gather = !on;
                                            mind.show_results = false;
                                        }
                                    }
                                    ui.label(
                                        RichText::new(format!("{n} {word}"))
                                            .size(12.5)
                                            .color(QUIET.ui()),
                                    );
                                },
                            );
                        }
                        text
                    })
                    .inner
                })
                .inner
        });
    let text = shown.inner;
    if std::mem::take(&mut mind.focus_search) {
        text.request_focus();
        mind.show_results = true;
    }
    if text.gained_focus() || text.changed() {
        mind.show_results = true;
    }
    if text.has_focus() {
        // Keep the arrow keys for the list of results.
        let (up, down) =
            ctx.input(|i| (i.key_pressed(Key::ArrowUp), i.key_pressed(Key::ArrowDown)));
        let last = mind.hits.len().saturating_sub(1);
        if down {
            mind.cursor = (mind.cursor + 1).min(last);
        }
        if up {
            mind.cursor = mind.cursor.saturating_sub(1);
        }
    }
    if text.lost_focus() {
        let (enter, escape) =
            ctx.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        if enter && let Some(hit) = mind.hits.get(mind.cursor) {
            wish.select = Some(hit.thing);
            wish.fly = Some(hit.thing);
            mind.gather = false;
            mind.show_results = false;
        }
        if escape {
            mind.show_results = false;
        }
    }
    if !mind.show_results {
        return;
    }

    let list = egui::Area::new(Id::new("results"))
        .order(Order::Foreground)
        .fixed_pos(pos2(left, 50.0))
        .show(ctx, |ui| {
            plate().show(ui, |ui| {
                ui.set_width(wide - 16.0);
                if !mind.searching() {
                    ui.label(
                        RichText::new("Type a word, or narrow the search:")
                            .color(QUIET.ui())
                            .size(13.0),
                    );
                    for (example, meaning) in search::HELP {
                        ui.horizontal(|ui| {
                            let b = egui::Label::new(
                                RichText::new(example).monospace().color(ACCENT.ui()),
                            )
                            .selectable(false)
                            .sense(Sense::click());
                            let b = ui.add_sized(vec2(118.0, 18.0), b);
                            if b.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                wish.query = Some(example.to_string());
                            }
                            ui.label(RichText::new(meaning).size(13.0));
                        });
                    }
                    return;
                }
                if mind.hits.is_empty() {
                    ui.label("Nothing matches.");
                    return;
                }
                let moved =
                    ctx.input(|i| i.key_pressed(Key::ArrowUp) || i.key_pressed(Key::ArrowDown));
                let tall = (free.height() * 0.5).min(380.0);
                egui::ScrollArea::vertical().max_height(tall).min_scrolled_height(tall).show(
                    ui,
                    |ui| {
                        ui.set_width(ui.available_width());
                        for (i, hit) in mind.hits.iter().take(120).enumerate() {
                            let thing = &space.u.things[hit.thing];
                            let mut note = thing.kind().to_string();
                            if let Some(p) = thing.parent {
                                note = format!("{note}, in {}", clip(&space.u.things[p].name, 24));
                            }
                            if let Some(why) = &hit.why {
                                note = format!("{note} ({})", clip(why, 40));
                            }
                            let fill =
                                if i == mind.cursor { RAISED.ui() } else { Color32::TRANSPARENT };
                            let r = egui::Frame::new()
                                .fill(fill)
                                .corner_radius(CornerRadius::same(3))
                                .inner_margin(Margin::symmetric(5, 2))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    row(ui, &space.u, hit.thing, Some(&note))
                                });
                            if r.inner {
                                wish.select = Some(hit.thing);
                                wish.fly = Some(hit.thing);
                            }
                            if i == mind.cursor && moved {
                                r.response.scroll_to_me(None);
                            }
                        }
                    },
                );
            });
        });
    if wish.fly.is_some() {
        mind.gather = false;
        mind.show_results = false;
    }
    let outside = ctx.input(|i| i.pointer.any_pressed())
        && ctx
            .pointer_interact_pos()
            .is_some_and(|p| !list.response.rect.contains(p) && !shown.response.rect.contains(p));
    if outside {
        mind.show_results = false;
    }
}

/// The panel on the right, about whatever is selected, or else about where you are.
fn details(
    ctx: &egui::Context,
    space: &Space,
    mind: &mut Mind,
    memory: &mut Memory,
    wish: &mut Wish,
    window: egui::Rect,
) {
    let u = &space.u;
    let t = mind.selected.unwrap_or(space.focus);
    let thing = &u.things[t];
    egui::Area::new(Id::new("details"))
        .fixed_pos(pos2(window.max.x - PANEL_WIDTH, window.min.y))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(PANEL.ui())
                .stroke(Stroke::new(1.0, EDGE.ui()))
                .inner_margin(Margin { left: 18, right: 6, top: 16, bottom: 0 })
                .show(ui, |ui| {
                    ui.set_width(PANEL_WIDTH - 24.0);
                    ui.set_height(window.height() - 16.0);
                    egui::ScrollArea::vertical().id_salt(t).auto_shrink([false, false]).show(ui, |ui| {
                        ui.set_width(PANEL_WIDTH - 40.0);
                        heading(ui, u, t);
                        buttons(ui, space, mind, wish, t);
                        if let Role::Crate(c) = thing.role {
                            summary(ui, u, c, wish);
                        }
                        if let Some(d) = &thing.description {
                            ui.add_space(4.0);
                            ui.label(clip(d, 900));
                        }
                        if thing.role == Role::ClosedCrate {
                            note(
                                ui,
                                "This is another RO-Crate. Its own metadata is not in here, so there is \
                                 nothing more to show. If it has a web address you can open that.",
                                QUIET,
                            );
                        }
                        if let Role::File { state, .. } = thing.role {
                            match state {
                                FileState::Missing => note(
                                    ui,
                                    "The metadata describes this file, but it is not in the crate.",
                                    WARN,
                                ),
                                FileState::Undescribed => note(
                                    ui,
                                    "This file is in the crate, but the metadata does not describe it.",
                                    QUIET,
                                ),
                                _ => {}
                            }
                        }
                        if thing.role == (Role::Folder { implied: true }) {
                            note(
                                ui,
                                "This folder comes from file paths. The metadata does not describe it.",
                                QUIET,
                            );
                        }
                        if thing.unlinked && !thing.is_sky() {
                            note(ui, "The root of the crate does not list this under hasPart.", QUIET);
                        }
                        if !thing.described && thing.is_sky() {
                            note(ui, "The crate uses this address but does not describe it.", QUIET);
                        }
                        facts(ui, u, t, memory, wish);
                        used_by(ui, u, t, memory, wish);
                        contents(ui, u, t, memory, wish);
                        preview(ui, u, t, memory);
                        ui.add_space(24.0);
                    });
                });
        });
}

fn heading(ui: &mut egui::Ui, u: &Universe, t: ThingId) {
    let thing = &u.things[t];
    ui.horizontal(|ui| {
        mark(ui, thing);
        let mut kind = thing.kind().to_string();
        if let Role::Crate(c) = thing.role {
            kind = match &u.crates[c].spec {
                Some(v) => format!("RO-Crate {v}"),
                None => "RO-Crate".into(),
            };
        }
        if let Some(s) = scheme(&thing.id) {
            kind = format!("{kind}, {s}");
        }
        if let Some(size) = thing.size {
            kind = format!("{kind}, {}", bytes(size));
        }
        ui.label(RichText::new(kind).size(13.0).color(QUIET.ui()));
    });
    ui.label(RichText::new(clip(&thing.name, 160)).heading());
    let odd: Vec<&str> = thing
        .types
        .iter()
        .map(String::as_str)
        .filter(|t| !matches!(*t, "File" | "Dataset") && *t != thing.kind())
        .collect();
    if !odd.is_empty() {
        ui.label(RichText::new(odd.join(", ")).monospace().color(QUIET.ui()));
    }
    let id = thing.path.as_deref().unwrap_or(&thing.id);
    if !id.is_empty() && id != "./" && id != thing.name {
        ui.add(egui::Label::new(RichText::new(id).monospace().color(QUIET.ui())).wrap());
    }
}

fn buttons(ui: &mut egui::Ui, space: &Space, mind: &mut Mind, wish: &mut Wish, t: ThingId) {
    let thing = &space.u.things[t];
    ui.add_space(2.0);
    ui.horizontal_wrapped(|ui| {
        if !thing.is_sky() && space.focus != t {
            let word = if thing.is_crate() { "Go in" } else { "Go there" };
            if ui.button(word).clicked() {
                wish.fly = Some(t);
            }
        }
        if let Some(url) = thing.web()
            && ui.button("Open in browser").on_hover_text(url).clicked()
        {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
        if let Some(path) = on_disk(space, t) {
            let word = if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in folder" };
            if ui.button(word).clicked() {
                reveal(&path);
            }
        }
        if ui
            .button("Connect to…")
            .on_hover_text(
                "Click something else to see the shortest chain of links between them (C)",
            )
            .clicked()
        {
            mind.connect_from = Some(t);
            mind.path.clear();
        }
        if ui.button("Copy ID").clicked() {
            ui.ctx().copy_text(thing.id.clone());
        }
        if let Some(back) = mind.back.last().copied()
            && ui.button("Back").clicked()
        {
            mind.back.pop();
            mind.selected = Some(back);
            mind.path.clear();
        }
    });
}

/// Counts for a crate. Each one starts a search.
fn summary(ui: &mut egui::Ui, u: &Universe, c: usize, wish: &mut Wish) {
    let inside = |t: &Thing| u.crate_within(t.home, c);
    let count = |f: &dyn Fn(&Thing) -> bool| u.things.iter().filter(|t| f(t)).count();
    let own = u.crates[c].thing;
    let state = |s: FileState| {
        count(&|t: &Thing| inside(t) && matches!(t.role, Role::File { state, .. } if state == s))
    };
    let lines = [
        (count(&|t| inside(t) && t.is_file()), "file", "files", "is:file", TEXT),
        (
            count(&|t| inside(t) && matches!(t.role, Role::Folder { .. })),
            "dataset or folder",
            "datasets and folders",
            "is:dataset",
            TEXT,
        ),
        (
            u.things
                .iter()
                .enumerate()
                .filter(|(i, t)| *i != own && t.is_crate() && inside(t))
                .count(),
            "crate inside",
            "crates inside",
            "is:crate",
            TEXT,
        ),
        (
            count(&|t| {
                t.is_sky()
                    && uri::is_absolute(&t.id)
                    && t.crates.iter().any(|k| u.crate_within(*k, c))
            }),
            "web identifier",
            "web identifiers",
            "is:identifier",
            TEXT,
        ),
        (state(FileState::Missing), "file is missing", "files are missing", "is:missing", WARN),
        (
            state(FileState::Undescribed),
            "file is not described",
            "files are not described",
            "is:undescribed",
            WARN,
        ),
    ];
    ui.add_space(4.0);
    for (n, one, many, query, colour) in lines {
        if n == 0 {
            continue;
        }
        let text = format!("{n} {}", if n == 1 { one } else { many });
        let label = egui::Label::new(RichText::new(text).color(colour.ui()))
            .selectable(false)
            .sense(Sense::click());
        let r = ui.add(label);
        if r.hovered() {
            ui.painter().hline(r.rect.x_range(), r.rect.max.y, Stroke::new(1.0, ACCENT.ui()));
        }
        if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            wish.query = Some(query.into());
        }
    }
    if !u.crates[c].checked {
        note(ui, "Only the metadata was opened, so missing files cannot be checked.", QUIET);
    }
    for p in &u.crates[c].profiles {
        ui.label(
            RichText::new(format!("Profile: {}", uri::same_key(p))).size(12.5).color(QUIET.ui()),
        );
    }
}

fn note(ui: &mut egui::Ui, text: &str, colour: Rgb) {
    ui.label(RichText::new(text).size(13.5).color(colour.ui()));
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(title).size(12.5).color(QUIET.ui()));
}

/// Shows a list a few items at a time.
fn listing(
    ui: &mut egui::Ui,
    memory: &mut Memory,
    key: (ThingId, String),
    n: usize,
    mut item: impl FnMut(&mut egui::Ui, usize),
) {
    const FEW: usize = 8;
    let all = memory.open_lists.entry(key).or_default();
    let shown = if *all || n <= FEW + 2 { n.min(1500) } else { FEW };
    for i in 0..shown {
        item(ui, i);
    }
    if shown < n || *all {
        let text = if *all { "Show fewer".into() } else { format!("Show all {n}") };
        let label = egui::Label::new(RichText::new(text).size(13.0).color(ACCENT.ui()));
        let label = ui.add(label.selectable(false).sense(Sense::click()));
        if label.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            *all = !*all;
        }
    }
}

fn facts(ui: &mut egui::Ui, u: &Universe, t: ThingId, memory: &mut Memory, wish: &mut Wish) {
    for p in &u.things[t].props {
        if matches!(p.name.as_str(), "hasPart" | "hasMember") {
            continue;
        }
        section(ui, &plain(&p.name));
        listing(ui, memory, (t, p.name.clone()), p.values.len(), |ui, i| match &p.values[i] {
            Value::Thing(o) => {
                if row(ui, u, *o, None) {
                    wish.select = Some(*o);
                }
            }
            Value::Text(s) => {
                ui.add(egui::Label::new(clip(s, 600)).wrap());
            }
            Value::Dangling(id) => {
                ui.add(egui::Label::new(RichText::new(id).monospace()).wrap());
                note(ui, "Nothing in the crate describes this.", QUIET);
            }
        });
    }
}

/// Links that point here, grouped by property.
fn used_by(ui: &mut egui::Ui, u: &Universe, t: ThingId, memory: &mut Memory, wish: &mut Wish) {
    let mut groups: Vec<(&str, Vec<ThingId>)> = Vec::new();
    for l in &u.things[t].inc {
        if matches!(l.prop.as_str(), "hasPart" | "hasMember") {
            continue;
        }
        match groups.iter_mut().find(|(p, _)| *p == l.prop) {
            Some((_, list)) => list.push(l.other),
            None => groups.push((&l.prop, vec![l.other])),
        }
    }
    for (prop, list) in groups {
        section(ui, &format!("{} of", plain(prop)));
        listing(ui, memory, (t, format!("{prop} of")), list.len(), |ui, i| {
            let o = list[i];
            let home = &u.things[u.crates[u.things[o].home].thing].name;
            let elsewhere = u.things[t].crates.len() > 1 && !u.things[o].is_crate();
            let note = elsewhere.then(|| format!("in {}", clip(home, 24)));
            if row(ui, u, o, note.as_deref()) {
                wish.select = Some(o);
            }
        });
    }
}

fn contents(ui: &mut egui::Ui, u: &Universe, t: ThingId, memory: &mut Memory, wish: &mut Wish) {
    let list = &u.things[t].children;
    if list.is_empty() {
        return;
    }
    section(ui, "contains");
    listing(ui, memory, (t, "contains".into()), list.len(), |ui, i| {
        let c = &u.things[list[i]];
        let files = c.children.len();
        let extra = match c.role {
            Role::File { state: FileState::Missing, .. } => Some("missing".to_string()),
            Role::File { state: FileState::Undescribed, .. } => Some("not described".to_string()),
            Role::File { .. } => c.size.map(bytes),
            _ if files == 1 => Some("1 item".into()),
            _ => Some(format!("{files} items")),
        };
        if row(ui, u, list[i], extra.as_deref()) {
            wish.select = Some(list[i]);
        }
    });
}

fn preview(ui: &mut egui::Ui, u: &Universe, t: ThingId, memory: &mut Memory) {
    if memory.preview.as_ref().is_none_or(|(p, _)| *p != t) {
        memory.preview = Some((t, u.preview(t, 1400)));
    }
    let Some((_, Some(text))) = &memory.preview else { return };
    section(ui, "how it starts");
    let start = text.lines().take(14).map(|l| clip(l, 200)).collect::<Vec<_>>().join("\n");
    egui::Frame::new()
        .fill(INK.ui())
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::same(9))
        .show(ui, |ui| {
            egui::ScrollArea::horizontal().id_salt("preview").show(ui, |ui| {
                let label = egui::Label::new(RichText::new(start).monospace().size(12.0));
                ui.add(label.wrap_mode(egui::TextWrapMode::Extend));
            });
        });
}

pub fn bytes(n: u64) -> String {
    let units = ["bytes", "kB", "MB", "GB", "TB", "PB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 999.5 && i + 1 < units.len() {
        v /= 1000.0;
        i += 1;
    }
    if i == 0 || v >= 99.5 {
        format!("{v:.0} {}", units[i])
    } else {
        format!("{v:.1} {}", units[i])
    }
}

/// Bottom left: what the shapes mean. Clicking one finds all of that type.
/// Returns the height of its top edge.
fn key(ctx: &egui::Context, space: &Space, mind: &Mind, wish: &mut Wish, free: egui::Rect) -> f32 {
    let counts = families(space);
    if counts.is_empty() {
        return free.max.y;
    }
    // In a narrow space the key goes above the buttons, not beside them.
    let low = if free.width() < 470.0 { 84.0 } else { 12.0 };
    egui::Area::new(Id::new("key"))
        .pivot(Align2::LEFT_BOTTOM)
        .fixed_pos(pos2(free.min.x + 14.0, free.max.y - low))
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            for f in Family::ALL {
                let Some(n) = counts.get(&f) else { continue };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 7.0;
                    draw_mark(ui, Some(f), palette::family(f), false, false);
                    let word = match f {
                        Family::Data => "data file",
                        Family::Code => "code file",
                        Family::Image => "media file",
                        Family::Document => "document",
                        Family::Archive => "archive",
                        Family::Other => "is:file",
                    };
                    let query =
                        if f == Family::Other { word.into() } else { format!("type:\"{word}\"") };
                    let on = mind.query == query;
                    let c = if on { ACCENT } else { TEXT };
                    let label = egui::Label::new(
                        RichText::new(format!("{} {n}", f.title())).size(13.0).color(c.ui()),
                    );
                    let label = ui.add(label.selectable(false).sense(Sense::click()));
                    if label.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        wish.query = Some(if on { String::new() } else { query });
                    }
                });
            }
        })
        .response
        .rect
        .min
        .y
}

/// Bottom right of the free area: things you can switch on and off.
fn controls(ctx: &egui::Context, mind: &mut Mind, free: egui::Rect) {
    egui::Area::new(Id::new("controls"))
        .pivot(Align2::RIGHT_BOTTOM)
        .fixed_pos(pos2(free.max.x - 12.0, free.max.y - 12.0))
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            let toggle = |ui: &mut egui::Ui, on: &mut bool, yes: &str, no: &str, tip: &str| {
                let text = RichText::new(if *on { yes } else { no }).size(13.0);
                if ui.button(text).on_hover_text(tip).clicked() {
                    *on = !*on;
                }
            };
            let view = |ui: &mut egui::Ui, mind: &mut Mind| {
                let tip = "Stop or start the movement (Space)";
                toggle(ui, &mut mind.moving, "Pause", "Play", tip);
                toggle(ui, &mut mind.labels, "Hide names", "Show names", "Names on the map (L)");
                toggle(ui, &mut mind.help, "Close help", "Help", "How to get around (?)");
            };
            let panels = |ui: &mut egui::Ui, mind: &mut Mind| {
                let tip = "The metadata file as it is written (D)";
                let mut raw = mind.raw;
                toggle(ui, &mut raw, "Hide file", "Developer view", tip);
                if raw != mind.raw {
                    mind.show_raw(raw);
                }
                let tip = "The panel on the right (I)";
                toggle(ui, &mut mind.panel, "Hide details", "Show details", tip);
            };
            // Two rows if there is not enough room beside the key.
            if free.width() < 600.0 {
                ui.horizontal(|ui| panels(ui, mind));
                ui.horizontal(|ui| view(ui, mind));
            } else {
                ui.horizontal(|ui| {
                    panels(ui, mind);
                    view(ui, mind);
                });
            }
        });
}

/// Bottom middle: choosing a connection, and the connection written out as a sentence.
fn story(
    ctx: &egui::Context,
    space: &Space,
    mind: &mut Mind,
    wish: &mut Wish,
    free: egui::Rect,
    low: f32,
) {
    if mind.connect_from.is_none() && mind.path.is_empty() {
        return;
    }
    let u = &space.u;
    egui::Area::new(Id::new("story"))
        .pivot(Align2::CENTER_BOTTOM)
        .order(Order::Foreground)
        .fixed_pos(pos2(free.center().x, low))
        .show(ctx, |ui| {
            plate().inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
                ui.set_max_width((free.width() - 60.0).min(720.0));
                if let Some(from) = mind.connect_from {
                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "Click something to connect to {}, or pick it from the search.",
                            clip(&u.things[from].name, 40)
                        ));
                        if ui.button("Cancel").clicked() {
                            mind.connect_from = None;
                        }
                    });
                    return;
                }
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
                    for (i, &t) in mind.path.iter().enumerate() {
                        if i > 0 {
                            let before = mind.path[i - 1];
                            let (word, onward) = match u.joined_by(before, t) {
                                Some((prop, onward)) => (plain(prop), onward),
                                None if u.things[t].parent == Some(before) => {
                                    ("contains".into(), true)
                                }
                                None => ("is inside".into(), true),
                            };
                            if !onward {
                                arrow(ui, false);
                            }
                            ui.label(RichText::new(word).size(13.0).color(ACCENT.ui()));
                            if onward {
                                arrow(ui, true);
                            }
                        }
                        mark(ui, &u.things[t]);
                        let name =
                            RichText::new(clip(&u.things[t].name, 40)).family(bold()).size(14.0);
                        let label =
                            ui.add(egui::Label::new(name).selectable(false).sense(Sense::click()));
                        if label.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            wish.select = Some(t);
                        }
                    }
                });
            });
        });
}

fn help(ctx: &egui::Context, mind: &mut Mind, free: egui::Rect) {
    let lines: [(&str, &str); 16] = [
        ("Click", "select something and show its links"),
        ("Double-click", "fly to it, or into a crate"),
        ("Scroll or pinch", "zoom towards whatever is under the pointer"),
        ("Drag", "turn the view"),
        ("Esc", "undo the last step, then climb out"),
        ("Backspace", "climb out one level"),
        ("/", "search"),
        ("G", "gather the matches in front of you"),
        ("C", "connect the selected thing to another"),
        ("Space", "stop or start the movement"),
        ("L", "show or hide names"),
        ("I", "show or hide the details"),
        ("D", "show or hide the developer view"),
        ("W", "find crates on WorkflowHub"),
        ("Cmd O", "open a crate folder"),
        ("Cmd R", "read the same crate again"),
    ];
    let mut open = true;
    egui::Window::new("Getting around")
        .order(Order::Foreground)
        .collapsible(false)
        .resizable(false)
        .open(&mut open)
        .frame(plate().inner_margin(Margin::symmetric(18, 12)))
        .anchor(Align2::CENTER_CENTER, vec2((mind.left_width - mind.panel_width) / 2.0, 0.0))
        .max_height(free.height() - 80.0)
        .show(ctx, |ui| {
            egui::Grid::new("keys").num_columns(2).spacing(vec2(18.0, 7.0)).show(ui, |ui| {
                for (key, what) in lines {
                    ui.label(RichText::new(key).family(bold()).color(ACCENT.ui()));
                    ui.label(what);
                    ui.end_row();
                }
            });
            ui.add_space(6.0);
            ui.set_max_width(430.0);
            ui.label(
                RichText::new(
                    "Stars are crates, planets are datasets and the small bodies around them are \
                     files. A bubble is a crate inside a crate. People, licences, articles and other \
                     identifiers are in the sky above, always in the same order.",
                )
                .color(QUIET.ui()),
            );
        });
    mind.help = open;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Sky;

    #[test]
    fn words() {
        assert_eq!(plain("datePublished"), "date published");
        assert_eq!(plain("schema:encodingFormat"), "encoding format");
        assert_eq!(bytes(999), "999 bytes");
        assert_eq!(bytes(1_234_567), "1.2 MB");
        assert_eq!(clip("abcdef", 4), "abc…");
        assert_eq!(short("https://example.org/a/long/one", 8), "…ong/one");
        assert!(Sky::ALL.iter().all(|s| s.title().len() < 22));
    }
}
