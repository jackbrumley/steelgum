//! Bevy lights, sky and fog for a scene's resolved [`Lighting`].
//!
//! The game runner and the editor viewport both turn the same
//! `steelgum::environment::Lighting` into Bevy resources and components
//! here, so a scene looks the same in the editor and in the game.

use bevy::asset::RenderAssetUsages;
use bevy::camera::Exposure;
use bevy::light::Skybox;
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;
use bevy::render::render_resource::{
    Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
};
use steelgum::environment::{Lighting, SkyColors};

/// Texels along each edge of a generated sky cube face. A gradient has no
/// detail, so a small face filters smoothly.
const SKY_FACE: u32 = 32;

/// The global light of a scene: the clear colour, ambient light and sun.
pub struct SceneLighting {
    /// The sky colour at the horizon, shown wherever a gradient sky is not drawn.
    pub background: ClearColor,
    pub ambient: GlobalAmbientLight,
    pub sun: (DirectionalLight, Transform),
    pub fog: Option<DistanceFog>,
}

impl From<Lighting> for SceneLighting {
    fn from(lighting: Lighting) -> Self {
        let sun = lighting.sun;
        Self {
            background: ClearColor(srgb(lighting.sky.horizon)),
            ambient: GlobalAmbientLight {
                color: srgb(lighting.ambient_color),
                brightness: lighting.ambient_brightness,
                ..default()
            },
            sun: (
                DirectionalLight {
                    color: srgb(sun.color),
                    illuminance: sun.illuminance,
                    shadow_maps_enabled: sun.shadows,
                    ..default()
                },
                Transform::from_translation(Vec3::from_array(sun.from))
                    .looking_at(Vec3::ZERO, up_for(sun.from)),
            ),
            fog: lighting.fog.map(|fog| DistanceFog {
                color: srgb(fog.color),
                directional_light_color: Color::NONE,
                directional_light_exponent: 8.,
                falloff: FogFalloff::Linear {
                    start: fog.start,
                    end: fog.end,
                },
            }),
        }
    }
}

/// A sky that is not one flat colour, as a skybox for a 3D camera. `None`
/// for a flat sky, which the clear colour draws.
pub fn sky_box(sky: SkyColors, images: &mut Assets<Image>) -> Option<Skybox> {
    if sky.flat() {
        return None;
    }
    Some(Skybox {
        image: Some(images.add(sky_cube(sky))),
        // Cancel the camera's default exposure, so the sky shows its
        // authored colours as the clear colour does.
        brightness: 1. / Exposure::default().exposure(),
        rotation: Quat::IDENTITY,
    })
}

/// Give a 3D camera the scene's sky and fog, or take them away.
pub fn dress_camera(
    camera: &mut EntityCommands<'_>,
    fog: Option<DistanceFog>,
    sky: Option<Skybox>,
) {
    match fog {
        Some(fog) => camera.insert(fog),
        None => camera.remove::<DistanceFog>(),
    };
    match sky {
        Some(sky) => camera.insert(sky),
        None => camera.remove::<Skybox>(),
    };
}

/// [`dress_camera`] for a camera reached through the world, as the editor
/// viewport does.
pub fn dress_camera_in(
    camera: &mut EntityWorldMut<'_>,
    fog: Option<DistanceFog>,
    sky: Option<Skybox>,
) {
    match fog {
        Some(fog) => camera.insert(fog),
        None => camera.remove::<DistanceFog>(),
    };
    match sky {
        Some(sky) => camera.insert(sky),
        None => camera.remove::<Skybox>(),
    };
}

/// A cube map whose texels blend from the horizon colour at and below the
/// horizon to the zenith colour straight up.
fn sky_cube(sky: SkyColors) -> Image {
    let mut data = Vec::with_capacity((SKY_FACE * SKY_FACE * 6 * 4) as usize);
    // Faces in cube order: +X, -X, +Y, -Y, +Z, -Z. Only the height of a
    // texel's direction matters, so each face needs its Y component alone.
    for face in 0..6 {
        for row in 0..SKY_FACE {
            for column in 0..SKY_FACE {
                let u = (column as f32 + 0.5) / SKY_FACE as f32 * 2. - 1.;
                let v = (row as f32 + 0.5) / SKY_FACE as f32 * 2. - 1.;
                let direction = match face {
                    2 => Vec3::new(u, 1., v),
                    3 => Vec3::new(u, -1., -v),
                    _ => Vec3::new(u, -v, 1.),
                };
                let height = direction.normalize().y.max(0.);
                let [r, g, b] = blend(sky.horizon, sky.zenith, height.sqrt());
                data.extend_from_slice(&[r, g, b, 255]);
            }
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: SKY_FACE,
            height: SKY_FACE,
            depth_or_array_layers: 6,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::Cube),
        ..default()
    });
    image
}

fn blend(from: [u8; 3], to: [u8; 3], amount: f32) -> [u8; 3] {
    std::array::from_fn(|channel| {
        let (from, to) = (f32::from(from[channel]), f32::from(to[channel]));
        (from + (to - from) * amount).round() as u8
    })
}

/// An up vector that is not parallel to a light straight overhead.
fn up_for(from: [f32; 3]) -> Vec3 {
    if from[0].abs() < 1e-4 && from[2].abs() < 1e-4 {
        Vec3::Z
    } else {
        Vec3::Y
    }
}

fn srgb([r, g, b]: [u8; 3]) -> Color {
    Color::srgb_u8(r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use steelgum::environment::DEFAULT_LIGHTING;

    #[test]
    fn a_flat_sky_needs_no_skybox_and_a_gradient_gets_one() {
        let mut images = Assets::<Image>::default();
        assert!(sky_box(DEFAULT_LIGHTING.sky, &mut images).is_none());
        let gradient = SkyColors {
            zenith: [40, 90, 200],
            horizon: [200, 220, 240],
        };
        let sky = sky_box(gradient, &mut images).expect("a gradient sky");
        let image = images
            .get(sky.image.as_ref().expect("a sky image"))
            .expect("the cube is stored");
        assert_eq!(image.texture_descriptor.size.depth_or_array_layers, 6);
    }

    #[test]
    fn the_sun_and_fog_follow_the_lighting() {
        let mut lighting = DEFAULT_LIGHTING;
        lighting.sun.from = [0., 1., 0.];
        lighting.fog = Some(steelgum::environment::Fog {
            color: [10, 20, 30],
            start: 5.,
            end: 50.,
        });
        let scene = SceneLighting::from(lighting);
        let forward = scene.sun.1.forward();
        assert!(
            forward.y < -0.99,
            "the sun shines straight down: {forward:?}"
        );
        assert!(matches!(
            scene.fog.map(|fog| fog.falloff),
            Some(FogFalloff::Linear { start, end }) if start == 5. && end == 50.
        ));
    }
}
