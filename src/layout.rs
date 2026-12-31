//! Decides where everything goes. Each dataset or crate is laid out in its own units, with its
//! body one unit wide, and then shrunk to fit its place in the one that holds it. This is what
//! lets you keep zooming in through crates inside crates.
//!
//! Positions are `f64` and are only turned into the `f32` that the graphics card needs after the
//! camera's position has been taken away, so nothing shakes however deep you go.

use std::f64::consts::TAU;

use bevy::math::{DQuat, DVec3};

use crate::model::{Role, ThingId, Universe};

/// 137.5 degrees. Turning by this each time never lines things up in spokes.
pub const GOLDEN: f64 = 2.399_963_229_728_653;

#[derive(Clone, Copy, Debug)]
pub struct Spot {
    /// Distance from the parent, in the parent's units.
    pub orbit: f64,
    pub angle: f64,
    /// Radians per second.
    pub speed: f64,
    /// The size of this thing's unit in its parent's units.
    pub scale: f64,
    /// Radius of the body in its own units.
    pub body: f64,
    /// Radius of the body and everything around it, in its own units.
    pub extent: f64,
    pub tilt: DQuat,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Placed {
    pub pos: DVec3,
    pub scale: f64,
    pub rot: DQuat,
}

pub struct Layout {
    pub spots: Vec<Spot>,
    /// Radii of the rings of files around each container, in its own units.
    pub rings: Vec<Vec<f64>>,
    /// Parents always come before their children.
    order: Vec<ThingId>,
}

impl Layout {
    pub fn new(u: &Universe) -> Layout {
        let n = u.things.len();
        let nothing = Spot {
            orbit: 0.0,
            angle: 0.0,
            speed: 0.0,
            scale: 1.0,
            body: 1.0,
            extent: 1.0,
            tilt: DQuat::IDENTITY,
        };
        let mut layout = Layout {
            spots: vec![nothing; n],
            rings: vec![Vec::new(); n],
            order: Vec::with_capacity(n),
        };
        let mut stack = vec![u.root()];
        while let Some(t) = stack.pop() {
            layout.order.push(t);
            stack.extend(&u.things[t].children);
        }
        let mut inside = vec![1usize; n];
        for &t in layout.order.iter().rev() {
            inside[t] = 1 + u.things[t].children.iter().map(|c| inside[*c]).sum::<usize>();
        }
        // Children first, so that each container knows how much room its contents take.
        for i in (0..layout.order.len()).rev() {
            let t = layout.order[i];
            layout.arrange(u, t, &inside);
        }
        layout
    }

