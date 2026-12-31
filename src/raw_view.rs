//! The developer view: the metadata file as it is written, joined to the 3D view in both
//! directions. It only reads the file.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

use bevy_egui::egui::{
    self, Align, Color32, ComboBox, CornerRadius, FontFamily, FontId, Id, Margin, Pos2, Rect,
    RichText, Sense, Stroke, TextFormat, pos2, text::LayoutJob, vec2,
};
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};

use crate::{
    hud::{clip, mark, plain, point_at},
    model::{Family, FileState, Raw, Role, ThingId, Universe, uri},
    palette::{self, ACCENT, EDGE, INK, PANEL, QUIET, Rgb, TEXT},
    state::{Mind, Space},
};

pub const NARROWEST: f32 = 300.0;
const ROW: f32 = 17.0;
const TEXT_SIZE: f32 = 12.5;
/// Width of the strip that shows where things are in the whole file.
const STRIP: f32 = 12.0;

const KEY: Rgb = Rgb(143, 172, 190);
const PUNCTUATION: Rgb = Rgb(104, 120, 130);
const STRING: Rgb = Rgb(212, 209, 199);

/// Part of a line that fits across the panel.
struct Row {
    line: usize,
    span: Range<usize>,
    /// Spaces to put before a row that carries on from the one above.
    hang: usize,
}

#[derive(Default)]
pub struct RawView {
    raws: HashMap<usize, Raw>,
    /// The crate whose file is on show.
    shown: usize,
    /// Where we were, and what was selected, in the last frame.
    here: Option<usize>,
    subject: Option<ThingId>,
    /// Entities to mark for a folder that is not in the file itself.
    group: HashSet<usize>,
    rows: Vec<Row>,
    /// The crate and the number of columns that `rows` was made for.
    rows_for: Option<(usize, usize)>,
    /// Text to scroll to.
    go_to: Option<Range<usize>>,
    /// Which of the references was last stepped to.
    step: Option<usize>,
}

/// The right edge of a panel on the left, which can be dragged to make the panel wider.
pub fn drag_edge(ui: &mut egui::Ui, id: &str, window: Rect, width: f32, mind: &mut Mind) {
    let edge = Rect::from_min_max(
        pos2(window.min.x + width - 4.0, window.min.y),
        pos2(window.min.x + width + 4.0, window.max.y),
    );
    let edge = ui.interact(edge, Id::new(id), Sense::drag());
    if edge.hovered() || edge.dragged() {
        let line = Stroke::new(2.0, ACCENT.ui());
        ui.painter().vline(window.min.x + width, window.y_range(), line);
    }
    if edge.dragged() {
        // Start from the width on screen, which may be less than what was asked for.
        mind.raw_width = width + edge.drag_delta().x;
    }
    edge.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
}

/// What the person asked for by clicking in the text.
#[derive(Default)]
pub struct Asked {
    pub select: Option<ThingId>,
    pub fly: Option<ThingId>,
}

