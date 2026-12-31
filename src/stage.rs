//! The 3D objects: making them when a crate is opened, and moving them every frame.

use std::collections::HashMap;

use bevy::{
    asset::RenderAssetUsages,
    core_pipeline::tonemapping::Tonemapping,
    mesh::{Indices, PrimitiveTopology},
    post_process::bloom::Bloom,
    prelude::*,
    window::PrimaryWindow,
};

use crate::{
    layout::{GOLDEN, hash},
    model::{Family, FileState, Role, Sky, ThingId, Universe},
    palette::{self, Rgb},
    state::{Frame, GATHER, Look, Mind, Seen, Space, links},
    textures,
};

/// The camera always sits this far from the point it looks at.
const DISTANCE: f32 = 15.4;
/// Vertical angle of view. A narrow one keeps round things round near the edges.
const VIEW: f32 = std::f32::consts::PI / 6.0;
/// How far behind the crate the band of identifiers is.
const SKY_DEPTH: f32 = 21.0;
/// How far the crate sits below the middle of the window, leaving room for the identifiers.
const DROP: f32 = 0.85;
/// Bodies smaller than this on screen are not drawn.
const SMALLEST: f32 = 0.45;

/// An object that belongs to the crate that is open.
#[derive(Component)]
pub struct Piece;

#[derive(Component)]
pub struct Body {
    thing: ThingId,
    /// In the order normal, dim, bright.
    looks: [Handle<StandardMaterial>; 3],
    flat: bool,
}

/// A flat picture that always faces the camera.
#[derive(Component)]
pub struct Halo {
    thing: ThingId,
    kind: HaloKind,
    looks: [Handle<StandardMaterial>; 2],
}

#[derive(Clone, Copy, PartialEq)]
enum HaloKind {
    Glow(f32),
    Air,
    Bubble,
}

#[derive(Component)]
pub struct Backdrop;

#[derive(Component)]
pub struct Sun;

#[derive(Component)]
pub struct Fill;

#[derive(Resource)]
pub struct Shared {
    ball: Handle<Mesh>,
    small_ball: Handle<Mesh>,
    shapes: HashMap<Family, Handle<Mesh>>,
    card: Handle<Mesh>,
    star: Handle<Image>,
    glow: Handle<Image>,
    air: Handle<Image>,
    bubble: Handle<Image>,
    glint: Handle<Image>,
}

/// Things that stay the same whichever crate is open.
pub fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut gizmos: ResMut<GizmoConfigStore>,
) {
    commands.spawn((
        Camera3d::default(),
        Camera { clear_color: ClearColorConfig::Custom(palette::INK.color()), ..default() },
        Projection::Perspective(PerspectiveProjection { fov: VIEW, near: 0.01, ..default() }),
        Tonemapping::TonyMcMapface,
        Bloom { intensity: 0.16, ..Bloom::NATURAL },
        Msaa::Sample4,
        Transform::default(),
    ));
    commands.spawn((
        Sun,
        PointLight {
            color: Color::srgb(1.0, 0.95, 0.87),
            range: 1.0e5,
            radius: 0.0,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::default(),
    ));
    // A weak light from behind the viewer, so that the dark side of a planet can still be read.
    commands.spawn((
        Fill,
        DirectionalLight {
            color: Color::srgb(0.80, 0.89, 1.0),
            illuminance: 1_500.0,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::default(),
    ));
    commands.insert_resource(GlobalAmbientLight {
        color: Color::srgb(0.74, 0.86, 1.0),
        brightness: 210.0,
        ..default()
    });

    let ball = meshes.add(Sphere::new(1.0).mesh().uv(64, 32));
    let backdrop = images.add(textures::backdrop());
    commands.spawn((
        Backdrop,
        Mesh3d(ball.clone()),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color_texture: Some(backdrop),
            unlit: true,
            cull_mode: None,
            fog_enabled: false,
            ..default()
        })),
        Transform::from_scale(Vec3::splat(900.0)),
    ));
    commands.spawn((
        Backdrop,
        Mesh3d(meshes.add(far_stars())),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::WHITE,
            unlit: true,
            cull_mode: None,
            fog_enabled: false,
            ..default()
        })),
        Transform::from_scale(Vec3::splat(800.0)),
    ));

    let (config, _) = gizmos.config_mut::<DefaultGizmoConfigGroup>();
    config.line.width = 1.6;

    let small_ball = meshes.add(Sphere::new(1.0).mesh().ico(6).expect("6 is a valid detail level"));
    let shapes = HashMap::from([
        (Family::Data, small_ball.clone()),
        (Family::Code, meshes.add(octahedron())),
        (
            Family::Image,
            meshes.add(facets(Sphere::new(1.08).mesh().ico(0).expect("0 is a valid detail level"))),
        ),
        (Family::Document, meshes.add(Cylinder::new(1.05, 0.62).mesh().resolution(28))),
        (Family::Archive, meshes.add(Cuboid::from_length(1.5))),
        (Family::Other, small_ball.clone()),
    ]);
    commands.insert_resource(Shared {
        ball,
        small_ball,
        shapes,
        card: meshes.add(Rectangle::new(2.0, 2.0)),
        star: images.add(textures::star()),
        glow: images.add(textures::glow()),
        air: images.add(textures::air()),
        bubble: images.add(textures::bubble()),
        glint: images.add(textures::glint()),
    });
}

