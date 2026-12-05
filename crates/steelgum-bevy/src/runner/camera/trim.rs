//! Trimmed twins of the subject's skinned meshes, for rigs that hide
//! joints: the twin leaves out every triangle bound to the hidden joints
//! (`steelgum::camera::hidden`) and goes on the layer only those rigs see,
//! while the full mesh moves to the full-body layer every other camera and
//! the sun see, so the body keeps its whole shadow.

use bevy::camera::visibility::{NoFrustumCulling, RenderLayers};
use bevy::light::NotShadowCaster;
use bevy::mesh::skinning::SkinnedMesh;
use bevy::mesh::{Indices, VertexAttributeValues};
use bevy::prelude::*;
use steelgum::camera::JointSet;
use steelgum::camera::hidden::{Skin, joint_indices};
use steelgum_platform::error_chain::ErrorChain;

use super::{LayerPlan, SubjectMesh};

/// A subject mesh whose twins exist, or that cannot have any.
#[derive(Component)]
pub(super) struct Trimmed;

/// A subject mesh still waiting for its twins: its entity, mesh, skin and material.
type Untrimmed<'a> = (
    Entity,
    &'a Mesh3d,
    &'a SkinnedMesh,
    Option<&'a MeshMaterial3d<StandardMaterial>>,
);

/// Give each subject mesh its trimmed twins once its mesh has loaded.
pub(super) fn subject_meshes(
    mut commands: Commands,
    plan: Res<LayerPlan>,
    mut meshes: ResMut<Assets<Mesh>>,
    subject_meshes: Query<Untrimmed, (With<SubjectMesh>, Without<Trimmed>)>,
    names: Query<&Name>,
) {
    let Some(full_body) = plan.full_body() else {
        return;
    };
    for (entity, mesh, skin, material) in &subject_meshes {
        let Some(source) = meshes.get(&mesh.0) else {
            // Still loading: try again next frame.
            continue;
        };
        let joint_names: Option<Vec<&str>> = skin
            .joints
            .iter()
            .map(|joint| names.get(*joint).ok().map(Name::as_str))
            .collect();
        let twins: Result<Vec<(Mesh, usize)>, String> = joint_names
            .ok_or_else(|| "a joint of its skin has no Name".to_owned())
            .and_then(|joint_names| {
                plan.joint_sets()
                    .iter()
                    .map(|(set, layer)| Ok((trimmed(source, &joint_names, set)?, *layer)))
                    .collect()
            });
        commands.entity(entity).insert(Trimmed);
        let twins = match twins {
            Ok(twins) => twins,
            Err(problem) => {
                steelgum_platform::log::error(format_args!(
                    "Steelgum runner: subject mesh {entity}: {problem}; first-person rigs see it whole"
                ));
                continue;
            }
        };
        commands
            .entity(entity)
            .insert(RenderLayers::layer(full_body));
        for (twin, layer) in twins {
            let mut spawned = commands.spawn((
                Mesh3d(meshes.add(twin)),
                skin.clone(),
                Transform::default(),
                RenderLayers::layer(layer),
                NotShadowCaster,
                // A skinned twin's bounds follow its joints, not its entity.
                NoFrustumCulling,
                ChildOf(entity),
            ));
            if let Some(material) = material {
                spawned.insert(material.clone());
            }
        }
    }
}

/// A copy of `source` without the triangles bound to `set`'s joints.
fn trimmed(source: &Mesh, joint_names: &[&str], set: &JointSet) -> Result<Mesh, String> {
    let hidden = joint_indices(joint_names, &set.joints)?;
    let joints = match source.try_attribute_option(Mesh::ATTRIBUTE_JOINT_INDEX) {
        Ok(Some(VertexAttributeValues::Uint16x4(joints))) => joints,
        Ok(_) => return Err("it has no 16-bit joint indices".into()),
        Err(error) => {
            return Err(format!(
                "its joint indices are unreadable: {}",
                ErrorChain(&error)
            ));
        }
    };
    let weights = match source.try_attribute_option(Mesh::ATTRIBUTE_JOINT_WEIGHT) {
        Ok(Some(VertexAttributeValues::Float32x4(weights))) => weights,
        Ok(_) => return Err("it has no joint weights".into()),
        Err(error) => {
            return Err(format!(
                "its joint weights are unreadable: {}",
                ErrorChain(&error)
            ));
        }
    };
    let indices: Vec<u32> = match source.indices() {
        Some(Indices::U16(indices)) => indices.iter().map(|&index| u32::from(index)).collect(),
        Some(Indices::U32(indices)) => indices.clone(),
        None => return Err("it has no index buffer".into()),
    };
    let skin = Skin {
        joints,
        weights: weights.as_slice(),
    };
    let mut twin = source.clone();
    twin.insert_indices(Indices::U32(skin.kept_triangles(
        &indices,
        &hidden,
        set.joint_weight,
    )));
    Ok(twin)
}

#[cfg(test)]
mod tests {
    use bevy::asset::RenderAssetUsages;
    use bevy::mesh::PrimitiveTopology;

    use super::*;

    #[test]
    fn a_twin_leaves_out_the_triangles_of_hidden_joints() {
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0f32; 3]; 4]);
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_JOINT_INDEX,
            VertexAttributeValues::Uint16x4(vec![[0; 4], [0; 4], [0; 4], [1, 0, 0, 0]]),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, vec![[1f32, 0., 0., 0.]; 4]);
        mesh.insert_indices(Indices::U16(vec![0, 1, 2, 1, 2, 3]));
        let set = JointSet {
            joints: vec!["head".into()],
            joint_weight: 0.5,
        };
        let twin = trimmed(&mesh, &["spine", "head"], &set).expect("a twin");
        assert_eq!(
            twin.indices()
                .map(|indices| indices.iter().collect::<Vec<_>>()),
            Some(vec![0, 1, 2])
        );
        let unknown = trimmed(&mesh, &["spine"], &set).expect_err("no head joint");
        assert!(unknown.contains("\"head\""), "{unknown}");
    }
}
