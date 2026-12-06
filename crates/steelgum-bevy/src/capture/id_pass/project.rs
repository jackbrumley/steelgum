//! Each drawn scene object's triangles in the ID camera's clip space, for
//! counting the pixels it would cover if nothing stood in front of it.
//!
//! Positions come from the mesh assets on the CPU and the transforms of
//! this frame. A skinned mesh is projected in its rest pose; scene objects
//! and their bound models are not skinned.

use std::collections::{BTreeMap, HashMap};

use bevy::ecs::system::SystemParam;
use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};
use bevy::prelude::*;
use bevy::render::render_resource::Face;
use steelgum::capture::visibility::{ClipTriangle, DrawnObject, UNLISTED_CODE};

use super::{IdPassCamera, IdProxy};

#[derive(SystemParam)]
pub(super) struct Drawn<'w, 's> {
    camera: Query<'w, 's, (&'static Camera, &'static GlobalTransform), With<IdPassCamera>>,
    proxies: Query<
        'w,
        's,
        (
            &'static IdProxy,
            &'static ChildOf,
            &'static InheritedVisibility,
        ),
    >,
    owners: Query<
        'w,
        's,
        (
            &'static Mesh3d,
            &'static GlobalTransform,
            Option<&'static MeshMaterial3d<StandardMaterial>>,
        ),
    >,
    meshes: Res<'w, Assets<Mesh>>,
    materials: Res<'w, Assets<StandardMaterial>>,
}

impl Drawn<'_, '_> {
    /// Every scene object with a proxy the ID camera draws, by code.
    pub(super) fn objects(
        &self,
        camera: Entity,
        codes: &HashMap<String, u32>,
    ) -> Result<Vec<DrawnObject>, String> {
        let (camera, eye) = self
            .camera
            .get(camera)
            .map_err(|_| "The ID pass camera is missing".to_owned())?;
        let clip_from_world = camera.clip_from_view() * eye.to_matrix().inverse();
        let ids: HashMap<u32, &str> = codes
            .iter()
            .map(|(id, code)| (*code, id.as_str()))
            .collect();
        let mut triangles: BTreeMap<u32, Vec<ClipTriangle>> = BTreeMap::new();
        for (proxy, owner, visibility) in &self.proxies {
            if proxy.code == UNLISTED_CODE || !visibility.get() {
                continue;
            }
            let Ok((mesh, place, material)) = self.owners.get(owner.parent()) else {
                continue;
            };
            let Some(mesh) = self.meshes.get(&mesh.0) else {
                continue;
            };
            let material = material.and_then(|material| self.materials.get(&material.0));
            let two_sided = cull_of(material).is_none();
            let clip_from_mesh = clip_from_world * place.to_matrix();
            mesh_triangles(mesh, clip_from_mesh, two_sided, |triangle| {
                triangles.entry(proxy.code).or_default().push(triangle);
            });
        }
        triangles
            .into_iter()
            .map(|(code, triangles)| {
                let id = ids
                    .get(&code)
                    .ok_or_else(|| format!("ID pass code {code} names no scene object"))?;
                Ok(DrawnObject {
                    id: (*id).to_owned(),
                    code,
                    triangles,
                })
            })
            .collect()
    }
}

/// Call `add` with each triangle of a triangle-list mesh in clip space.
/// Other topologies draw lines or points, which cover no area.
fn mesh_triangles(
    mesh: &Mesh,
    clip_from_mesh: Mat4,
    two_sided: bool,
    mut add: impl FnMut(ClipTriangle),
) {
    if mesh.primitive_topology() != PrimitiveTopology::TriangleList {
        return;
    }
    let Some(VertexAttributeValues::Float32x3(positions)) =
        mesh.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        return;
    };
    let corner = |index: usize| {
        positions
            .get(index)
            .map(|position| (clip_from_mesh * Vec3::from_array(*position).extend(1.0)).to_array())
    };
    let indices: Vec<usize> = match mesh.indices() {
        Some(Indices::U16(indices)) => indices.iter().map(|index| usize::from(*index)).collect(),
        Some(Indices::U32(indices)) => indices.iter().map(|index| *index as usize).collect(),
        None => (0..positions.len()).collect(),
    };
    for corners in indices.as_chunks::<3>().0 {
        if let (Some(a), Some(b), Some(c)) =
            (corner(corners[0]), corner(corners[1]), corner(corners[2]))
        {
            add(ClipTriangle {
                corners: [a, b, c],
                two_sided,
            });
        }
    }
}

/// Face culling the proxy copies from its mesh's material: back faces
/// unless the material says otherwise.
pub(super) fn cull_of(material: Option<&StandardMaterial>) -> Option<Face> {
    match material {
        Some(material) => material.cull_mode,
        None => Some(Face::Back),
    }
}