/// Two thousand tiny squares on the inside of a ball.
fn far_stars() -> Mesh {
    let (mut points, mut colours, mut order) = (Vec::new(), Vec::new(), Vec::new());
    let random = |i: u32, salt: u32| hash(&format!("{i}/{salt}")) as f32 / u32::MAX as f32;
    for i in 0..2200u32 {
        let up = random(i, 1) * 2.0 - 1.0;
        let round = random(i, 2) * std::f32::consts::TAU;
        let flat = (1.0 - up * up).sqrt();
        let p = Vec3::new(flat * round.cos(), up, flat * round.sin());
        let side = p.any_orthonormal_vector();
        let over = p.cross(side);
        let bright = random(i, 3).powi(5);
        let size = 0.00055 + bright * 0.0011;
        let base = points.len() as u32;
        for (a, b) in [(-1.0, 0.0), (0.0, -1.0), (1.0, 0.0), (0.0, 1.0)] {
            points.push(p + (side * a + over * b) * size);
            let warm = random(i, 4);
            let v = 0.10 + bright * 0.95;
            colours.push([v * (0.8 + warm * 0.3), v * 0.95, v * (1.15 - warm * 0.35), 1.0]);
        }
        order.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    let normals = points.clone();
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, points)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colours)
        .with_inserted_indices(Indices::U32(order))
}

/// Gives a mesh flat sides.
fn facets(mesh: Mesh) -> Mesh {
    mesh.with_duplicated_vertices().with_computed_flat_normals()
}

fn octahedron() -> Mesh {
    let r = 1.25;
    let corners = [Vec3::X * r, Vec3::Y * r, Vec3::Z * r, -Vec3::X * r, -Vec3::Y * r, -Vec3::Z * r];
    let sides =
        [[0, 1, 5], [5, 1, 3], [3, 1, 2], [2, 1, 0], [5, 4, 0], [3, 4, 5], [2, 4, 3], [0, 4, 2]];
    let points: Vec<Vec3> = sides.iter().flatten().map(|i| corners[*i]).collect();
    let flat = vec![[0.0f32, 0.0]; points.len()];
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, points)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, flat)
        .with_computed_flat_normals()
}

