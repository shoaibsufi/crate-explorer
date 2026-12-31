//! How the view moves. The camera itself stays put; everything else is moved and scaled around
//! the point being looked at. This keeps numbers small at any depth of nesting.

use bevy::math::{DVec3, Vec3};

/// A smooth path that pulls back, crosses and closes in, after van Wijk and Nuij, "Smooth and
/// efficient zooming and panning" (2003), <https://doi.org/10.1109/INFVIS.2003.1249004>.
#[derive(Clone, Copy, Debug)]
pub struct Path {
    w0: f64,
    distance: f64,
    r0: f64,
    /// Length of the path. Also a fair guide to how long it should take.
    pub length: f64,
    zoom_only: Option<f64>,
}

/// How much the path pulls back. Higher values pull back further.
const RHO: f64 = 1.25;

impl Path {
    pub fn new(from_width: f64, to_width: f64, distance: f64) -> Path {
        let (w0, w1, d) = (from_width, to_width, distance);
        if d < 1e-6 * w0.min(w1) {
            let k = (w1 / w0).ln();
            return Path { w0, distance: d, r0: 0.0, length: k.abs() / RHO, zoom_only: Some(k) };
        }
        let r2 = RHO * RHO;
        let b0 = (w1 * w1 - w0 * w0 + r2 * r2 * d * d) / (2.0 * w0 * r2 * d);
        let b1 = (w1 * w1 - w0 * w0 - r2 * r2 * d * d) / (2.0 * w1 * r2 * d);
        let (r0, r1) = (-b0.asinh(), -b1.asinh());
        Path { w0, distance: d, r0, length: (r1 - r0) / RHO, zoom_only: None }
    }

    /// The part of the distance covered, and the width of view, at `t` from 0 to 1.
    pub fn at(&self, t: f64) -> (f64, f64) {
        if let Some(k) = self.zoom_only {
            return (t, self.w0 * (k * t).exp());
        }
        let s = t * self.length;
        let r = RHO * s + self.r0;
        let along = self.w0 / (RHO * RHO) * (self.r0.cosh() * r.tanh() - self.r0.sinh());
        ((along / self.distance).clamp(0.0, 1.0), self.w0 * self.r0.cosh() / r.cosh())
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Flight {
    path: Path,
    offset: DVec3,
    time: f64,
    seconds: f64,
}

/// What is being looked at.
#[derive(Clone, Copy, Debug)]
pub struct Eye {
    /// Distance from the thing in focus to the point being looked at. Zero once a flight is over.
    pub offset: DVec3,
    /// Radius of the area that fills the view, in the outermost crate's units.
    pub width: f64,
    pub yaw: f32,
    pub pitch: f32,
    /// Where scrolling and dragging are heading. The view follows a little behind.
    pub want_width: f64,
    pub want_yaw: f32,
    pub want_pitch: f32,
    pub flight: Option<Flight>,
}

impl Eye {
    pub fn new(width: f64) -> Eye {
        Eye {
            offset: DVec3::ZERO,
            width,
            yaw: 0.7,
            pitch: 0.46,
            want_width: width,
            want_yaw: 0.7,
            want_pitch: 0.46,
            flight: None,
        }
    }

    /// Starts a flight. `offset` is where we are now, measured from the new focus.
    pub fn fly(&mut self, offset: DVec3, width: f64, brisk: bool) {
        let path = Path::new(self.width, width, offset.length());
        let pace = if brisk { 0.36 } else { 0.52 };
        let seconds = (0.45 + path.length * pace).clamp(0.5, 4.0);
        self.offset = offset;
        self.want_width = width;
        self.flight = Some(Flight { path, offset, time: 0.0, seconds });
    }

    pub fn step(&mut self, dt: f64) {
        if let Some(f) = &mut self.flight {
            f.time += dt;
            let t = (f.time / f.seconds).min(1.0);
            let eased = t * t * (3.0 - 2.0 * t);
            let (along, width) = f.path.at(eased);
            self.offset = f.offset * (1.0 - along);
            self.width = width;
            if t >= 1.0 {
                self.offset = DVec3::ZERO;
                self.flight = None;
            }
        } else {
            let follow = 1.0 - (-dt * 9.0).exp();
            self.width *= (self.want_width / self.width).powf(follow);
            self.offset *= (-dt * 6.0).exp();
        }
        let follow = 1.0 - (-dt as f32 * 12.0).exp();
        self.yaw += (self.want_yaw - self.yaw) * follow;
        self.pitch += (self.want_pitch - self.pitch) * follow;
    }

    /// The direction from the focus to the camera.
    pub fn direction(&self) -> Vec3 {
        Vec3::new(
            self.pitch.cos() * self.yaw.cos(),
            self.pitch.sin(),
            self.pitch.cos() * self.yaw.sin(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_start_and_end_in_the_right_place() {
        for (a, b, d) in [(20.0, 1.0, 9.0), (1e-6, 1e-5, 14.0), (3.0, 3.0, 0.0), (1.0, 40.0, 0.001)]
        {
            let p = Path::new(a, b, d);
            let ((x0, w0), (x1, w1)) = (p.at(0.0), p.at(1.0));
            assert!(x0.abs() < 1e-6 && (x1 - 1.0).abs() < 1e-6, "{a} {b} {d}: {x0} {x1}");
            assert!((w0 / a - 1.0).abs() < 1e-6 && (w1 / b - 1.0).abs() < 1e-6, "{w0} {w1}");
        }
    }
}