impl RawView {
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        space: &Space,
        mind: &mut Mind,
        window: Rect,
    ) -> Asked {
        let mut asked = Asked::default();
        self.follow(space, mind);
        let width = mind.left_width;
        egui::Area::new(Id::new("raw")).fixed_pos(window.min).show(ctx, |ui| {
            egui::Frame::new()
                .fill(PANEL.ui())
                .stroke(Stroke::new(1.0, EDGE.ui()))
                .inner_margin(Margin { left: 12, right: 0, top: 12, bottom: 0 })
                .show(ui, |ui| {
                    ui.set_width(width - 12.0);
                    ui.set_height(window.height() - 12.0);
                    ui.scope(|ui| {
                        ui.set_max_width(width - 26.0);
                        self.heading(ui, space);
                    });
                    let foot = 50.0;
                    let tall = ui.available_height() - foot;
                    let pointed = self.text(ui, space, mind, tall, &mut asked);
                    let raw = &self.raws[&self.shown];
                    let words = match pointed {
                        Some(byte) => explain(&space.u, raw, self.shown, byte),
                        None => "Point at a line to see what it stands for in the view. Click to \
                                 select it."
                            .to_string(),
                    };
                    ui.add_space(4.0);
                    ui.scope(|ui| {
                        ui.set_max_width(width - 26.0);
                        ui.label(RichText::new(clip(&words, 190)).size(12.5).color(QUIET.ui()));
                    });
                });
            drag_edge(ui, "raw-edge", window, width, mind);
        });
        asked
    }

    /// Forgets everything. Used when another crate is opened.
    pub fn reset(&mut self) {
        *self = RawView::default();
    }

    fn load(&mut self, u: &Universe, c: usize) -> &Raw {
        self.raws.entry(c).or_insert_with(|| u.raw(c))
    }

    /// Keeps the file and the place in it in step with the 3D view.
    fn follow(&mut self, space: &Space, mind: &Mind) {
        let u = &space.u;
        let here = space.here();
        let subject = mind.selected.unwrap_or(space.focus);
        let moved = self.here != Some(here);
        let changed = self.subject != Some(subject);
        self.here = Some(here);
        if moved || changed {
            let files = u.files_with(subject);
            // Going into a crate shows its own file. Otherwise stay in the same file if it
            // mentions what was selected.
            let best = if files.contains(&here) && (moved || !files.contains(&self.shown)) {
                here
            } else if files.contains(&self.shown) {
                self.shown
            } else {
                files.first().copied().unwrap_or(here)
            };
            if best != self.shown || changed {
                self.shown = best;
                self.look_at(u, subject);
            }
        }
        self.load(u, self.shown);
    }

    /// Finds a thing in the file on show and scrolls to it.
    fn look_at(&mut self, u: &Universe, t: ThingId) {
        self.subject = Some(t);
        self.step = None;
        self.group.clear();
        let raw = self.load(u, self.shown);
        let mut place = raw.block_of(t).map(|b| raw.blocks[b].span.clone());
        // Without an entity of its own, go to the first place that mentions it.
        place = place.or_else(|| raw.references(t).next().map(|m| m.span.clone()));
        let mut group = HashSet::new();
        if place.is_none() && u.things[t].is_container() {
            for (i, b) in raw.blocks.iter().enumerate() {
                if b.thing.is_some_and(|o| u.trail(o).contains(&t)) {
                    group.insert(i);
                }
            }
            place = group.iter().min().map(|b| raw.blocks[*b].span.clone());
        }
        // A file that nothing mentions should be listed by the dataset that holds it, so show that.
        if place.is_none()
            && let Some(b) = u.trail(t).iter().rev().find_map(|up| raw.block_of(*up))
        {
            place = Some(raw.blocks[b].span.clone());
            group.insert(b);
        }
        self.group = group;
        self.go_to = place;
    }

    fn heading(&mut self, ui: &mut egui::Ui, space: &Space) {
        let u = &space.u;
        let t = self.subject.unwrap_or(space.focus);
        let thing = &u.things[t];
        let file = |c: usize| &u.things[u.crates[c].thing].name;
        ui.horizontal(|ui| {
            let name = &u.crates[self.shown].document.name;
            ui.label(RichText::new(name).monospace().size(13.0));
            if u.crates.len() > 1 {
                let mut want = self.shown;
                ComboBox::from_id_salt("raw-file")
                    .selected_text(RichText::new(clip(file(self.shown), 20)).size(12.5))
                    .width(130.0)
                    .show_ui(ui, |ui| {
                        for c in 0..u.crates.len() {
                            let deep = u.trail(u.crates[c].thing).len() - 1;
                            let text = format!("{}{}", "   ".repeat(deep), clip(file(c), 40));
                            ui.selectable_value(&mut want, c, text);
                        }
                    })
                    .response
                    .on_hover_text("Each crate has a metadata file of its own");
                if want != self.shown {
                    self.shown = want;
                    self.look_at(u, t);
                    // Something that this file never mentions gives way to the crate itself.
                    if self.go_to.is_none() {
                        self.go_to = Some(0..1);
                    }
                }
            }
        });

        let raw = &self.raws[&self.shown];
        let line = |byte: usize| raw.line_of(byte) + 1;
        let block = raw.block_of(t).map(|b| raw.blocks[b].span.clone());
        let uses: Vec<Range<usize>> = raw.references(t).map(|m| m.span.clone()).collect();
        let mut go = None;
        let mut step = self.step;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            mark(ui, thing);
            let name = RichText::new(clip(&thing.name, 34)).size(14.0);
            ui.label(name.family(FontFamily::Name("bold".into())));
        });
        if block.is_none() && uses.is_empty() {
            ui.label(RichText::new(absent(u, t, self.group.len())).size(12.5).color(QUIET.ui()));
            if matches!(thing.role, Role::File { state: FileState::Undescribed, .. })
                && ui.button("Copy an entity for it").clicked()
            {
                ui.ctx().copy_text(example(&thing.id, thing.size));
            }
        } else {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.spacing_mut().button_padding = vec2(6.0, 2.0);
                let small = |text: &str| RichText::new(text).size(12.5);
                match &block {
                    Some(b) => {
                        let button = ui.button(small(&format!("Line {}", line(b.start))));
                        if button.on_hover_text("Go to where it is described").clicked() {
                            go = Some(b.clone());
                            step = None;
                        }
                    }
                    None => {
                        ui.label(small("Not described").color(QUIET.ui()));
                    }
                }
                let n = uses.len();
                if n > 0 {
                    let text = match step {
                        Some(i) => format!("Use {} of {n}", i + 1),
                        None if n == 1 => "Used once".into(),
                        None => format!("Used {n} times"),
                    };
                    ui.label(small(&text).color(QUIET.ui()));
                    if ui.button(small("Previous")).clicked() {
                        step = Some(step.map_or(n - 1, |i| (i + n - 1) % n));
                    }
                    if ui.button(small("Next")).clicked() {
                        step = Some(step.map_or(0, |i| (i + 1) % n));
                    }
                }
                if let Some(b) = &block {
                    let copy = ui.button(small("Copy"));
                    if copy.on_hover_text("Copy this entity as it is written").clicked() {
                        ui.ctx().copy_text(raw.text[b.clone()].to_string());
                    }
                }
            });
        }
        if step != self.step
            && let Some(i) = step
        {
            go = Some(uses[i].clone());
        }
        let tidied = raw.tidied;
        self.step = step;
        if go.is_some() {
            self.go_to = go;
        }

        // The same thing can be in more than one file.
        let others: Vec<usize> = u
            .files_with(t)
            .into_iter()
            .filter(|c| *c != self.shown && self.load(u, *c).found.contains_key(&t))
            .collect();
        if !others.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new("Also in the file of").size(12.5).color(QUIET.ui()));
                for c in others {
                    let text = RichText::new(clip(file(c), 30)).size(12.5).color(ACCENT.ui());
                    let label = egui::Label::new(text).selectable(false).sense(Sense::click());
                    let label = ui.add(label).on_hover_cursor(egui::CursorIcon::PointingHand);
                    if label.clicked() {
                        self.shown = c;
                        self.look_at(u, t);
                    }
                }
            });
        }
        if tidied {
            let text = "The file is all on one line, so line breaks were added here to make it \
                        readable.";
            ui.label(RichText::new(text).size(12.5).color(QUIET.ui()));
        }
        ui.add_space(4.0);
    }

    /// The text itself. Returns the position under the pointer.
    fn text(
        &mut self,
        ui: &mut egui::Ui,
        space: &Space,
        mind: &Mind,
        tall: f32,
        asked: &mut Asked,
    ) -> Option<usize> {
        let u = &space.u;
        let subject = self.subject.unwrap_or(space.focus);
        // The file on show may just have been changed by the heading.
        self.load(u, self.shown);
        let raw = &self.raws[&self.shown];
        let font = FontId::new(TEXT_SIZE, FontFamily::Monospace);
        let glyph = ui.ctx().fonts_mut(|f| f.glyph_width(&font, '0')).max(1.0);
        let digits = raw.lines.len().to_string().len().max(2);
        let gutter = digits as f32 * glyph + 14.0;
        let wide = ui.available_width() - STRIP;
        let columns = (((wide - gutter - 12.0) / glyph) as usize).max(16);
        if self.rows_for != Some((self.shown, columns)) {
            // Keep the same text in view when the width changes.
            self.rows = wrap(raw, columns);
            self.rows_for = Some((self.shown, columns));
        }
        let rows = &self.rows;
        let row_of = |byte: usize| rows.partition_point(|r| r.span.start <= byte).saturating_sub(1);

        let own = raw.block_of(subject);
        let hits: HashSet<ThingId> = if mind.searching() {
            mind.hits.iter().map(|h| h.thing).collect()
        } else {
            HashSet::new()
        };
        let hue = palette::thing(&u.things[subject]);
        let mut pointed = None;
        let top = ui.cursor().min;
        let area = Rect::from_min_size(top, vec2(wide, tall));
        let scrolled = ui
            .allocate_ui(vec2(wide, tall), |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(("raw-text", self.shown))
                    .auto_shrink([false, false])
                    .show_viewport(ui, |ui, view| {
                        ui.set_width(wide);
                        ui.set_height(rows.len() as f32 * ROW + 8.0);
                        let start = ui.min_rect().min;
                        let y = |row: usize| start.y + row as f32 * ROW;
                        if let Some(span) = self.go_to.take() {
                            let (a, b) = (row_of(span.start), row_of(span.end.max(1) - 1));
                            // Show the whole entity if it fits, or its beginning if not.
                            let most = ((view.height() / ROW * 0.6) as usize).max(1);
                            let goal = Rect::from_min_max(
                                pos2(start.x, y(a.saturating_sub(2))),
                                pos2(start.x + 1.0, y(b.min(a + most) + 2)),
                            );
                            let seen = view.translate(start.to_vec2());
                            if seen.min.y > goal.min.y || seen.max.y < goal.max.y {
                                ui.scroll_to_rect(goal, Some(Align::Center));
                            }
                        }
                        let first = (view.min.y / ROW).max(0.0) as usize;
                        let last = ((view.max.y / ROW) as usize + 1).min(rows.len());
                        let body = ui.interact(area, Id::new("raw-body"), Sense::click());
                        let pointer = body.hover_pos();
                        let text_x = start.x + gutter + 4.0;

                        for (i, row) in rows.iter().enumerate().take(last).skip(first) {
                            let line_box =
                                Rect::from_min_size(pos2(start.x, y(i)), vec2(wide - 6.0, ROW));
                            let over = pointer.filter(|p| line_box.y_range().contains(p.y));
                            let job = lay_out(u, raw, row, mind, subject, over.is_some(), &font);
                            let galley = ui.painter().layout_job(job);
                            let origin = pos2(text_x, line_box.min.y + 1.0);
                            // What the row belongs to, judged by its first character.
                            let text = &raw.text[row.span.clone()];
                            let lead = text.len() - text.trim_start().len();
                            let at = row.span.start + lead;
                            let block = raw.block_at(at);
                            let holds = |b: usize| {
                                let span = &raw.blocks[b].span;
                                span.start < row.span.end && row.span.start < span.end
                            };

                            let tint = |c: Rgb, strength: f32, bar: bool| {
                                let from = pos2(start.x + gutter - 2.0, line_box.min.y);
                                let area = Rect::from_min_max(from, line_box.max);
                                ui.painter().rect_filled(
                                    area,
                                    CornerRadius::ZERO,
                                    c.ui_a(strength),
                                );
                                if bar {
                                    let bar = Rect::from_min_size(from, vec2(3.0, ROW));
                                    ui.painter().rect_filled(bar, CornerRadius::ZERO, c.ui());
                                }
                            };
                            let thing = block.and_then(|b| raw.blocks[b].thing);
                            if own.is_some_and(holds) {
                                tint(hue, 0.13, true);
                            } else if block.is_some_and(|b| self.group.contains(&b)) {
                                tint(hue, 0.08, true);
                            } else if thing.is_some_and(|t| hits.contains(&t)) {
                                tint(ACCENT, 0.07, true);
                            }
                            // Whatever is under the pointer in the 3D view.
                            if mind.hovered.is_some()
                                && thing == mind.hovered
                                && thing != Some(subject)
                            {
                                let c = palette::thing(&u.things[thing.unwrap_or(subject)]);
                                tint(c, 0.10, false);
                            }

                            if row.hang == 0 {
                                ui.painter().text(
                                    pos2(start.x + gutter - 9.0, line_box.center().y),
                                    egui::Align2::RIGHT_CENTER,
                                    row.line + 1,
                                    FontId::new(11.0, FontFamily::Monospace),
                                    PUNCTUATION.ui(),
                                );
                            }
                            if let Some(p) = over {
                                let byte = byte_under(raw, row, &galley, p, origin).unwrap_or(at);
                                pointed = Some(byte);
                                let hit = raw.mark_at(byte);
                                let target = hit.map(|m| m.thing).or(thing);
                                if let Some(t) = target {
                                    point_at(ui.ctx(), t);
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                    if body.clicked() {
                                        asked.select = Some(t);
                                        // A click on an entity stays put. A click on a reference
                                        // goes to where that thing is described.
                                        if hit.is_none_or(|m| m.prop.is_none()) {
                                            self.subject = Some(t);
                                            self.step = None;
                                            self.group.clear();
                                        }
                                    }
                                    if body.double_clicked() {
                                        asked.fly = Some(t);
                                    }
                                }
                            }
                            ui.painter().galley(origin, galley, STRING.ui());
                        }
                    })
                    .state
                    .offset
                    .y
            })
            .inner;

        // The strip: where the selection and the search results are in the whole file.
        let strip = Rect::from_min_size(pos2(top.x + wide, top.y), vec2(STRIP, tall));
        let whole = rows.len().max(1) as f32;
        let place = |byte: usize| strip.min.y + row_of(byte) as f32 / whole * strip.height();
        let painter = ui.painter_at(strip);
        painter.rect_filled(strip, CornerRadius::ZERO, INK.ui());
        let seen = tall / ROW / whole;
        if seen < 1.0 {
            let from = strip.min.y + scrolled / ROW / whole * strip.height();
            let window = Rect::from_min_size(
                pos2(strip.min.x, from),
                vec2(STRIP, (seen * strip.height()).max(6.0)),
            );
            painter.rect_filled(window, CornerRadius::ZERO, EDGE.ui_a(0.8));
        }
        let tick = |y: f32, thick: f32, c: Color32| {
            let r = Rect::from_min_size(pos2(strip.min.x + 2.0, y), vec2(STRIP - 4.0, thick));
            painter.rect_filled(r, CornerRadius::ZERO, c);
        };
        for b in raw.blocks.iter().filter(|b| b.thing.is_some_and(|t| hits.contains(&t))).take(3000)
        {
            tick(place(b.span.start), 1.5, ACCENT.ui_a(0.8));
        }
        for b in &self.group {
            tick(place(raw.blocks[*b].span.start), 1.5, hue.ui_a(0.75));
        }
        for m in raw.references(subject).take(3000) {
            tick(place(m.span.start), 1.5, hue.ui_a(0.75));
        }
        if let Some(b) = own {
            tick(place(raw.blocks[b].span.start), 4.0, hue.ui());
        }
        let grab = ui.interact(strip, Id::new("raw-strip"), Sense::click_and_drag());
        if (grab.clicked() || grab.dragged())
            && let Some(p) = grab.interact_pointer_pos()
        {
            let part = ((p.y - strip.min.y) / strip.height()).clamp(0.0, 1.0);
            let row = ((part * whole) as usize).min(rows.len().saturating_sub(1));
            if let Some(r) = rows.get(row) {
                self.go_to = Some(r.span.clone());
            }
        }
        // The strip was placed by hand, so step past both.
        ui.advance_cursor_after_rect(Rect::from_min_size(top, vec2(wide + STRIP, tall)));
        pointed
    }
}