/// Makes the objects for a crate that has just been opened.
pub fn build(
    mut commands: Commands,
    space: Option<ResMut<Space>>,
    shared: Res<Shared>,
    old: Query<Entity, With<Piece>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Some(mut space) = space else { return };
    if !space.fresh {
        return;
    }
    space.fresh = false;
    for e in &old {
        commands.entity(e).despawn();
    }
    let u = &space.u;

    // Glowing pictures. The first is for normal use and the second for when it is faded.
    let mut light = |image: &Handle<Image>, c: Rgb, normal: f32, dim: f32| {
        [normal, dim].map(|strength| {
            materials.add(StandardMaterial {
                base_color: c.glow(strength),
                base_color_texture: Some(image.clone()),
                alpha_mode: AlphaMode::Add,
                unlit: true,
                cull_mode: None,
                fog_enabled: false,
                ..default()
            })
        })
    };
    let glow_wide = light(&shared.glow, palette::STAR, 0.20, 0.05);
    let glow_near = light(&shared.glow, Rgb(255, 226, 184), 1.5, 0.2);
    let bubble = light(&shared.bubble, Rgb(196, 226, 232), 0.85, 0.22);
    let air: Vec<[Handle<StandardMaterial>; 2]> =
        Family::ALL.iter().map(|f| light(&shared.air, palette::family(*f), 0.95, 0.10)).collect();
    let sky: HashMap<Sky, [Handle<StandardMaterial>; 3]> = Sky::ALL
        .into_iter()
        .map(|s| {
            let [normal, dim] = light(&shared.glint, palette::sky(s), 1.7, 0.20);
            let [bright, _] = light(&shared.glint, palette::sky(s), 4.2, 0.0);
            (s, [normal, dim, bright])
        })
        .collect();

    let mut solid = |c: Rgb| {
        let plain = StandardMaterial {
            base_color: c.color(),
            perceptual_roughness: 0.62,
            reflectance: 0.35,
            ..default()
        };
        let mut dim = plain.clone();
        dim.base_color = c.glow(0.12);
        dim.reflectance = 0.0;
        let mut bright = plain.clone();
        bright.emissive = LinearRgba::from(c.color()) * 0.22;
        bright.emissive_exposure_weight = 0.0;
        [plain, dim, bright].map(|m| materials.add(m))
    };
    let files: HashMap<Family, [Handle<StandardMaterial>; 3]> =
        Family::ALL.into_iter().map(|f| (f, solid(palette::family(f)))).collect();
    let undescribed = solid(Rgb(92, 99, 103));
    let missing = [0.30, 0.07, 0.75].map(|alpha| {
        materials.add(StandardMaterial {
            base_color: palette::WARN.color().with_alpha(alpha),
            alpha_mode: AlphaMode::Blend,
            unlit: true,
            ..default()
        })
    });
    let star = [2.6, 0.30, 3.6].map(|strength| {
        materials.add(StandardMaterial {
            base_color: palette::STAR.glow(strength),
            base_color_texture: Some(shared.star.clone()),
            unlit: true,
            ..default()
        })
    });
    let closed = [0.55, 0.12, 1.4].map(|strength| {
        materials.add(StandardMaterial {
            base_color: Rgb(170, 160, 150).glow(strength),
            base_color_texture: Some(shared.star.clone()),
            unlit: true,
            ..default()
        })
    });

    let surfaces = paint_planets(u, space.layout.bodies());
    for &t in space.layout.bodies() {
        let thing = &u.things[t];
        let (mesh, looks) = match thing.role {
            Role::Crate(_) => {
                for (size, looks) in [(7.0, &glow_wide), (2.6, &glow_near)] {
                    halo(&mut commands, &shared, t, HaloKind::Glow(size), looks.clone());
                }
                if thing.parent.is_some() {
                    halo(&mut commands, &shared, t, HaloKind::Bubble, bubble.clone());
                }
                (shared.ball.clone(), star.clone())
            }
            Role::ClosedCrate => {
                halo(&mut commands, &shared, t, HaloKind::Bubble, bubble.clone());
                (shared.ball.clone(), closed.clone())
            }
            Role::Folder { .. } => {
                let main = main_family(u, t);
                let place = Family::ALL.iter().position(|f| *f == main).unwrap_or(0);
                halo(&mut commands, &shared, t, HaloKind::Air, air[place].clone());
                let picture = images.add(surfaces[&t].clone());
                let looks = [(1.0, 0.0), (0.14, 0.0), (1.0, 0.35)].map(|(level, own)| {
                    materials.add(StandardMaterial {
                        base_color: Color::linear_rgb(level, level, level),
                        base_color_texture: Some(picture.clone()),
                        emissive: LinearRgba::rgb(own, own, own),
                        emissive_texture: Some(picture.clone()),
                        emissive_exposure_weight: 0.0,
                        perceptual_roughness: 0.88,
                        reflectance: 0.18,
                        ..default()
                    })
                });
                (shared.ball.clone(), looks)
            }
            Role::File { state: FileState::Missing, .. } => {
                (shared.small_ball.clone(), missing.clone())
            }
            Role::File { family, state } => {
                let looks = if state == FileState::Undescribed {
                    undescribed.clone()
                } else {
                    files[&family].clone()
                };
                (shared.shapes[&family].clone(), looks)
            }
            Role::Sky(_) => continue,
        };
        commands.spawn((
            Piece,
            Mesh3d(mesh),
            MeshMaterial3d(looks[0].clone()),
            Transform::default(),
            Visibility::Hidden,
            Body { thing: t, looks, flat: false },
        ));
    }
    for (t, thing) in u.things.iter().enumerate() {
        let Role::Sky(kind) = thing.role else { continue };
        commands.spawn((
            Piece,
            Mesh3d(shared.card.clone()),
            MeshMaterial3d(sky[&kind][0].clone()),
            Transform::default(),
            Visibility::Hidden,
            Body { thing: t, looks: sky[&kind].clone(), flat: true },
        ));
    }
}

