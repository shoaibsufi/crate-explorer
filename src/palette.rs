//! Every colour in the app.

use bevy::color::{Color, LinearRgba, Srgba};
use bevy_egui::egui::Color32;

use crate::model::{Family, FileState, Role, Sky, Thing};

/// Red, green and blue from 0 to 255.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub fn ui(self) -> Color32 {
        Color32::from_rgb(self.0, self.1, self.2)
    }
    pub fn ui_a(self, alpha: f32) -> Color32 {
        self.ui().gamma_multiply(alpha.clamp(0.0, 1.0))
    }
    pub fn color(self) -> Color {
        Color::Srgba(Srgba::rgb_u8(self.0, self.1, self.2))
    }
    /// Brighter than white when `strength` is above 1, which makes it glow.
    pub fn glow(self, strength: f32) -> Color {
        let c = LinearRgba::from(self.color());
        Color::LinearRgba(LinearRgba::rgb(c.red * strength, c.green * strength, c.blue * strength))
    }
    /// See-through, for lines.
    pub fn line(self, strength: f32, alpha: f32) -> LinearRgba {
        let c = LinearRgba::from(self.color());
        LinearRgba::new(c.red * strength, c.green * strength, c.blue * strength, alpha)
    }
}

pub const INK: Rgb = Rgb(9, 14, 19);
pub const PANEL: Rgb = Rgb(13, 20, 26);
pub const RAISED: Rgb = Rgb(24, 34, 42);
pub const EDGE: Rgb = Rgb(48, 62, 71);
pub const TEXT: Rgb = Rgb(236, 231, 218);
pub const QUIET: Rgb = Rgb(160, 171, 175);
/// The selection, search results and connections.
pub const ACCENT: Rgb = Rgb(247, 188, 84);
pub const WARN: Rgb = Rgb(255, 122, 104);
pub const STAR: Rgb = Rgb(255, 205, 138);
pub const FOLDER: Rgb = Rgb(196, 206, 206);

pub fn family(f: Family) -> Rgb {
    match f {
        Family::Data => Rgb(105, 184, 221),
        Family::Code => Rgb(151, 211, 106),
        Family::Image => Rgb(233, 139, 176),
        Family::Document => Rgb(238, 223, 184),
        Family::Archive => Rgb(217, 150, 88),
        Family::Other => Rgb(150, 160, 164),
    }
}

pub fn sky(s: Sky) -> Rgb {
    match s {
        Sky::People => Rgb(255, 212, 120),
        Sky::Organisations => Rgb(255, 160, 108),
        Sky::Publications => Rgb(244, 240, 226),
        Sky::Licences => Rgb(122, 226, 192),
        Sky::Software => Rgb(172, 224, 112),
        Sky::Standards => Rgb(140, 184, 255),
        Sky::Activity => Rgb(255, 128, 128),
        Sky::Parameters => Rgb(188, 170, 246),
        Sky::Places => Rgb(96, 210, 230),
        Sky::Web => Rgb(200, 206, 210),
        Sky::Other => Rgb(148, 158, 162),
    }
}

pub fn thing(t: &Thing) -> Rgb {
    match t.role {
        Role::Crate(_) | Role::ClosedCrate => STAR,
        Role::Folder { .. } => FOLDER,
        Role::File { state: FileState::Missing, .. } => WARN,
        Role::File { state: FileState::Undescribed, .. } => Rgb(128, 136, 140),
        Role::File { family: f, .. } => family(f),
        Role::Sky(s) => sky(s),
    }
}