/// Splits lines that are too long for the panel, at a space if there is one near the end.
fn wrap(raw: &Raw, columns: usize) -> Vec<Row> {
    let mut rows = Vec::with_capacity(raw.lines.len());
    for line in 0..raw.lines.len() {
        let span = raw.line(line);
        let text = &raw.text[span.clone()];
        let lead: usize = text.chars().take_while(|c| c.is_whitespace()).map(cells).sum();
        // Later rows start a little further in than the first.
        let hang = (lead + 2).min(columns / 2);
        let (mut start, mut used, mut space) = (0, 0, None);
        let mut first = true;
        for (at, c) in text.char_indices() {
            if used + cells(c) > columns {
                let end = match space {
                    Some(s) if s > start => s,
                    _ => at,
                };
                rows.push(Row {
                    line,
                    span: span.start + start..span.start + end,
                    hang: if first { 0 } else { hang },
                });
                first = false;
                start = end;
                used = hang + text[start..at].chars().map(cells).sum::<usize>();
                space = None;
            }
            used += cells(c);
            if (c == ' ' || c == ',' || c == '/') && used > columns * 2 / 3 {
                space = Some(at + c.len_utf8());
            }
        }
        rows.push(Row {
            line,
            span: span.start + start..span.end,
            hang: if first { 0 } else { hang },
        });
    }
    rows
}

