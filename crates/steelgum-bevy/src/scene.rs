//! Static scene rendering for both game runners and the editor.

use bevy::{
    core_pipeline::tonemapping::Tonemapping, ecs as bevy_ecs, prelude::*,
    render::view::DebandDither,
};
use steelgum::{SceneObject, rendering::RenderEnvironment};

mod grid;
mod model;
pub use grid::{EnclosureGuide, enclosure_grid};
pub use model::{ModelPart, static_model_parts};

pub struct SceneLighting {
    pub background: ClearColor,
    pub ambient: GlobalAmbientLight,
    pub sun: (DirectionalLight, Transform),
}

impl From<RenderEnvironment> for SceneLighting {
    fn from(environment: RenderEnvironment) -> Self {
        let [r, g, b] = environment.background;
        Self {
            background: ClearColor(Color::srgb_u8(r, g, b)),
            ambient: GlobalAmbientLight {
                brightness: environment.ambient_brightness,
                ..default()
            },
            sun: (
                DirectionalLight {
                    color: Color::srgb_u8(
                        environment.sun_color[0],
                        environment.sun_color[1],
                        environment.sun_color[2],
                    ),
                    illuminance: environment.sun_illuminance,
                    shadow_maps_enabled: environment.sun_shadows,
                    ..default()
                },
                Transform::from_translation(Vec3::from_array(environment.sun_from))
                    .looking_at(Vec3::ZERO, Vec3::Y),
            ),
        }
    }
}

pub fn camera_style(shaded: bool) -> (Tonemapping, DebandDither) {
    if shaded {
        (Tonemapping::default(), DebandDither::Enabled)
    } else {
        (Tonemapping::None, DebandDither::Disabled)
    }
}

#[derive(Component)]
pub struct SceneMesh {
    pub id: String,
    pub rest_y: f32,
}

pub fn scene_mesh(
    object: &SceneObject,
    cube: Handle<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    unlit: bool,
) -> (
    SceneMesh,
    Mesh3d,
    MeshMaterial3d<StandardMaterial>,
    Transform,
) {
    let [r, g, b] = object.color;
    (
        SceneMesh {
            id: object.id.clone(),
            rest_y: object.center[1],
        },
        Mesh3d(cube),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgb_u8(r, g, b),
            perceptual_roughness: 0.9,
            unlit,
            ..default()
        })),
        Transform::from_translation(Vec3::from_array(object.center))
            .with_rotation(scene_rotation(object))
            .with_scale(Vec3::from_array(object.size)),
    )
}

/// An object's authored rotation: yaw, then pitch, then roll, as the scene
/// format defines it.
pub fn scene_rotation(object: &SceneObject) -> Quat {
    authored_rotation(object.rotation)
}

/// A scene-format rotation `[x, y, z]` in degrees as a quaternion.
pub fn authored_rotation(rotation: Option<[f32; 3]>) -> Quat {
    let [pitch, yaw, roll] = rotation.unwrap_or_default().map(f32::to_radians);
    Quat::from_euler(EulerRot::YXZ, yaw, pitch, roll)
}
