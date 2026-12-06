//! Static scene rendering for both game runners and the editor.

use bevy::{core_pipeline::tonemapping::Tonemapping, prelude::*, render::view::DebandDither};
use steelgum::SceneObject;

mod bound;
mod box_mesh;
mod environment;
mod grid;
mod lights;
mod model;
mod pbr;
#[cfg(feature = "live-reload")]
mod reload;
mod surface;
mod texture;
pub use bound::{BoundModel, BoundModelError, SceneModels, bound_model_transform};
pub use box_mesh::box_mesh;
pub use environment::{SceneLighting, dress_camera, dress_camera_in, sky_box};
pub use grid::{EnclosureGuide, enclosure_grid};
pub use lights::{SceneLight, SceneLightParts, SceneLightSource, scene_light};
pub use model::{ModelPart, PreviewError, PreviewMaterials, static_model_parts};
pub use pbr::{SlotImages, standard_material};
#[cfg(feature = "live-reload")]
pub use reload::{DisplayedScene, SceneReloadPlugin};
pub use surface::{SurfaceError, SurfaceMaterials};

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

/// The shared assets that turn scene objects into meshes.
pub struct SceneAssets<'a> {
    /// A unit cube for objects drawn in a flat colour.
    pub cube: Handle<Mesh>,
    pub meshes: &'a mut Assets<Mesh>,
    pub materials: &'a mut Assets<StandardMaterial>,
    pub surfaces: &'a SurfaceMaterials,
}

/// An authored box, drawn with its surface material or its flat colour.
///
/// A textured object gets its own unit cube whose UVs follow its size, so
/// its transform can still scale it like the shared cube. An object naming a
/// material the library lacks is drawn magenta; validate scenes with
/// `steelgum::materials::check_references` first.
pub fn scene_mesh(
    object: &SceneObject,
    assets: &mut SceneAssets<'_>,
    unlit: bool,
) -> (
    SceneMesh,
    Mesh3d,
    MeshMaterial3d<StandardMaterial>,
    Transform,
) {
    let (material, uv) = assets.surfaces.material_for(object, unlit);
    let mesh = match uv {
        Some(uv) => assets.meshes.add(box_mesh(object.center, object.size, uv)),
        None => assets.cube.clone(),
    };
    (
        SceneMesh {
            id: object.id.clone(),
            rest_y: object.center[1],
        },
        Mesh3d(mesh),
        MeshMaterial3d(assets.materials.add(material)),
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
    // An object without a rotation is not turned.
    let Some(rotation) = rotation else {
        return Quat::IDENTITY;
    };
    let [pitch, yaw, roll] = rotation.map(f32::to_radians);
    Quat::from_euler(EulerRot::YXZ, yaw, pitch, roll)
}

/// A quaternion as a scene-format rotation `[x, y, z]` in degrees, the
/// inverse of [`authored_rotation`].
pub fn rotation_degrees(rotation: Quat) -> [f32; 3] {
    let (yaw, pitch, roll) = rotation.to_euler(EulerRot::YXZ);
    [pitch, yaw, roll].map(f32::to_degrees)
}