/// How many columns a character takes up.
fn cells(c: char) -> usize {
    match c as u32 {
        9 => 4,
        // Chinese, Japanese and Korean characters are about twice as wide.
        0x1100..=0x115f | 0x2e80..=0xa4cf | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xff00..=0xff60 => {
            2
        }
        _ => 1,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Key,
    Text,
    Value,
    Punctuation,
}

/// Splits one line of JSON into coloured parts. A JSON string cannot run over a line break, so
/// each line can be read on its own.
fn parts(line: &str) -> Vec<(Range<usize>, Kind)> {
    let bytes = line.as_bytes();
    let mut out: Vec<(Range<usize>, Kind)> = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let start = at;
        let kind = match bytes[at] {
            b'"' => {
                at += 1;
                while at < bytes.len() {
                    match bytes[at] {
                        b'\\' => at += 2,
                        b'"' => {
                            at += 1;
                            break;
                        }
                        _ => at += 1,
                    }
                }
                at = at.min(bytes.len());
                let next = line[at..].trim_start().bytes().next();
                if next == Some(b':') { Kind::Key } else { Kind::Text }
            }
            b if b.is_ascii_alphanumeric() || b == b'-' => {
                while at < bytes.len()
                    && (bytes[at].is_ascii_alphanumeric() || b"+-.".contains(&bytes[at]))
                {
                    at += 1;
                }
                Kind::Value
            }
            _ => {
                while at < bytes.len()
                    && bytes[at] != b'"'
                    && bytes[at] != b'-'
                    && !bytes[at].is_ascii_alphanumeric()
                {
                    at += 1;
                }
                Kind::Punctuation
            }
        };
        out.push((start..at, kind));
    }
    out
}

