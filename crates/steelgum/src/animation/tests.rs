use glam::{Mat4, Quat, Vec3};
use serde_json::json;

use super::*;

/// Three joints stacked 1 m apart up +Y, as in `steelgum-model`'s fixture.
fn column() -> Skeleton {
    let joint = |name: &str, parent, y| Joint {
        name: name.to_owned(),
        parent,
        rest: Transform {
            translation: Vec3::new(0., y, 0.),
            ..Transform::IDENTITY
        },
    };
    Skeleton::new(vec![
        joint("hips", None, 0.),
        joint("spine", Some(0), 1.),
        joint("head", Some(1), 1.),
    ])
    .unwrap()
}

fn head(world: &[Mat4]) -> Vec3 {
    world[2].w_axis.truncate()
}

fn close(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 1e-4
}

fn bend_clip() -> Clip {
    serde_json::from_value(json!({
        "name": "bend", "duration": 1,
        "joints": {"spine": {"rotation": {
            "times": [0, 1],
            "values": [[0, 0, 0, 1], [0, 0, std::f32::consts::FRAC_1_SQRT_2, std::f32::consts::FRAC_1_SQRT_2]]}}},
        "root_motion": {"translation": {"times": [0, 1], "values": [[0, 0, 0], [0, 0, 2]]}},
        "attachments": [{"name": "prop", "asset": "assets/prop.glb", "parent": "head",
            "transform": {"translation": {"times": [0], "values": [[0, 0.5, 0]]}}}],
    }))
    .unwrap()
}

#[test]
fn skeletons_reject_bad_joint_order_and_duplicate_names() {
    let joint = |name: &str, parent| Joint {
        name: name.to_owned(),
        parent,
        rest: Transform::IDENTITY,
    };
    let backwards = Skeleton::new(vec![joint("a", Some(1)), joint("b", None)]);
    assert!(
        backwards
            .unwrap_err()
            .to_string()
            .contains("after its parent")
    );
    let twice = Skeleton::new(vec![joint("a", None), joint("a", Some(0))]);
    assert!(twice.unwrap_err().to_string().contains("Two joints"));
    assert!(
        column()
            .require("spine_02")
            .unwrap_err()
            .to_string()
            .contains("Similar joints: spine")
    );
}

#[test]
fn sampling_blends_rotations_and_carries_root_motion_and_attachments() {
    let skeleton = column();
    let clip = bend_clip();
    clip.validate(&skeleton).unwrap();
    let end = clip.sample(&skeleton, 1.);
    let world = skeleton.world(&end);
    // A quarter turn of the spine carries the head to its −X side, then the root travels 2 m.
    assert!(close(head(&world), Vec3::new(-1., 1., 2.)));
    let on_the_spot = skeleton.world(&end.clone().in_place());
    assert!(close(head(&on_the_spot), Vec3::new(-1., 1., 0.)));
    // The prop sits 0.5 m along the head's own +Y, which now points along −X.
    let prop = Skeleton::attachment_world(&end, &end.attachments[0], &world);
    assert!(close(prop.w_axis.truncate(), Vec3::new(-1.5, 1., 2.)));

    let half = skeleton.world(&clip.sample(&skeleton, 0.5).in_place());
    let eighth = std::f32::consts::FRAC_1_SQRT_2;
    assert!(close(head(&half), Vec3::new(-eighth, 1. + eighth, 0.)));
    // Before and after the clip, the end keys hold.
    assert_eq!(clip.sample(&skeleton, -1.), clip.sample(&skeleton, 0.));
    assert_eq!(clip.sample(&skeleton, 9.), end);
}

#[test]
fn validation_names_unknown_joints_and_out_of_order_keys() {
    let skeleton = column();
    let mut clip = bend_clip();
    let track = clip.joints["spine"].clone();
    clip.joints.insert("tail".to_owned(), track);
    let error = clip.validate(&skeleton).unwrap_err().to_string();
    assert!(error.contains("lacks: tail"), "{error}");

    let mut clip = bend_clip();
    let rotation = clip
        .joints
        .get_mut("spine")
        .unwrap()
        .rotation
        .as_mut()
        .unwrap();
    rotation.times = vec![1., 0.5];
    let error = clip.validate(&skeleton).unwrap_err().to_string();
    assert!(error.contains("out of time order"), "{error}");

    let mut clip = bend_clip();
    clip.duration = 0.5;
    let error = clip.validate(&skeleton).unwrap_err().to_string();
    assert!(error.contains("after its 0.5 s duration"), "{error}");
}

#[test]
fn clip_files_check_their_header_and_paths() {
    let file = ClipFile::new("assets/column.glb".into(), bend_clip());
    let parsed = ClipFile::parse(file.to_json().unwrap().as_bytes()).unwrap();
    assert_eq!(parsed, file);
    let written: serde_json::Value = serde_json::from_str(&file.to_json().unwrap()).unwrap();
    let error_for = |value: &serde_json::Value| {
        ClipFile::parse(value.to_string().as_bytes())
            .unwrap_err()
            .to_string()
    };

    let mut newer = written.clone();
    newer["version"] = json!(3);
    newer["frames"] = json!([]);
    let error = error_for(&newer);
    assert!(error.contains("newer than this Steelgum"), "{error}");

    let older = json!({"format": "steelgum-clip", "version": 1, "skeleton": "a.glb",
        "clip": {"name": "Bend", "duration": 1.0}});
    let error = error_for(&older);
    assert!(error.contains("steelgum --upgrade-project"), "{error}");

    let error = error_for(&json!({"version": 2}));
    assert!(error.contains("\"kind\""), "{error}");

    let mut outside = written.clone();
    outside["skeleton"] = json!("../column.glb");
    let error = error_for(&outside);
    assert!(error.contains("relative"), "{error}");

    let mut outside = written;
    outside["clip"]["attachments"] = json!([{"name": "cap", "asset": "/cap.glb", "transform": {}}]);
    let error = error_for(&outside);
    assert!(error.contains("relative"), "{error}");
}

