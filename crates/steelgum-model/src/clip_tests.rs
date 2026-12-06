//! Clips from GLBs and clip files, and the checked-in fixtures.

use std::path::{Path, PathBuf};

use glam::Vec3;
use steelgum::animation::{ClipBuilder, ClipFile, Placement, WorldAttachment, WorldFrame};

use crate::skinning::skin;
use crate::tests::{close, head};
use crate::{Model, fixture};

fn fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name)
}

/// The checked-in GLBs are the generator's output, so manual renders show what the tests check.
/// Run with `STEELGUM_WRITE_FIXTURES=1` to rewrite them after changing the generator.
#[test]
fn checked_in_fixtures_match_the_generator() {
    for (name, bytes) in [
        ("column.glb", fixture::column()),
        ("sleeve.glb", fixture::sleeve()),
        ("textured-panel.glb", fixture::textured_panel()),
    ] {
        let path = fixture_path(name);
        if std::env::var_os("STEELGUM_WRITE_FIXTURES").is_some() {
            std::fs::write(&path, &bytes).unwrap();
        }
        let stored = std::fs::read(&path).unwrap();
        assert!(
            stored == bytes,
            "{name} is stale; rerun with STEELGUM_WRITE_FIXTURES=1"
        );
    }
}

#[test]
fn a_clip_file_and_the_glb_animation_sample_to_the_same_pose() {
    let file = ClipFile::read(&fixture_path("column.clip.json")).unwrap();
    let model = Model::load(&fixture_path(&file.skeleton.to_string_lossy())).unwrap();
    let skeleton = model.skeleton().unwrap();
    file.validate(&skeleton).unwrap();
    let embedded = model.clip("Bend", &skeleton).unwrap();
    for step in 0..=8 {
        let time = step as f32 / 8.;
        let from_file = skeleton.world(&file.clip.sample(&skeleton, time).in_place());
        let from_glb = skeleton.world(&embedded.sample(&skeleton, time));
        for (a, b) in from_file.iter().zip(&from_glb) {
            assert!(a.abs_diff_eq(*b, 1e-5), "at {time} s");
        }
    }
    // The file adds travel and a cap on the head.
    let end = file.clip.sample(&skeleton, 1.);
    let world = skeleton.world(&end);
    assert!(close(head(&skeleton, &world), Vec3::new(-1., 1., 1.5)));
    let cap = steelgum::animation::Skeleton::attachment_world(&end, &end.attachments[0], &world);
    assert!(close(cap.w_axis.truncate(), Vec3::new(-1.5, 1., 1.5)));

    // Skinning the file's pose matches skinning the GLB's.
    let a = skin(
        &model,
        &skeleton,
        &skeleton.world(&file.clip.sample(&skeleton, 0.5).in_place()),
    )
    .unwrap();
    let b = skin(
        &model,
        &skeleton,
        &skeleton.world(&embedded.sample(&skeleton, 0.5)),
    )
    .unwrap();
    for (a, b) in a[0].positions.iter().zip(&b[0].positions) {
        assert!(close(*a, *b));
    }
}

#[test]
fn a_clip_naming_an_unknown_joint_fails_against_its_skeleton() {
    let mut file = ClipFile::read(&fixture_path("column.clip.json")).unwrap();
    let skeleton = Model::load(&fixture_path("column.glb"))
        .unwrap()
        .skeleton()
        .unwrap();
    let track = file.clip.joints["spine"].clone();
    file.clip.joints.insert("tail".to_owned(), track);
    let error = file.validate(&skeleton).unwrap_err().to_string();
    assert!(error.contains("lacks: tail"), "{error}");
}

#[test]
fn world_frames_built_from_a_glb_skeleton_round_trip() {
    let model = Model::load(&fixture_path("column.glb")).unwrap();
    let skeleton = model.skeleton().unwrap();
    let embedded = model.clip("Bend", &skeleton).unwrap();
    // Sample the GLB clip in world space, as a procedural game would solve it, and rebuild it.
    let mut builder = ClipBuilder::new(&skeleton, "Bend again");
    for step in 0..=4 {
        let time = step as f32 / 4.;
        let world = skeleton.world(&embedded.sample(&skeleton, time));
        let joints = skeleton
            .joints()
            .iter()
            .zip(&world)
            .rev()
            .map(|(joint, matrix)| {
                (
                    joint.name.clone(),
                    steelgum::animation::Transform::from_matrix(*matrix),
                )
            })
            .collect();
        builder
            .push_world_frame(WorldFrame {
                time,
                joints,
                attachments: vec![WorldAttachment {
                    name: "cap".into(),
                    asset: "sleeve.glb".into(),
                    parent: Some("head".into()),
                    placement: Placement::Character(steelgum::animation::Transform::from_matrix(
                        world[2] * glam::Mat4::from_translation(Vec3::Y * 0.5),
                    )),
                }],
                ..WorldFrame::default()
            })
            .unwrap();
    }
    let rebuilt = builder.finish().unwrap();
    assert!(rebuilt.root_motion.is_none());
    let file = ClipFile::new("column.glb".into(), rebuilt);
    let reread = ClipFile::parse(file.to_json().unwrap().as_bytes()).unwrap();
    reread.validate(&skeleton).unwrap();
    for step in 0..=4 {
        let time = step as f32 / 4.;
        let expected = skeleton.world(&embedded.sample(&skeleton, time));
        let pose = reread.clip.sample(&skeleton, time);
        let actual = skeleton.world(&pose);
        for (a, b) in actual.iter().zip(&expected) {
            assert!(a.abs_diff_eq(*b, 1e-4), "at {time} s");
        }
        assert!(
            pose.attachments[0]
                .transform
                .translation
                .abs_diff_eq(Vec3::Y * 0.5, 1e-4)
        );
    }
}
