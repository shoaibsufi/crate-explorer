//! The band of identifiers above the crate. People, licences, articles and so on always come in
//! the same order from left to right, so you learn where to look.

use bevy::math::{Vec2, vec2};

use crate::{
    layout::{GOLDEN, hash},
    model::{Role, Sky, ThingId, Universe},
};

/// Lines between more points than this would only be a tangle.
const MAX_FIGURE: usize = 48;

/// One kind of identifier and its part of the sky.
pub struct Group {
    pub sky: Sky,
    pub count: usize,
    /// Top middle of the group, where its name goes.
    pub top: Vec2,
}

/// Positions are from -1 to 1 across and from 0 to 1 up.
pub struct SkyMap {
    pub want: Vec<Vec2>,
    /// The positions follow `want` smoothly when you go from one crate to another.
    pub now: Vec<Vec2>,
    /// Fades from 0 to 1 as things come into the sky.
    pub shown: Vec<f32>,
    pub present: Vec<bool>,
    /// Smaller in big groups, so that hundreds of points do not merge into one bright patch.
    pub size: Vec<f32>,
    /// In a big group only the most used have their names shown.
    pub named: Vec<bool>,
    pub groups: Vec<Group>,
    /// Pairs of things joined by faint lines.
    pub figures: Vec<(ThingId, ThingId)>,
    made_for: Option<usize>,
}

impl SkyMap {
    pub fn new(n: usize) -> SkyMap {
        SkyMap {
            want: vec![Vec2::ZERO; n],
            now: vec![Vec2::ZERO; n],
            shown: vec![0.0; n],
            present: vec![false; n],
            size: vec![1.0; n],
            named: vec![true; n],
            groups: Vec::new(),
            figures: Vec::new(),
            made_for: None,
        }
    }

    pub fn step(&mut self, dt: f32) {
        let follow = 1.0 - (-dt * 5.0).exp();
        for t in 0..self.now.len() {
            let goal = if self.present[t] { 1.0 } else { 0.0 };
            self.shown[t] += (goal - self.shown[t]) * follow;
            self.now[t] = self.now[t].lerp(self.want[t], follow);
        }
    }

    /// Shows the identifiers used by crate `here` and by the crates inside it.
    pub fn update(&mut self, u: &Universe, here: usize) {
        if self.made_for == Some(here) {
            return;
        }
        self.made_for = Some(here);
        self.groups.clear();
        self.figures.clear();
        self.present.fill(false);

        let mut kinds: Vec<(Sky, Vec<ThingId>)> = Vec::new();
        for sky in Sky::ALL {
            let mut group: Vec<ThingId> = (0..u.things.len())
                .filter(|&t| {
                    u.things[t].role == Role::Sky(sky)
                        && u.things[t].crates.iter().any(|c| u.crate_within(*c, here))
                })
                .collect();
            group.sort_by_key(|t| (std::cmp::Reverse(u.things[*t].inc.len()), *t));
            if !group.is_empty() {
                kinds.push((sky, group));
            }
        }
        // Bigger groups get more room, but not in proportion, or small ones would vanish.
        let weight = |n: usize| 1.6 + (n as f32).sqrt().min(9.0);
        let total: f32 = kinds.iter().map(|(_, g)| weight(g.len())).sum();
        let mut left = -1.0;
        for (sky, group) in kinds {
            let n = group.len();
            let wide = weight(n) / total * 2.0;
            let middle = left + wide / 2.0;
            left += wide;
            // The band is lower at the sides, so that it arches over the crate.
            let lift = |x: f32| -0.20 * x * x;
            for (i, &t) in group.iter().enumerate() {
                let odd = hash(&u.things[t].id) as f32 / u32::MAX as f32 - 0.5;
                let p = if n <= 7 {
                    // Few enough to give each one its own line, so that the names fit.
                    let y = if n == 1 { 0.5 } else { 0.86 - 0.80 * i as f32 / (n - 1) as f32 };
                    let side = if i % 2 == 0 { -0.30 } else { -0.08 };
                    vec2(middle + wide * (side + odd * 0.10), y)
                } else {
                    let r = ((i as f32 + 0.5) / n as f32).sqrt();
                    let a = i as f32 * GOLDEN as f32;
                    vec2(middle + wide * 0.43 * r * a.cos(), 0.46 + 0.44 * r * a.sin())
                };
                self.want[t] = p + vec2(0.0, lift(p.x));
                self.present[t] = true;
                self.size[t] = (36.0 / n as f32).min(1.0).powf(0.30);
                self.named[t] = n <= 40 || i < 10;
                if self.shown[t] < 0.02 {
                    self.now[t] = self.want[t];
                }
            }
            self.groups.push(Group { sky, count: n, top: vec2(middle, 1.02 + lift(middle)) });
            if (2..=MAX_FIGURE).contains(&n) {
                self.join(&group);
            }
        }
    }

    /// Joins a group into one figure with the shortest set of lines.
    fn join(&mut self, group: &[ThingId]) {
        // The band is much wider than it is tall, so measure it that way.
        let at = |t: ThingId| self.want[t] * vec2(4.5, 1.0);
        let mut joined = vec![group[0]];
        let mut left = group[1..].to_vec();
        while !left.is_empty() {
            let mut best = (f32::MAX, 0, joined[0]);
            for (i, &a) in left.iter().enumerate() {
                for &b in &joined {
                    let gap = at(a).distance_squared(at(b));
                    if gap < best.0 {
                        best = (gap, i, b);
                    }
                }
            }
            let next = left.swap_remove(best.1);
            self.figures.push((best.2, next));
            joined.push(next);
        }
    }
}