/// Found by the kind loader property tests: a duration of 1e39 overflows
/// `f32` to infinity, and the kind check, which validation runs, accepted
/// it and any other bad keyframe until a skeleton was loaded.
#[test]
fn the_clip_kind_checks_keyframes_without_a_skeleton() {
    let kind = crate::kinds::engine_kind::<ClipFile>().unwrap();
    let root = tempfile::tempdir().unwrap();
    let context = crate::kinds::KindContext {
        root: root.path(),
        document: std::path::Path::new("assets/bend.clip.json"),
        named_files: crate::kinds::NamedFiles::Check,
    };
    let file = ClipFile::new("assets/column.glb".into(), bend_clip());
    let written: serde_json::Value = serde_json::from_str(&file.to_json().unwrap()).unwrap();
    assert!(kind.load(written.clone(), &context).is_ok());
    for (pointer, bad) in [
        ("/clip/duration", json!(1e39)),
        ("/clip/duration", json!(-1)),
        ("/clip/name", json!("")),
    ] {
        let mut broken = written.clone();
        *broken.pointer_mut(pointer).unwrap() = bad;
        let error = kind.load(broken, &context).unwrap_err();
        assert_eq!(error.problems[0].pointer, "/clip", "{pointer}: {error}");
    }
}

#[test]
fn world_frames_round_trip_through_local_clips() {
    let skeleton = column();
    let twist = Quat::from_rotation_z(0.6) * Quat::from_rotation_x(-0.3);
    // Poses solved in the character's own space, in shuffled order and with a subset.
    let solved = |time: f32| {
        let spine = Transform {
            translation: Vec3::new(0.1 * time, 1., 0.),
            rotation: Quat::IDENTITY.slerp(twist, time),
            scale: Vec3::ONE,
        };
        let head = Transform::from_matrix(
            spine.matrix()
                * Transform {
                    translation: Vec3::Y,
                    rotation: Quat::from_rotation_y(time),
                    scale: Vec3::ONE,
                }
                .matrix(),
        );
        (spine, head)
    };
    let mut builder = ClipBuilder::new(&skeleton, "solved");
    for frame in 0..=4 {
        let time = frame as f32 * 0.25;
        let (spine, head) = solved(time);
        let grip = Transform {
            translation: Vec3::new(0.3, 1.8, 0.2),
            rotation: Quat::from_rotation_x(time),
            scale: Vec3::ONE,
        };
        builder
            .push_world_frame(WorldFrame {
                time,
                root: Transform {
                    translation: Vec3::new(0., 0., time),
                    ..Transform::IDENTITY
                },
                joints: vec![("head".into(), head), ("spine".into(), spine)],
                attachments: vec![WorldAttachment {
                    name: "prop".into(),
                    asset: "assets/prop.glb".into(),
                    parent: Some("head".into()),
                    placement: Placement::Character(grip),
                }],
            })
            .unwrap();
    }
    let clip = builder.finish().unwrap();
    assert_eq!(clip.duration, 1.);
    assert!(clip.joints.contains_key("spine") && !clip.joints.contains_key("hips"));
    assert!(clip.root_motion.is_some());
    for frame in 0..=4 {
        let time = frame as f32 * 0.25;
        let pose = clip.sample(&skeleton, time).in_place();
        let world = skeleton.world(&pose);
        let (spine, head) = solved(time);
        assert!(
            world[1].abs_diff_eq(spine.matrix(), 1e-4),
            "spine at {time}"
        );
        assert!(world[2].abs_diff_eq(head.matrix(), 1e-4), "head at {time}");
        let prop = Skeleton::attachment_world(&pose, &pose.attachments[0], &world);
        let expected = Vec3::new(0.3, 1.8, 0.2);
        assert!(close(prop.w_axis.truncate(), expected), "prop at {time}");
    }
    let travelled = skeleton.world(&clip.sample(&skeleton, 1.));
    assert!(close(travelled[0].w_axis.truncate(), Vec3::new(0., 0., 1.)));
}

#[test]
fn the_builder_names_unknown_joints_and_rejects_frames_out_of_order() {
    let skeleton = column();
    let mut builder = ClipBuilder::new(&skeleton, "bad");
    let frame = |time, joint: &str| WorldFrame {
        time,
        joints: vec![(joint.to_owned(), Transform::IDENTITY)],
        ..WorldFrame::default()
    };
    let error = builder.push_world_frame(frame(0., "tail")).err().unwrap();
    assert!(error.to_string().contains("lacks: tail"), "{error}");
    builder.push_world_frame(frame(0.5, "head")).unwrap();
    let error = builder.push_world_frame(frame(0.5, "head")).err().unwrap();
    assert!(error.to_string().contains("time order"), "{error}");
}

#[test]
fn skinning_matrices_bind_by_joint_name() {
    let skeleton = column();
    let world = skeleton.world(&skeleton.rest_pose());
    let names = vec!["head".to_owned(), "hips".to_owned()];
    let inverse = [
        Mat4::from_translation(Vec3::new(0., -2., 0.)),
        Mat4::IDENTITY,
    ];
    let matrices = skinning_matrices(&skeleton, &world, &names, &inverse).unwrap();
    assert!(matrices[0].abs_diff_eq(Mat4::IDENTITY, 1e-6));
    let missing = skinning_matrices(&skeleton, &world, &["tail".to_owned()], &inverse);
    assert!(missing.unwrap_err().to_string().contains("lacks: tail"));
}
