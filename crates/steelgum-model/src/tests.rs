use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use glam::{Mat4, Vec3};
use serde_json::json;
use steelgum::animation::{Pose, Skeleton};

use crate::clearance::{Surface, measure};
use crate::inspect::{InspectOptions, inspect};
use crate::pose::{JointOverride, apply_overrides};
use crate::skinning::skin;
use crate::{Model, fit, fixture};

pub(crate) fn column() -> Model {
    Model::from_slice(&fixture::column(), Path::new(".")).expect("column fixture")
}

pub(crate) fn sleeve() -> Model {
    Model::from_slice(&fixture::sleeve(), Path::new(".")).expect("sleeve fixture")
}

pub(crate) fn head(skeleton: &Skeleton, world: &[Mat4]) -> Vec3 {
    world[skeleton.joint("head").unwrap()].w_axis.truncate()
}

pub(crate) fn close(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 1e-4
}

fn bent(skeleton: &Skeleton, degrees: f32) -> Pose {
    let mut pose = skeleton.rest_pose();
    let overrides = BTreeMap::from([(
        "spine".to_owned(),
        JointOverride {
            euler_degrees: Some([0., 0., degrees]),
            ..JointOverride::default()
        },
    )]);
    apply_overrides(skeleton, &mut pose, &overrides).unwrap();
    pose
}

