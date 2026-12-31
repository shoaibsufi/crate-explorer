//! Every picture in the app is worked out here, so there are no image files to load.

use bevy::{
    asset::RenderAssetUsages,
    image::{Image, ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    math::Vec3,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

use half::f16;

use crate::layout::hash;

/// The three ways a dataset can look.
const STYLES: u32 = 3;

fn image(width: u32, height: u32, data: Vec<u8>, wrap: bool) -> Image {
    let mut image = Image::new(
        Extent3d { width, height, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: if wrap { ImageAddressMode::Repeat } else { ImageAddressMode::ClampToEdge },
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        ..ImageSamplerDescriptor::default()
    });
    image
}

/// The same as [`image`], but fine enough for soft light. With only 256 steps you would see rings.
fn soft_image(size: u32, strengths: Vec<f32>) -> Image {
    let one = f16::from_f32(1.0).to_le_bytes();
    let data = strengths
        .into_iter()
        .flat_map(|a| [one, one, one, f16::from_f32(a).to_le_bytes()].concat())
        .collect();
    let mut image = image(1, 1, vec![0; 4], false);
    image.texture_descriptor.size =
        Extent3d { width: size, height: size, depth_or_array_layers: 1 };
    image.texture_descriptor.format = TextureFormat::Rgba16Float;
    image.data = Some(data);
    image
}

/// A white picture whose strength depends on the distance from the middle, from 0 to 1 at the edge.
fn round(size: u32, strength: impl Fn(f32, f32, f32) -> f32) -> Image {
    let mut strengths = Vec::with_capacity((size * size) as usize);
    for y in 0..size {
        for x in 0..size {
            let px = (x as f32 + 0.5) / size as f32 * 2.0 - 1.0;
            let py = (y as f32 + 0.5) / size as f32 * 2.0 - 1.0;
            strengths.push(strength(px.hypot(py), px, py).clamp(0.0, 1.0));
        }
    }
    soft_image(size, strengths)
}

/// Soft light around a star.
pub fn glow() -> Image {
    round(256, |r, _, _| {
        let fade = (1.0 - r).max(0.0);
        fade * fade * (0.55 * (-r * 5.0).exp() * 2.2 + 0.18 * fade)
    })
}

/// How much of the [`air`] picture is taken up by the planet itself.
pub const AIR_BODY: f32 = 0.72;

/// The thin bright edge around a planet.
pub fn air() -> Image {
    round(256, |r, _, _| {
        let fade = ((1.0 - r) / (1.0 - AIR_BODY)).clamp(0.0, 1.0);
        let rise = ((r - (AIR_BODY - 0.05)) / 0.05).clamp(0.0, 1.0);
        rise * fade.powi(3) * 0.75
    })
}

/// The edge of the bubble around a nested crate.
pub fn bubble() -> Image {
    round(512, |r, px, py| {
        let edge = 0.965;
        let outside = ((r - edge) / 0.012).clamp(0.0, 1.0);
        let inner = (r / edge).min(1.0).powi(14) * 0.55 + (r / edge).min(1.0).powi(3) * 0.05;
        // A soft highlight on the upper left, as on glass.
        let shine = (-((px + 0.5).powi(2) + (py + 0.62).powi(2)) * 26.0).exp() * 0.22;
        (inner + shine) * (1.0 - outside)
    })
}

/// An identifier in the sky.
pub fn glint() -> Image {
    round(128, |r, px, py| {
        let core = (1.0 - ((r - 0.13) / 0.07).clamp(0.0, 1.0)).powi(2);
        let halo = (1.0 - r).max(0.0).powi(4) * 0.4;
        let ray =
            |a: f32, b: f32| (-(a * 26.0).powi(2)).exp() * (1.0 - b.abs()).max(0.0).powi(3) * 0.75;
        core + halo + ray(px, py) + ray(py, px)
    })
}

/// A picture to wrap around a globe. `paint` is given a point on a ball one unit wide.
fn globe(width: u32, height: u32, paint: impl Fn(Vec3, f32) -> Vec3) -> Image {
    use std::f32::consts::{PI, TAU};
    let mut data = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        let down = (y as f32 + 0.5) / height as f32 * PI;
        for x in 0..width {
            let round = (x as f32 + 0.5) / width as f32 * TAU;
            let p = Vec3::new(down.sin() * round.cos(), down.cos(), down.sin() * round.sin());
            let c = paint(p, p.y).clamp(Vec3::ZERO, Vec3::ONE) * 255.0;
            data.extend([c.x as u8, c.y as u8, c.z as u8, 255]);
        }
    }
    image(width, height, data, true)
}

/// The surface of a dataset. `tint` comes from the kind of file it holds most of, and the rest
/// comes from its name, so a dataset looks the same each time.
pub fn planet(name: &str, tint: Vec3) -> Image {
    let seed = hash(name);
    let part = |shift: u32| ((seed >> shift) & 0xff) as f32 / 255.0;
    let offset = Vec3::new(part(0), part(8), part(16)) * 60.0;
    let warm = Vec3::new(0.93, 0.80, 0.62);
    let cool = Vec3::new(0.62, 0.74, 0.80);
    let light = tint.lerp(warm.lerp(cool, part(4)), 0.45);
    let deep = tint * Vec3::new(0.26, 0.29, 0.34);
    let mid = tint.lerp(Vec3::splat(0.4), 0.25) * 0.72;
    match seed % STYLES {
        // Bands of cloud.
        0 => {
            let bands = 5.0 + part(12) * 6.0;
            globe(512, 256, move |p, up| {
                let swirl = fbm(p * 2.4 + offset, 4) - 0.5;
                let band = ((up + swirl * 0.24) * bands).sin() * 0.5 + 0.5;
                let fine = fbm(Vec3::new(p.x * 2.0, p.y * 16.0, p.z * 2.0) + offset, 3);
                mid.lerp(light, band).lerp(deep, (fine - 0.42).max(0.0) * 1.5)
            })
        }
        // Land and sea.
        1 => globe(512, 256, move |p, up| {
            let height = fbm(p * 1.9 + offset, 6);
            let shore = ((height - 0.5) * 22.0).clamp(0.0, 1.0);
            let sea = deep.lerp(mid, (height * 1.5 - 0.25).clamp(0.0, 1.0) * 0.6);
            let land = mid.lerp(light, ((height - 0.5) * 5.0).clamp(0.0, 1.0));
            let ice = ((up.abs() + (height - 0.5) * 0.5 - 0.84) * 14.0).clamp(0.0, 1.0);
            sea.lerp(land, shore).lerp(Vec3::new(0.90, 0.93, 0.94), ice)
        }),
        // Rock with ridges.
        _ => globe(512, 256, move |p, _| {
            let ridge = 1.0 - (fbm(p * 2.6 + offset, 5) * 2.0 - 1.0).abs() * 2.6;
            let dust = fbm(p * 7.0 + offset, 3);
            deep.lerp(mid, dust * 1.1).lerp(light, ridge.clamp(0.0, 1.0).powi(2) * 0.85)
        }),
    }
}

/// The surface of a crate's star.
pub fn star() -> Image {
    globe(512, 256, |p, _| {
        let cells = fbm(p * 7.0, 4);
        let spots = fbm(p * 2.0 + Vec3::splat(9.0), 3);
        let v = 0.62 + cells * 0.5 - (0.36 - spots).max(0.0) * 1.8;
        Vec3::new(v, v * v * 0.92, v * v * v * 0.80)
    })
}

/// Very faint clouds far behind everything.
pub fn backdrop() -> Image {
    globe(1024, 512, |p, up| {
        let cloud = fbm(p * 1.5 + Vec3::splat(4.0), 6);
        let veil = fbm(p * 3.2 + Vec3::splat(17.0), 5);
        // A band across the sky, like the Milky Way.
        let tilt = (p.x * 0.42 + up * 0.88 + p.z * 0.2).abs();
        let band = (1.0 - tilt * 1.7).max(0.0).powi(2);
        let dust = ((cloud - 0.42) * 2.6).clamp(0.0, 1.0) * (0.25 + band * 1.15);
        let teal = Vec3::new(0.035, 0.135, 0.150);
        let rust = Vec3::new(0.200, 0.105, 0.060);
        let base = Vec3::new(0.020, 0.033, 0.047);
        base + teal.lerp(rust, ((veil - 0.40) * 3.6).clamp(0.0, 1.0)) * dust * 0.85
    })
}

/// Smooth noise from 0 to 1, with `octaves` levels of detail.
fn fbm(p: Vec3, octaves: u32) -> f32 {
    let (mut sum, mut size, mut total, mut p) = (0.0, 0.5, 0.0, p);
    for _ in 0..octaves {
        sum += noise(p) * size;
        total += size;
        size *= 0.5;
        p = p * 2.03 + Vec3::splat(11.7);
    }
    sum / total
}

fn noise(p: Vec3) -> f32 {
    let cell = p.floor();
    let f = p - cell;
    let f = f * f * (Vec3::splat(3.0) - 2.0 * f);
    let c = cell.as_ivec3();
    let corner = |x: i32, y: i32, z: i32| {
        let mut h = (c.x + x).wrapping_mul(0x1f1f_1f1f)
            ^ (c.y + y).wrapping_mul(0x5f35_6495)
            ^ (c.z + z).wrapping_mul(0x2545_f491);
        h ^= h >> 13;
        h = h.wrapping_mul(0x5bd1_e995);
        h ^= h >> 15;
        (h & 0xffff) as f32 / 65535.0
    };
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let row = |y, z| mix(corner(0, y, z), corner(1, y, z), f.x);
    mix(mix(row(0, 0), row(1, 0), f.y), mix(row(0, 1), row(1, 1), f.y), f.z)
}