/// Colours one row.
fn lay_out(
    u: &Universe,
    raw: &Raw,
    row: &Row,
    mind: &Mind,
    subject: ThingId,
    over: bool,
    font: &FontId,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    if row.hang > 0 {
        let plain = TextFormat::simple(font.clone(), PUNCTUATION.ui());
        job.append(&" ".repeat(row.hang), 0.0, plain);
    }
    let line = raw.line(row.line);
    let marks = raw.marks_in(&line);
    for (part, kind) in parts(&raw.text[line.clone()]) {
        let whole = line.start + part.start..line.start + part.end;
        let (from, to) = (whole.start.max(row.span.start), whole.end.min(row.span.end));
        if from >= to {
            continue;
        }
        let mut format = TextFormat::simple(
            font.clone(),
            match kind {
                Kind::Key => KEY.ui(),
                Kind::Text => STRING.ui(),
                Kind::Value => palette::family(Family::Archive).ui(),
                Kind::Punctuation => PUNCTUATION.ui(),
            },
        );
        let mark = marks.iter().find(|m| m.span == whole).filter(|_| kind == Kind::Text);
        if let Some(m) = mark {
            let hue = palette::thing(&u.things[m.thing]);
            format.color = hue.ui();
            let owner = m.block.and_then(|b| raw.blocks[b].thing);
            let step = m.prop.is_some()
                && mind.path.windows(2).any(|p| {
                    let ends = (owner, Some(m.thing));
                    ends == (Some(p[0]), Some(p[1])) || ends == (Some(p[1]), Some(p[0]))
                });
            if step {
                // This reference is one step of the connection on show.
                format.background = ACCENT.ui();
                format.color = INK.ui();
            } else if m.thing == subject {
                format.background = hue.ui_a(0.30);
                format.color = TEXT.ui();
            }
            if over || mind.hovered == Some(m.thing) {
                format.underline = Stroke::new(1.0, hue.ui());
            }
        }
        job.append(&raw.text[from..to], 0.0, format);
    }
    job
}