fn halo(
    commands: &mut Commands,
    shared: &Shared,
    thing: ThingId,
    kind: HaloKind,
    looks: [Handle<StandardMaterial>; 2],
) {
    commands.spawn((
        Piece,
        Mesh3d(shared.card.clone()),
        MeshMaterial3d(looks[0].clone()),
        Transform::default(),
        Visibility::Hidden,
        Halo { thing, kind, looks },
    ));
}

/// The kind of file that a dataset holds most of, counting everything inside it.
fn main_family(u: &Universe, t: ThingId) -> Family {
    let mut counts: HashMap<Family, usize> = HashMap::new();
    let mut stack = vec![t];
    while let Some(t) = stack.pop() {
        stack.extend(&u.things[t].children);
        if let Role::File { family, .. } = u.things[t].role {
            *counts.entry(family).or_default() += 1;
        }
    }
    Family::ALL
        .into_iter()
        .max_by_key(|f| counts.get(f).copied().unwrap_or(0))
        .unwrap_or(Family::Other)
}

/// Painting takes a while, so it is shared between the processor's cores. Crates with a great
/// many datasets reuse a smaller number of pictures.
fn paint_planets(u: &Universe, bodies: &[ThingId]) -> HashMap<ThingId, Image> {
    const MOST: usize = 32;
    let folders: Vec<ThingId> = bodies
        .iter()
        .copied()
        .filter(|t| matches!(u.things[*t].role, Role::Folder { .. }))
        .collect();
    let paint = |t: ThingId| {
        let c = palette::family(main_family(u, t));
        let tint = Vec3::new(f32::from(c.0), f32::from(c.1), f32::from(c.2)) / 255.0;
        textures::planet(&u.things[t].id, tint)
    };
    let own = &folders[..folders.len().min(MOST)];
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
    let mut out: HashMap<ThingId, Image> = std::thread::scope(|scope| {
        let jobs: Vec<_> = own
            .chunks(own.len().div_ceil(cores).max(1))
            .map(|part| {
                scope.spawn(move || part.iter().map(|t| (*t, paint(*t))).collect::<Vec<_>>())
            })
            .collect();
        jobs.into_iter().flat_map(|j| j.join().expect("painting does not fail")).collect()
    });
    for (i, t) in folders.iter().enumerate().skip(MOST) {
        let copy = out[&folders[i % MOST]].clone();
        out.insert(*t, copy);
    }
    out
}

