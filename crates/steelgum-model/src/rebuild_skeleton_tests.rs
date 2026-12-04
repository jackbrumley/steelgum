//! Rebuilding a flat skeleton, like a game export that writes every joint as a
//! root, back onto the hierarchical skeleton it came from.

use std::path::Path;

use glam::{Mat4, Quat, Vec3};
use serde_json::{Value, json};

use crate::glb::Glb;
use crate::inspect::{InspectOptions, inspect};
use crate::rebuild_skeleton::{
    ALIGNMENT_NODE, rebuild_skeleton, set_transform, write_inverse_binds,
};
use crate::skinning::{PosedPart, skin};
use crate::tests::column;
use crate::{Model, fixture};

/// The flat fixture's turn: a half turn about Y and a step along X, as a
/// game export might face its rig the other way.
pub(crate) fn turn() -> Mat4 {
    Mat4::from_rotation_translation(
        Quat::from_rotation_y(std::f32::consts::PI),
        Vec3::new(0.5, 0., 0.),
    )
}

/// The column with every joint a root at its model-space rest place, and
/// mesh, joints and inverse binds moved by `turn`. Its clip is dropped.
pub(crate) fn flat_column(turn: Mat4) -> Vec<u8> {
    let bytes = fixture::column();
    let model = Model::from_slice(&bytes, Path::new(".")).unwrap();
    let world = model.rest_nodes();
    let joints = model.joint_nodes();
    let mut glb = Glb::parse(&bytes).unwrap();
    let document = &mut glb.document;
    let nodes = document["nodes"].as_array_mut().unwrap();
    for (index, node) in nodes.iter_mut().enumerate() {
        if joints.contains(&index) {
            node.as_object_mut().unwrap().remove("children");
            set_transform(node, turn * world[index]).unwrap();
        } else if let Some(children) = node.get_mut("children").and_then(Value::as_array_mut) {
            children.retain(|child| !joints.contains(&(child.as_u64().unwrap() as usize)));
        }
    }
    let mut roots = vec![json!(0)];
    roots.extend(joints.iter().map(|&joint| json!(joint)));
    document["scenes"] = json!([{ "nodes": roots }]);
    document.as_object_mut().unwrap().remove("animations");
    document["skins"][0]
        .as_object_mut()
        .unwrap()
        .remove("skeleton");
    let primitive = document["meshes"][0]["primitives"][0].clone();
    let position = primitive["attributes"]["POSITION"].as_u64().unwrap();
    rotate_floats(&mut glb, position, |v| turn.transform_point3(v));
    let target = primitive["targets"][0]["POSITION"].as_u64().unwrap();
    rotate_floats(&mut glb, target, |v| turn.transform_vector3(v));
    let inverse: Vec<f32> = model.skins[0]
        .inverse_bind
        .iter()
        .flat_map(|matrix| (*matrix * turn.inverse()).to_cols_array())
        .collect();
    write_inverse_binds(&mut glb, 0, &inverse).unwrap();
    glb.to_bytes().unwrap()
}

/// Rewrite a tightly packed VEC3 float accessor in place, and its bounds.
fn rotate_floats(glb: &mut Glb, accessor: u64, change: impl Fn(Vec3) -> Vec3) {
    let accessor = accessor as usize;
    let view = glb.document["accessors"][accessor]["bufferView"]
        .as_u64()
        .unwrap() as usize;
    let start = glb.document["bufferViews"][view]["byteOffset"]
        .as_u64()
        .unwrap_or(0) as usize;
    let count = glb.document["accessors"][accessor]["count"]
        .as_u64()
        .unwrap() as usize;
    let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for vertex in 0..count {
        let at = start + vertex * 12;
        let float = |axis: usize| at + axis * 4..at + axis * 4 + 4;
        let read = |axis: usize| f32::from_le_bytes(glb.binary[float(axis)].try_into().unwrap());
        let moved = change(Vec3::new(read(0), read(1), read(2)));
        (low, high) = (low.min(moved), high.max(moved));
        for (axis, value) in moved.to_array().into_iter().enumerate() {
            glb.binary[float(axis)].copy_from_slice(&value.to_le_bytes());
        }
    }
    glb.document["accessors"][accessor]["min"] = json!(low.to_array());
    glb.document["accessors"][accessor]["max"] = json!(high.to_array());
}

fn flat() -> Model {
    Model::from_slice(&flat_column(turn()), Path::new(".")).unwrap()
}

fn positions(parts: &[PosedPart]) -> Vec<Vec3> {
    parts
        .iter()
        .flat_map(|part| part.positions.clone())
        .collect()
}

fn largest_gap(a: &[Vec3], b: &[Vec3]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(a, b)| a.distance(*b))
        .fold(0., f32::max)
}

#[test]
fn checked_in_flat_fixture_matches_the_generator() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/column-flat.glb");
    let bytes = flat_column(turn());
    if std::env::var_os("STEELGUM_WRITE_FIXTURES").is_some() {
        std::fs::write(&path, &bytes).unwrap();
    }
    assert!(
        std::fs::read(&path).unwrap() == bytes,
        "column-flat.glb is stale; rerun with STEELGUM_WRITE_FIXTURES=1"
    );
}