/// The position in the file of the character under the pointer.
fn byte_under(
    raw: &Raw,
    row: &Row,
    galley: &egui::Galley,
    pointer: Pos2,
    origin: Pos2,
) -> Option<usize> {
    let x = pointer.x - origin.x;
    if x < 0.0 || x > galley.size().x {
        return None;
    }
    // The cursor goes to the nearest gap between characters, so aim half a character back.
    let index: usize =
        galley.cursor_from_pos(vec2((x - TEXT_SIZE * 0.28).max(0.0), 4.0)).index.into();
    let index = index.checked_sub(row.hang)?;
    let text = &raw.text[row.span.clone()];
    text.char_indices().nth(index).map(|(b, _)| row.span.start + b)
}

/// Why something in the view is not in the file.
fn absent(u: &Universe, t: ThingId, group: usize) -> String {
    match u.things[t].role {
        Role::File { state: FileState::Undescribed, .. } => {
            let holder = u.trail(t).into_iter().rev().skip(1).find(|up| u.things[*up].described);
            let holder = holder.map_or("the root", |up| u.things[up].name.as_str());
            format!(
                "This file is in the crate's folder, but the metadata never mentions it. To \
                 describe it, add an entity for it and list that under the hasPart of {}, which \
                 is marked.",
                clip(holder, 40)
            )
        }
        Role::Folder { implied: true } => {
            let what = if u.things[t].path.is_some() {
                "The view made this folder from file paths. It has no entity here."
            } else {
                "The view made this group. It has no entity here."
            };
            match group {
                0 => format!("{what} None of the files in it are described either."),
                1 => format!("{what} The entity inside it is marked."),
                n => format!("{what} The {n} entities inside it are marked."),
            }
        }
        _ => "This file does not mention it.".into(),
    }
}