/// Works out where everything is in this frame, on the stage and on the screen.
pub fn measure(
    time: Res<Time>,
    space: Option<ResMut<Space>>,
    mut mind: ResMut<Mind>,
    mut frame: ResMut<Frame>,
    window: Single<&Window, With<PrimaryWindow>>,
    mut camera: Single<&mut Transform, With<Camera3d>>,
) {
    let Some(space) = space else { return };
    let space = space.into_inner();
    let dt = time.delta_secs().min(0.1);

    // Hold still while something is under the pointer, so that it is easy to click.
    if mind.moving && mind.hovered.is_none() {
        space.clock += f64::from(dt);
    }
    space.layout.place(&space.u, space.clock, &mut space.placed);
    if std::mem::take(&mut mind.show_path)
        && let Some(t) = space.u.holder_of_all(&mind.path)
    {
        space.fly_to(t, false);
    }
    space.eye.step(f64::from(dt));
    let here = space.here();
    space.sky.update(&space.u, here);
    space.sky.step(dt);
    mind.update_looks(space);

    let size = Vec2::new(window.width().max(1.0), window.height().max(1.0));
    let half = DISTANCE * (VIEW / 2.0).tan();
    let per_point = 2.0 * half / size.y;
    let free = Rect::new(mind.left_width, 0.0, size.x - mind.panel_width, size.y);
    let half_free = free.width() * per_point / 2.0;
    let fit = (half_free * 0.93).min(4.9);
    let k = f64::from(fit) / space.eye.width;

    let back = space.eye.direction();
    let turn = Transform::from_translation(back).looking_at(Vec3::ZERO, Vec3::Y).rotation;
    let (right, up) = (turn * Vec3::X, turn * Vec3::Y);
    // Move the middle of the picture to the middle of the area between the panels.
    let aside = (mind.panel_width - mind.left_width) / 2.0;
    let shift = aside * per_point;
    camera.rotation = turn;
    camera.translation = back * DISTANCE + right * shift + up * DROP;
    let eye = camera.translation;

    let to_screen = |p: Vec3| -> (Option<Vec2>, f32, f32) {
        let from = p - eye;
        let depth = -from.dot(back);
        if depth < 0.05 {
            return (None, 0.0, depth);
        }
        let points = size.y / (2.0 * depth * (VIEW / 2.0).tan());
        let at = size / 2.0 + Vec2::new(from.dot(right), -from.dot(up)) * points;
        (Some(at), points, depth)
    };

    let n = space.u.things.len();
    if frame.seen.len() != n {
        frame.seen = vec![Seen::default(); n];
    }
    let point = space.look_point();
    let rank: HashMap<ThingId, usize> = if mind.gather {
        mind.hits.iter().take(GATHER).enumerate().map(|(i, h)| (h.thing, i)).collect()
    } else {
        HashMap::new()
    };
    let gathered = rank.len().max(1) as f32;
    let reach = (half_free * 0.64).min(4.2);
    let ease = 1.0 - (-dt * 5.5).exp();
    // The middle of the free area, in front of the crate.
    let front = back * 2.2 + up * (DROP - 0.35);

    let sky_half = SKY_DEPTH * (VIEW / 2.0).tan();
    let sky_wide = free.width() / size.y * sky_half * 0.96;
    let sky_middle = eye - back * SKY_DEPTH - right * (2.0 * aside / size.y * sky_half);
    let on_band =
        |p: Vec2| sky_middle + right * (p.x * sky_wide) + up * (sky_half * (0.30 + 0.50 * p.y));

    for t in 0..n {
        let thing = &space.u.things[t];
        let mut s = frame.seen[t];
        let (home, radius) = if let Role::Sky(_) = thing.role {
            let links = thing.inc.len() + thing.out.len();
            let size = 0.12 + 0.042 * (1.0 + links as f32).ln().min(4.5);
            (on_band(space.sky.now[t]), size * space.sky.size[t] * space.sky.shown[t])
        } else {
            let p = &space.placed[t];
            let body = space.layout.spots[t].body;
            (((p.pos - point) * k).as_vec3(), (p.scale * body * k) as f32)
        };
        let goal = if rank.contains_key(&t) { 1.0 } else { 0.0 };
        s.pull += (goal - s.pull) * ease;
        if s.pull < 0.001 {
            s.pull = 0.0;
        }
        s.pos = home;
        s.radius = radius;
        if s.pull > 0.0 {
            // The best match goes in the middle and the rest spiral outwards.
            let i = rank.get(&t).copied().unwrap_or(0) as f32;
            let r = if gathered < 2.0 { 0.0 } else { reach * ((i + 0.3) / gathered).sqrt() };
            let a = i * GOLDEN as f32 + 0.6;
            let place = front + right * (r * a.cos()) + up * (r * a.sin() * 0.62);
            let big = (0.60 / gathered.powf(0.32)).clamp(0.15, 0.38);
            let big = if thing.is_sky() { big * 1.5 } else { big };
            s.pos = home.lerp(place, s.pull);
            s.radius = radius + (big - radius) * s.pull;
        }
        let (at, points, depth) = to_screen(s.pos);
        s.px = s.radius * points;
        s.depth = depth;
        let seen = match thing.role {
            Role::Sky(_) => space.sky.shown[t] > 0.03 || s.pull > 0.0,
            _ => s.px > SMALLEST,
        };
        s.on = seen && at.is_some();
        s.screen = at.filter(|_| s.on);
        frame.seen[t] = s;
    }
    frame.big = space.layout.bodies().iter().copied().filter(|t| frame.seen[*t].px > 8.0).collect();
    frame.k = k;
    frame.free = free;
}

