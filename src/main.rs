//! Crate Explorer shows an RO-Crate as a place in space that you can fly through.

mod camera;
mod hub_view;
mod hud;
mod input;
mod layout;
mod model;
mod palette;
mod raw_view;
mod sky;
mod stage;
mod state;
mod textures;

use std::path::PathBuf;

use bevy::{prelude::*, window::PresentMode};
use bevy_egui::{EguiPlugin, EguiPrimaryContextPass};

use hub_view::Hub;
use input::{Choose, Loading};
use state::{Frame, Mind, Open};

/// The crate that is shown until you open one of your own.
pub const SAMPLE: &[u8] = include_bytes!("../assets/sample.crate.zip");

fn main() {
    let mut arguments = std::env::args_os().skip(1);
    // Older versions of macOS add an argument of their own when an app is opened from the Finder.
    let path = arguments.find(|a| !a.to_string_lossy().starts_with("-psn")).map(PathBuf::from);
    if path.as_ref().is_some_and(|p| matches!(p.to_str(), Some("-h" | "--help"))) {
        println!("Usage: crate-explorer [folder, .zip file or ro-crate-metadata.json]");
        return;
    }

    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Crate Explorer".into(),
                resolution: (1440, 900).into(),
                present_mode: PresentMode::AutoVsync,
                ..default()
            }),
            ..default()
        }))
        .add_plugins(EguiPlugin::default())
        .init_resource::<Mind>()
        .init_resource::<Frame>()
        .init_resource::<Loading>()
        .init_resource::<Hub>()
        .add_message::<Open>()
        .add_message::<Choose>()
        .add_systems(
            Startup,
            (stage::setup, move |mut open: MessageWriter<Open>| {
                open.write(match &path {
                    Some(p) => Open::Path(p.clone()),
                    None => Open::Sample,
                });
            }),
        )
        .add_systems(
            Update,
            (
                (input::choose, input::drops, input::load).chain(),
                (input::keys, input::pointer),
                stage::build,
                stage::measure,
                (stage::arrange, stage::lines),
            )
                .chain(),
        )
        .add_systems(EguiPrimaryContextPass, hud::draw)
        .run();
}