#[test]
fn inspection_reports_the_skeleton_skin_clip_and_morph_target() {
    let model = column();
    let report =
        serde_json::to_value(inspect(&model, &InspectOptions::default()).unwrap()).unwrap();
    assert_eq!(report["bounds"]["min"], json!([-0.1, 0., -0.1]));
    assert_eq!(report["bounds"]["max"], json!([0.1, 3., 0.1]));
    let skeleton = &report["skeleton"];
    assert_eq!(skeleton["joint_count"], 3);
    assert_eq!(skeleton["roots"], json!(["hips"]));
    let joints = skeleton["joints"].as_array().unwrap();
    let names: Vec<&str> = joints
        .iter()
        .map(|joint| joint["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, fixture::JOINTS);
    assert_eq!(joints[1]["parent"], "hips");
    assert_eq!(joints[1]["children"], json!(["head"]));
    assert_eq!(joints[2]["head"], json!([0., 2., 0.]));
    assert_eq!(joints[0]["length"], 1.);
    assert!(joints[2]["length"].is_null());
    // Rings at 0 and 0.5 m weigh on the hips; 2, 2.5 and 3 m on the head.
    assert_eq!(joints[0]["weighted_vertices"], 8);
    assert_eq!(joints[2]["weighted_vertices"], 12);

    let mesh = &report["meshes"][0];
    assert_eq!(
        (mesh["node"].as_str(), mesh["skin"].as_str()),
        (Some("Paint"), Some("Rig"))
    );
    assert_eq!(
        (mesh["vertices"].as_u64(), mesh["triangles"].as_u64()),
        (Some(28), Some(48))
    );
    assert_eq!(mesh["morph_targets"]["names"], json!(["Bulge"]));
    assert_eq!(report["materials"][0]["name"], "Paint");
    assert_eq!(report["skins"][0]["joints"], json!(fixture::JOINTS));
    assert_eq!(report["skins"][0]["unweighted_joints"], json!([]));
    let clip = &report["animations"][0];
    assert_eq!(
        (clip["name"].as_str(), clip["duration"].as_f64()),
        (Some("Bend"), Some(1.))
    );
    assert_eq!(clip["targets"], json!(["spine"]));
}

#[test]
fn inspection_filters_to_the_skeleton_or_one_subtree() {
    let model = column();
    let joints_only = InspectOptions {
        joints_only: true,
        joint: None,
    };
    let report = serde_json::to_value(inspect(&model, &joints_only).unwrap()).unwrap();
    assert!(report.get("meshes").is_none() && report.get("animations").is_none());
    assert_eq!(report["skeleton"]["joints"].as_array().unwrap().len(), 3);

    let subtree = InspectOptions {
        joints_only: false,
        joint: Some("spine".to_owned()),
    };
    let report = serde_json::to_value(inspect(&model, &subtree).unwrap()).unwrap();
    let names: Vec<&str> = report["skeleton"]["joints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|joint| joint["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["spine", "head"]);

    let missing = InspectOptions {
        joints_only: false,
        joint: Some("spine_02".to_owned()),
    };
    let error = inspect(&model, &missing).unwrap_err().to_string();
    assert!(error.contains("Similar joints: spine"), "{error}");
}

#[test]
fn the_skeleton_and_embedded_clip_come_from_the_glb() {
    let model = column();
    let skeleton = model.skeleton().unwrap();
    let names: Vec<&str> = skeleton
        .joints()
        .iter()
        .map(|joint| joint.name.as_str())
        .collect();
    assert_eq!(names, fixture::JOINTS);
    let world = skeleton.world(&skeleton.rest_pose());
    assert!(close(head(&skeleton, &world), Vec3::new(0., 2., 0.)));
    let clip = model.clip("Bend", &skeleton).unwrap();
    // A quarter turn about Z carries the head from above the spine to its −X side.
    let end = skeleton.world(&clip.sample(&skeleton, 1.));
    assert!(close(head(&skeleton, &end), Vec3::new(-1., 1., 0.)));
    let error = model.clip("Run", &skeleton).unwrap_err().to_string();
    assert!(error.contains("Clips: Bend"), "{error}");
}

#[test]
fn overrides_replace_or_compose_with_a_joint_rotation() {
    let skeleton = column().skeleton().unwrap();
    let turned = skeleton.world(&bent(&skeleton, 90.));
    assert!(close(head(&skeleton, &turned), Vec3::new(-1., 1., 0.)));
    let mut pose = bent(&skeleton, 45.);
    let more = BTreeMap::from([(
        "spine".to_owned(),
        JointOverride {
            rotation: Some(glam::Quat::from_rotation_z(45f32.to_radians()).to_array()),
            relative: true,
            ..JointOverride::default()
        },
    )]);
    apply_overrides(&skeleton, &mut pose, &more).unwrap();
    assert!(close(
        head(&skeleton, &skeleton.world(&pose)),
        Vec3::new(-1., 1., 0.)
    ));
    let both = BTreeMap::from([(
        "spine".to_owned(),
        JointOverride {
            rotation: Some([0., 0., 0., 1.]),
            euler_degrees: Some([0.; 3]),
            ..JointOverride::default()
        },
    )]);
    let error = apply_overrides(&skeleton, &mut pose, &both).unwrap_err();
    assert!(error.to_string().contains("not both"));
    let unknown = BTreeMap::from([("tail".to_owned(), JointOverride::default())]);
    let error = apply_overrides(&skeleton, &mut pose, &unknown).unwrap_err();
    assert!(error.to_string().contains("\"tail\""));
}

#[test]
fn assets_on_one_skeleton_bind_by_joint_name() {
    let (model, layer) = (column(), sleeve());
    let skeleton = model.skeleton().unwrap();
    let world = skeleton.world(&bent(&skeleton, 90.));
    let parts = skin(&model, &skeleton, &world).unwrap();
    // The top ring (head, x = +0.1, y = 3) turns about the spine at y = 1.
    let top = parts[0].positions[24 + 1];
    assert!(close(top, Vec3::new(-2., 1.1, -0.1)), "{top}");
    assert_eq!(parts[0].joint(24), Some("head"));
    assert_eq!(parts[0].colors[0], [0.8, 0.6, 0.5, 1.]);

    // The sleeve lists its joints in reverse but still follows the spine.
    let sleeve = skin(&layer, &skeleton, &world).unwrap();
    let corner = sleeve[0].positions[4 + 1];
    assert!(close(corner, Vec3::new(-0.5, 1.15, -0.15)), "{corner}");
    assert_eq!(sleeve[0].joint(4), Some("spine"));

    // A skeleton without the sleeve's joints refuses it by name.
    let other = Skeleton::new(vec![steelgum::animation::Joint {
        name: "chest".to_owned(),
        parent: None,
        rest: steelgum::animation::Transform::IDENTITY,
    }])
    .unwrap();
    let rest = other.world(&other.rest_pose());
    let error = skin(&layer, &other, &rest).unwrap_err().to_string();
    assert!(error.contains("lacks: head, spine, hips"), "{error}");
}

#[test]
fn hiding_joints_drops_only_triangles_wholly_on_them() {
    let model = column();
    let skeleton = model.skeleton().unwrap();
    let world = skeleton.world(&skeleton.rest_pose());
    let mut parts = skin(&model, &skeleton, &world).unwrap();
    let dropped = parts[0].hide_joints(&BTreeSet::from(["spine".to_owned()]));
    // Only the band between the 1 m and 1.5 m rings lies wholly on the spine.
    assert_eq!(dropped, 8);
    assert_eq!(parts[0].indices.len() / 3, 40);
}

#[test]
fn fitting_recovers_the_pose_from_a_posed_mesh() {
    let model = column();
    let skeleton = model.skeleton().unwrap();
    let mut pose = bent(&skeleton, 35.);
    let head_turn = BTreeMap::from([(
        "head".to_owned(),
        JointOverride {
            euler_degrees: Some([20., 0., -50.]),
            ..JointOverride::default()
        },
    )]);
    apply_overrides(&skeleton, &mut pose, &head_turn).unwrap();
    let world = skeleton.world(&pose);
    let posed: Vec<Vec<Vec3>> = skin(&model, &skeleton, &world)
        .unwrap()
        .into_iter()
        .map(|part| part.positions)
        .collect();
    let fitted = fit::fit(&model, &skeleton, &posed).unwrap();
    assert_eq!(fitted.parts_matched, 1);
    let fitted_world = skeleton.world(&fitted.pose);
    for (index, joint) in skeleton.joints().iter().enumerate() {
        assert!(
            fitted_world[index].abs_diff_eq(world[index], 1e-4),
            "{}",
            joint.name
        );
    }
    assert!(fitted.report.residual_max < 1e-4);
    assert!(fitted.report.unfitted_joints.is_empty());

    let wrong = vec![posed[0][..10].to_vec()];
    let error = fit::fit(&model, &skeleton, &wrong).unwrap_err().to_string();
    assert!(error.contains("not this asset"), "{error}");
}

#[test]
fn clearance_reports_the_gap_and_where_a_mesh_passes_through() {
    let (model, layer) = (column(), sleeve());
    let skeleton = model.skeleton().unwrap();
    let world = skeleton.world(&skeleton.rest_pose());
    let inner = skin(&model, &skeleton, &world).unwrap();
    let outer = skin(&layer, &skeleton, &world).unwrap();
    // The sleeve stands 5 cm proud of each face, so its corners are 5√2 cm from the column's.
    let outside = measure(&outer, &Surface::new(&inner), 0.08);
    assert_eq!(outside.vertices, 12);
    let corner = 0.05 * std::f64::consts::SQRT_2;
    assert!(
        (outside.min_distance.unwrap() - corner).abs() < 1e-3,
        "{outside:?}"
    );
    assert_eq!((outside.through, outside.within_gap), (0, 12));
    assert_eq!(outside.joints[0].joint, "spine");

    // Measured the other way, the column's middle spine ring sits 5 cm inside the sleeve, an
    // open shell. With a 1 cm gap that is beyond the sign radius, so it is measured unsigned.
    let unsigned = measure(&inner, &Surface::new(&outer), 0.01);
    assert!(unsigned.inner_open);
    assert_eq!(unsigned.through, 0, "{unsigned:?}");
    assert!(unsigned.unsigned > 0);
    // A 2 cm gap signs within 6 cm. The rings level with the sleeve's open ends are beside its
    // borders, not behind it.
    let inside = measure(&inner, &Surface::new(&outer), 0.02);
    assert!(inside.min_distance.unwrap() < -0.04, "{inside:?}");
    assert_eq!(inside.through, 4);
    assert!(
        inside
            .joints
            .iter()
            .any(|joint| joint.joint == "spine" && joint.through == 4)
    );
}