/// Moves the objects to where [`measure`] says they are.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub fn arrange(
    space: Option<Res<Space>>,
    mind: Res<Mind>,
    frame: Res<Frame>,
    camera: Single<&Transform, (With<Camera3d>, Without<Body>, Without<Halo>)>,
    mut bodies: Query<
        (&Body, &mut Transform, &mut Visibility, &mut MeshMaterial3d<StandardMaterial>),
        Without<Halo>,
    >,
    mut halos: Query<
        (&Halo, &mut Transform, &mut Visibility, &mut MeshMaterial3d<StandardMaterial>),
        Without<Body>,
    >,
    mut backdrop: Query<
        &mut Transform,
        (With<Backdrop>, Without<Camera3d>, Without<Body>, Without<Halo>),
    >,
    sun: Single<
        (&mut Transform, &mut PointLight),
        (With<Sun>, Without<Backdrop>, Without<Camera3d>, Without<Body>, Without<Halo>),
    >,
    mut fill: Single<
        &mut Transform,
        (
            With<Fill>,
            Without<Sun>,
            Without<Backdrop>,
            Without<Camera3d>,
            Without<Body>,
            Without<Halo>,
        ),
    >,
) {
    let Some(space) = space else { return };
    if frame.seen.len() != space.u.things.len() || mind.looks.len() != space.u.things.len() {
        return;
    }
    let show = |on: bool| if on { Visibility::Visible } else { Visibility::Hidden };

    for (body, mut at, mut visible, mut material) in &mut bodies {
        let s = &frame.seen[body.thing];
        visible.set_if_neq(show(s.on));
        if !s.on {
            continue;
        }
        at.translation = s.pos;
        at.scale = Vec3::splat(s.radius);
        at.rotation = if body.flat {
            camera.rotation
        } else {
            let spin = space.clock as f32 * 0.06
                + (hash(&space.u.things[body.thing].id) % 628) as f32 / 100.0;
            space.placed[body.thing].rot.as_quat() * Quat::from_rotation_y(spin)
        };
        let look = &body.looks[mind.looks[body.thing] as usize];
        if material.0 != *look {
            material.0 = look.clone();
        }
    }

    for (halo, mut at, mut visible, mut material) in &mut halos {
        let s = &frame.seen[halo.thing];
        let spot = &space.layout.spots[halo.thing];
        let size = match halo.kind {
            // Up close, a glow that kept growing would wash out everything.
            HaloKind::Glow(times) => (s.radius * times).min(s.radius + 2.6),
            // Up close the planet's edge would be a thick band, so it is tucked in behind.
            HaloKind::Air => {
                let near = ((s.radius - 1.0) / 1.6).clamp(0.0, 1.0);
                s.radius / (textures::AIR_BODY + (0.985 - textures::AIR_BODY) * near)
            }
            HaloKind::Bubble => s.radius / spot.body as f32 * spot.extent as f32 * 1.06,
        };
        // Once you are inside a bubble, its edge would only be in the way.
        let inside = halo.kind == HaloKind::Bubble && size > 4.6;
        let on = s.on && s.pull < 0.5 && !inside && s.px > 1.0;
        visible.set_if_neq(show(on));
        if !on {
            continue;
        }
        at.translation = s.pos;
        at.scale = Vec3::splat(size);
        at.rotation = camera.rotation;
        let look = &halo.looks[usize::from(mind.looks[halo.thing] == Look::Dim)];
        if material.0 != *look {
            material.0 = look.clone();
        }
    }

    for mut at in &mut backdrop {
        at.translation = camera.translation;
    }

    // Light comes from the star of the crate we are in. It is adjusted so that what you look at
    // is well lit however far it is from the star.
    let star = frame.seen[space.u.crates[space.here()].thing].pos;
    let (mut at, mut lamp) = sun.into_inner();
    at.translation = star;
    let reach = star.length().max(3.0);
    lamp.intensity = 500_000.0 * reach * reach / 9.0;
    fill.rotation = camera.rotation * Quat::from_euler(EulerRot::YXZ, -0.5, -0.45, 0.0);
}