    fn arrange(&mut self, u: &Universe, t: ThingId, inside: &[usize]) {
        let thing = &u.things[t];
        let star = matches!(thing.role, Role::Crate(_));
        let body = if star { 1.15 } else { 1.0 };
        self.spots[t].body = body;
        if thing.children.is_empty() {
            // A crate that cannot be opened is a small star alone in its bubble.
            let alone = star || thing.role == Role::ClosedCrate;
            self.spots[t].extent = body * if alone { 2.4 } else { 1.0 };
            return;
        }
        let mut files: Vec<ThingId> =
            thing.children.iter().copied().filter(|c| u.things[*c].is_file()).collect();
        let boxes: Vec<ThingId> =
            thing.children.iter().copied().filter(|c| !u.things[*c].is_file()).collect();

        // Files go in rings, sorted so that files of one type sit together.
        files.sort_by_key(|c| match u.things[*c].role {
            Role::File { family, state } => (family, state as u8, *c),
            _ => unreachable!("only files are listed here"),
        });
        let crowd = (files.len() as f64 / 24.0).max(1.0).powf(-0.3);
        let step = 0.52 * crowd;
        let mut radius = body * 1.45 + 0.35;
        let mut next = 0;
        while next < files.len() {
            let room = (TAU * radius / (0.40 * crowd)).floor().max(3.0) as usize;
            // Do not leave one lonely file on the last ring.
            let left = files.len() - next;
            let take = if left > room && left < room + 3 { left - 3 } else { left.min(room) };
            let start = turn(&u.things[files[next]].id);
            for (k, &f) in files[next..next + take].iter().enumerate() {
                let s = &mut self.spots[f];
                s.orbit = radius;
                s.angle = start + TAU * k as f64 / take as f64;
                s.speed = 0.09 / radius;
                s.scale = file_radius(u.things[f].size) * crowd;
            }
            self.rings[t].push(radius);
            radius += step;
            next += take;
        }
        let mut extent = if files.is_empty() { body * 1.3 } else { radius - step * 0.5 };

        // Datasets and crates go outside the files. All of them turn together, so they can be
        // packed closely without ever running into each other.
        let start = turn(&thing.id);
        let from = extent;
        let mut placed: Vec<(f64, f64, f64)> = Vec::new();
        for (k, &c) in boxes.iter().enumerate() {
            let room = 0.8
                + 0.55 * (inside[c] as f64).log10()
                + if u.things[c].is_crate() { 0.5 } else { 0.0 };
            let angle = start + GOLDEN * k as f64;
            let mut orbit = from + room + 0.4;
            let clear = |orbit: f64| {
                let (x, z) = (orbit * angle.cos(), orbit * angle.sin());
                placed.iter().all(|&(px, pz, pr)| (px - x).hypot(pz - z) > pr + room + 0.25)
            };
            while !clear(orbit) {
                orbit += 0.2;
            }
            placed.push((orbit * angle.cos(), orbit * angle.sin(), room));
            let s = &mut self.spots[c];
            s.orbit = orbit;
            s.angle = angle;
            s.speed = 0.012;
            s.scale = room / s.extent;
            let lean = if u.things[c].is_crate() { 0.12 } else { 0.38 };
            s.tilt = DQuat::from_axis_angle(
                DVec3::new(angle.sin(), 0.0, angle.cos()),
                lean * (turn(&u.things[c].id) / TAU * 2.0 - 1.0),
            );
            extent = extent.max(orbit + room);
        }
        // A star needs some space around it, even with little to hold.
        self.spots[t].extent = if star { extent.max(body * 3.0) } else { extent };
    }

    /// Where everything is after `clock` seconds of movement.
    pub fn place(&self, u: &Universe, clock: f64, out: &mut Vec<Placed>) {
        out.resize(self.spots.len(), Placed::default());
        for &t in &self.order {
            let s = &self.spots[t];
            out[t] = match u.things[t].parent {
                None => Placed { pos: DVec3::ZERO, scale: 1.0, rot: s.tilt },
                Some(p) => {
                    let p = out[p];
                    let (sin, cos) = (s.angle + s.speed * clock).sin_cos();
                    let offset = DVec3::new(s.orbit * cos, 0.0, s.orbit * sin);
                    Placed {
                        pos: p.pos + p.rot * offset * p.scale,
                        scale: p.scale * s.scale,
                        rot: p.rot * s.tilt,
                    }
                }
            };
        }
    }

    /// Containers and files, parents first.
    pub fn bodies(&self) -> &[ThingId] {
        &self.order
    }
}

/// Bigger files are bigger, but a file a thousand times larger is not drawn a thousand times
/// larger.
fn file_radius(size: Option<u64>) -> f64 {
    match size {
        None => 0.095,
        Some(s) => 0.07 + 0.012 * ((s as f64 + 1.0).log10()).min(9.0),
    }
}

/// A fixed angle for each name, so that a crate looks the same each time you open it.
fn turn(name: &str) -> f64 {
    hash(name) as f64 / u32::MAX as f64 * TAU
}

/// FNV-1a, with a final mix. Unlike the standard library's hasher it never changes.
pub fn hash(text: &str) -> u32 {
    let mut h = 0x811c_9dc5u32;
    for b in text.bytes() {
        h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^ (h >> 13)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_overlaps_in_the_sample() {
        let u = Universe::from_zip_bytes(crate::SAMPLE).unwrap();
        let layout = Layout::new(&u);
        let mut at = Vec::new();
        for clock in [0.0, 500.0] {
            layout.place(&u, clock, &mut at);
            for t in &u.things {
                for (i, a) in t.children.iter().enumerate() {
                    for b in &t.children[i + 1..] {
                        let gap = at[*a].pos.distance(at[*b].pos);
                        let need = at[*a].scale * layout.spots[*a].extent
                            + at[*b].scale * layout.spots[*b].extent;
                        assert!(gap > need, "{} touches {}", u.things[*a].name, u.things[*b].name);
                    }
                }
            }
        }
    }
}