/// Characters that cannot be written as they are in an `@id`.
const ESCAPE: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'[')
    .add(b'\\')
    .add(b']')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}');

/// A starting point for describing a file.
fn example(path: &str, size: Option<u64>) -> String {
    let mut entity = serde_json::Map::new();
    let mut put = |key: &str, value: String| entity.insert(key.into(), value.into());
    put("@id", utf8_percent_encode(path, ESCAPE).to_string());
    put("@type", "File".into());
    put("name", uri::last_segment(path).into());
    if let Some(size) = size {
        put("contentSize", size.to_string());
    }
    serde_json::to_string_pretty(&entity).unwrap_or_default()
}

/// Says in plain words what a place in the file means.
fn explain(u: &Universe, raw: &Raw, c: usize, byte: usize) -> String {
    let line = raw.line(raw.line_of(byte));
    let key = parts(&raw.text[line.clone()])
        .into_iter()
        .rfind(|(part, kind)| *kind == Kind::Key && line.start + part.start <= byte)
        .map(|(part, _)| {
            raw.text[line.start + part.start + 1..line.start + part.end - 1].to_string()
        });
    let key = key.as_deref();
    if let Some(m) = raw.mark_at(byte)
        && let Some(prop) = &m.prop
    {
        let other = &u.things[m.thing];
        let place = match raw.block_of(m.thing) {
            Some(b) => format!("described on line {}", raw.line_of(raw.blocks[b].span.start) + 1),
            None => "which has no entity of its own here".into(),
        };
        let link = format!("{} ({}), {place}", other.name, other.kind());
        return if matches!(prop.as_str(), "hasPart" | "hasMember") {
            format!("{prop} puts this inside: {link}.")
        } else {
            format!("{} links to {link}.", plain(prop))
        };
    }
    let Some(block) = raw.block_at(byte) else {
        return match key {
            Some("@graph") => {
                "The @graph is the list of everything that the crate describes.".into()
            }
            _ => "The @context says what the property names mean.".into(),
        };
    };
    let what = match raw.blocks[block].thing {
        None => {
            "The metadata descriptor. It is about this file, and names the root of the crate and \
             the version of RO-Crate."
                .to_string()
        }
        Some(t) if t == u.crates[c].thing => {
            format!("{}, the root of this crate. It is the star in the middle.", u.things[t].name)
        }
        Some(t) => format!("{} ({}).", u.things[t].name, u.things[t].kind()),
    };
    let more = match key {
        Some("@id") => "The @id is what other entities use to refer to it.",
        Some("@type") => "The @type says what kind of thing it is, and decides how it is drawn.",
        Some("hasPart") => "hasPart lists what is inside it.",
        Some("conformsTo") => "conformsTo names the specification or profile that it follows.",
        Some("about") => "about points to the root of the crate.",
        _ => "",
    };
    format!("{what} {more}").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_split_into_parts() {
        let line = r#"  "size": -12.5e3, "note": "a \"b\": c", "ok": true"#;
        let parts = parts(line);
        assert_eq!(parts.iter().map(|(r, _)| &line[r.clone()]).collect::<String>(), line);
        let of = |k: Kind| -> Vec<&str> {
            parts.iter().filter(|p| p.1 == k).map(|p| &line[p.0.clone()]).collect()
        };
        assert_eq!(of(Kind::Key), [r#""size""#, r#""note""#, r#""ok""#]);
        assert_eq!(of(Kind::Text), [r#""a \"b\": c""#]);
        assert_eq!(of(Kind::Value), ["-12.5e3", "true"]);
    }

    #[test]
    fn long_lines_are_wrapped_without_losing_anything() {
        let text =
            format!("{{\n    \"description\": \"{}é漢字 end\"\n}}", "some words ".repeat(20));
        let raw = Raw::new(&text, |_| None);
        for columns in [16, 40, 500] {
            let rows = wrap(&raw, columns);
            for line in 0..raw.lines.len() {
                let joined: String = rows
                    .iter()
                    .filter(|r| r.line == line)
                    .map(|r| &raw.text[r.span.clone()])
                    .collect();
                assert_eq!(joined, raw.text[raw.line(line)]);
            }
            let widest = rows
                .iter()
                .map(|r| r.hang + raw.text[r.span.clone()].chars().map(cells).sum::<usize>())
                .max();
            assert!(widest <= Some(columns), "{widest:?} {columns}");
        }
    }

    #[test]
    fn words_for_each_part_of_the_file() {
        let u = Universe::from_zip_bytes(crate::SAMPLE).unwrap();
        let raw = u.raw(0);
        let say = |needle: &str| explain(&u, &raw, 0, raw.text.find(needle).unwrap() + 1);
        assert!(say("\"@context\"").contains("@context"));
        assert!(say("\"@graph\"").contains("list of everything"));
        assert!(say("\"about\"").contains("metadata descriptor"));
        assert!(say("\"datePublished\"").contains("root of this crate"));
        assert!(
            say("\"survey/\"").starts_with("hasPart puts this inside: Survey counts (Dataset)")
        );
        assert!(say("\"Pool sites\"").starts_with("Pool sites (Data file)."));
    }

    #[test]
    fn the_example_entity_is_valid() {
        let text = example("a b/50%.csv", Some(12));
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json["@id"], "a%20b/50%25.csv");
        assert_eq!(json["name"], "50%.csv");
    }
}