/// Draws orbits, figures in the sky, and the links of whatever is selected.
pub fn lines(
    time: Res<Time>,
    space: Option<Res<Space>>,
    mind: Res<Mind>,
    frame: Res<Frame>,
    camera: Single<&Transform, With<Camera3d>>,
    mut gizmos: Gizmos,
) {
    let Some(space) = space else { return };
    let u = &space.u;
    if frame.seen.len() != u.things.len() || mind.looks.len() != u.things.len() {
        return;
    }
    let point = space.look_point();
    let busy = mind.looks.contains(&Look::Dim) || mind.gather;

    for &t in space.layout.bodies() {
        let (seen, spot, placed) = (&frame.seen[t], &space.layout.spots[t], &space.placed[t]);
        let reach = seen.px / spot.body as f32 * spot.extent as f32;
        if u.things[t].children.is_empty() || reach < 26.0 || seen.pull > 0.0 {
            continue;
        }
        // Fade in as they get bigger, and out again once they are wider than the window.
        let near = ((reach - 26.0) / 160.0).clamp(0.0, 1.0);
        let far = 1.0 - ((reach - 700.0) / 1900.0).clamp(0.0, 1.0);
        let alpha = near * far * if busy { 0.35 } else { 1.0 };
        let mut ring = |radius: f64, c: LinearRgba| {
            let steps = 128;
            gizmos.linestrip(
                (0..=steps).map(|i| {
                    let (sin, cos) =
                        (f64::from(i) / f64::from(steps) * std::f64::consts::TAU).sin_cos();
                    let offset = bevy::math::DVec3::new(radius * cos, 0.0, radius * sin);
                    ((placed.pos + placed.rot * offset * placed.scale - point) * frame.k).as_vec3()
                }),
                c,
            );
        };
        for r in &space.layout.rings[t] {
            ring(*r, palette::QUIET.line(0.5, 0.11 * alpha));
        }
        let boxes = u.things[t].children.iter().filter(|c| !u.things[**c].is_file());
        let crowd = (12.0 / boxes.clone().count().max(1) as f32).min(1.0);
        for &c in boxes {
            let hue = if u.things[c].is_crate() { palette::STAR } else { palette::FOLDER };
            ring(space.layout.spots[c].orbit, hue.line(0.6, 0.15 * alpha * crowd));
        }
    }

    for &(a, b) in &space.sky.figures {
        let faded = mind.looks[a] == Look::Dim || mind.looks[b] == Look::Dim;
        let hue = palette::thing(&u.things[a]);
        let shown = space.sky.shown[a].min(space.sky.shown[b])
            * (1.0 - frame.seen[a].pull.max(frame.seen[b].pull));
        let c = hue.line(0.8, shown * if faded { 0.07 } else { 0.26 });
        gizmos.line(frame.seen[a].pos, frame.seen[b].pos, c);
    }

    let up = camera.rotation * Vec3::Y;
    let clock = time.elapsed_secs();
    let mut link = |a: ThingId, b: ThingId, hue: Rgb, strength: f32, alpha: f32| {
        let (from, to) = (frame.seen[a].pos, frame.seen[b].pos);
        let bend = (from + to) / 2.0 + up * from.distance(to) * 0.13;
        // Bright pulses run along the line from the thing that has the property to its value.
        let phase = (clock * 0.45 + (a * 7 + b * 13) as f32 * 0.137).fract() * 1.3 - 0.15;
        gizmos.linestrip_gradient((0..=36).map(|i| {
            let s = i as f32 / 36.0;
            let p = from * (1.0 - s) * (1.0 - s) + bend * 2.0 * s * (1.0 - s) + to * s * s;
            let pulse = (-((s - phase) * 13.0).powi(2)).exp();
            (p, Color::from(hue.line(strength * (1.0 + pulse * 3.5), alpha * (0.6 + pulse))))
        }));
    };
    if !mind.path.is_empty() {
        for pair in mind.path.windows(2) {
            link(pair[0], pair[1], palette::ACCENT, 2.2, 0.95);
        }
    } else if !mind.gather {
        let show =
            |t: ThingId, alpha: f32, link: &mut dyn FnMut(ThingId, ThingId, Rgb, f32, f32)| {
                // Too many lines at once would hide what they join.
                let all: Vec<_> = links(u, t)
                    .filter(|l| frame.seen[l.other].screen.is_some() || !u.things[l.other].is_sky())
                    .collect();
                let alpha = alpha * (30.0 / all.len() as f32).clamp(0.18, 1.0);
                for l in all.iter().take(500) {
                    let sky = if u.things[t].is_sky() { t } else { l.other };
                    let hue = palette::thing(&u.things[sky]);
                    let (a, b) = if l.outward { (t, l.other) } else { (l.other, t) };
                    link(a, b, hue, 1.3, alpha);
                }
            };
        if let Some(t) = mind.selected {
            show(t, 0.85, &mut link);
        }
        if let Some(t) = mind.hovered.filter(|t| Some(*t) != mind.selected) {
            show(t, 0.45, &mut link);
        }
    }

    // A thread from each gathered result back to where it lives.
    if mind.gather {
        for h in mind.hits.iter().take(GATHER) {
            let t = h.thing;
            if u.things[t].is_sky() || frame.seen[t].pull < 0.05 {
                continue;
            }
            let home = ((space.placed[t].pos - point) * frame.k).as_vec3();
            let c = palette::thing(&u.things[t]);
            gizmos.line_gradient(
                frame.seen[t].pos,
                home,
                c.line(0.9, 0.34 * frame.seen[t].pull),
                c.line(0.9, 0.03),
            );
        }
    }
}