#[test]
fn a_flat_rig_warns_and_estimates_its_tails() {
    let options = InspectOptions {
        joints_only: true,
        joint: None,
    };
    let report = inspect(&flat(), &options).unwrap();
    let skeleton = &report.skeleton;
    assert_eq!(skeleton.roots.len(), 3);
    assert!(skeleton.warnings[0].starts_with("no hierarchy: local-space clips will not retarget"));
    let joint = |name: &str| {
        skeleton
            .joints
            .iter()
            .find(|joint| joint.name == name)
            .unwrap()
    };
    // Turned a half turn and stepped 0.5 m along X, the spine stands at (0.5, 1, 0).
    assert_eq!(joint("hips").tail, Some([0.5, 1., 0.]));
    assert_eq!(joint("hips").length, Some(1.));
    assert!(joint("spine").tail_estimated);
    assert_eq!(joint("head").tail, None);
    // The hierarchical column has no warnings and its tails come from children.
    let column = inspect(&column(), &InspectOptions::default()).unwrap();
    assert!(column.skeleton.warnings.is_empty());
}

#[test]
fn rebuilding_the_skeleton_restores_the_hierarchy_and_keeps_the_bind_pose() {
    let (original, reference) = (flat(), column());
    let result = rebuild_skeleton(&flat_column(turn()), &reference).unwrap();
    let report = &result.report;
    assert_eq!((report.roots_before, report.roots_after), (3, 1));
    assert_eq!(report.matched, ["hips", "spine", "head"]);
    assert!(report.unmatched.is_empty() && report.reference_only.is_empty());
    assert!(
        (report.alignment.rotation_degrees - 180.).abs() < 1e-3,
        "{report:?}"
    );
    assert_eq!(report.alignment.node.as_deref(), Some(ALIGNMENT_NODE));
    assert!(report.joint_fit.max_position_error < 1e-4, "{report:?}");
    assert!(report.bind_pose_error < 1e-4, "{report:?}");

    let rebuilt = Model::from_slice(&result.glb, Path::new(".")).unwrap();
    let skeleton = rebuilt.skeleton().unwrap();
    assert_eq!(skeleton.joints()[2].parent, Some(1));
    // The same materials and mesh come through.
    assert_eq!(rebuilt.materials[0].name, original.materials[0].name);
    assert_eq!(
        rebuilt.meshes[0].primitives[0].indices,
        original.meshes[0].primitives[0].indices
    );

    // The reference's own clip now bends the rebuilt column as it bends the
    // reference, turned with it.
    let clip = reference.clip("Bend", &skeleton).unwrap();
    let world = skeleton.world(&clip.sample(&skeleton, 1.));
    let posed = positions(&skin(&rebuilt, &skeleton, &world).unwrap());
    let reference_skeleton = reference.skeleton().unwrap();
    let reference_world = reference_skeleton.world(&clip.sample(&reference_skeleton, 1.));
    let expected: Vec<Vec3> =
        positions(&skin(&reference, &reference_skeleton, &reference_world).unwrap())
            .into_iter()
            .map(|point| turn().transform_point3(point))
            .collect();
    assert!(largest_gap(&posed, &expected) < 1e-4);
    // The original flat asset, bound to the rebuilt skeleton by joint name, poses the same.
    let flat_posed = positions(&skin(&original, &skeleton, &world).unwrap());
    assert!(largest_gap(&flat_posed, &posed) < 1e-4);
    // On its own flat skeleton the clip turns only the spine's ring, not the head above it.
    let own = original.skeleton().unwrap();
    let own_world = own.world(&reference.clip("Bend", &own).unwrap().sample(&own, 1.));
    let unretargeted = positions(&skin(&original, &own, &own_world).unwrap());
    assert!(largest_gap(&unretargeted, &expected) > 0.5);
}

#[test]
fn an_aligned_reference_needs_no_alignment_node() {
    let result = rebuild_skeleton(&flat_column(Mat4::IDENTITY), &column()).unwrap();
    assert_eq!(result.report.alignment.node, None);
    assert!(result.report.bind_pose_error < 1e-4);
}

#[test]
fn rebuilding_the_skeleton_refuses_joint_clips_other_files_and_unmatched_rigs() {
    // The column's own clip animates its joints relative to the old hierarchy.
    let error = rebuild_skeleton(&fixture::column(), &column())
        .err()
        .unwrap();
    assert!(error.to_string().contains("Bend"), "{error}");
    let error = rebuild_skeleton(b"{}", &column()).err().unwrap();
    assert!(error.to_string().contains("not a binary glTF"), "{error}");
    // A reference whose joints are named otherwise matches nothing.
    let mut renamed = Glb::parse(&fixture::column()).unwrap();
    for node in renamed.document["nodes"].as_array_mut().unwrap() {
        let name = node["name"].as_str().unwrap().to_owned();
        node["name"] = json!(format!("other_{name}"));
    }
    let other = Model::from_slice(&renamed.to_bytes().unwrap(), Path::new(".")).unwrap();
    let error = rebuild_skeleton(&flat_column(turn()), &other)
        .err()
        .unwrap();
    assert!(error.to_string().contains("Only 0"), "{error}");
}
