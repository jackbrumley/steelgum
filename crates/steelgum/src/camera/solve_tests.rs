use glam::{Mat3, Quat, Vec3};

use super::tests::profile;
use super::*;

const FRAME: f32 = 1. / 60.;

fn close(a: Vec3, b: Vec3) -> bool {
    a.distance(b) < 1e-4
}

/// A subject at the origin with its eye 1.6 m up, looking along `yaw` and `pitch`.
fn subject(yaw: f32, pitch: f32) -> SubjectPose {
    SubjectPose {
        origin: Vec3::ZERO,
        view: view_rotation(yaw, pitch),
        eye: Vec3::new(0., 1.6, 0.),
    }
}

fn runtime(rig: &str) -> CameraRuntime {
    let mut runtime = CameraRuntime::new(profile()).expect("a runtime");
    runtime.select_rig(rig).expect("a known rig");
    runtime.settle();
    runtime
}

#[test]
fn angles_follow_capture_shots() {
    let forward = |yaw: f32, pitch: f32| view_rotation(yaw, pitch) * Vec3::NEG_Z;
    assert!(close(forward(0., 0.), Vec3::NEG_Z));
    assert!(close(forward(90., 0.), Vec3::NEG_X));
    assert!(forward(0., 30.).y > 0.);
    let [yaw, pitch] = yaw_pitch(view_rotation(40., -20.));
    assert!((yaw - 40.).abs() < 1e-3 && (pitch + 20.).abs() < 1e-3);
}

#[test]
fn first_person_sits_at_the_eye_and_looks_with_the_subject() {
    let mut runtime = runtime("eyes");
    let pose = runtime.solve(&subject(30., 10.), &NoCollision, FRAME);
    assert!(close(pose.position, Vec3::new(0., 1.6, 0.)));
    assert!(pose.rotation.angle_between(view_rotation(30., 10.)) < 1e-4);
    assert_eq!(pose.near_clip, 0.02);
    assert_eq!(pose.fov_degrees, 70.);
    assert_eq!(runtime.rig().hidden_regions(), ["head"]);
    assert!(runtime.needs_subject());
}

#[test]
fn a_joint_eye_is_found_by_name_or_reported() {
    let joint = EyePoint::Joint {
        joint: "head".into(),
    };
    let head = Vec3::new(0.1, 1.7, 0.);
    let found = resolve_eye(&joint, Vec3::ZERO, 1.6, |name| {
        (name == "head").then_some(head)
    });
    assert_eq!(found, Ok(head));
    let missing = resolve_eye(&joint, Vec3::ZERO, 1.6, |_| None).expect_err("no joint");
    assert!(missing.contains("\"head\""), "{missing}");
    assert_eq!(
        resolve_eye(&EyePoint::Subject, Vec3::X, 1.5, |_| None),
        Ok(Vec3::new(1., 1.5, 0.))
    );
}

#[test]
fn the_overview_orbits_its_point_looking_down() {
    let mut runtime = runtime("overview");
    assert!(!runtime.needs_subject());
    let pose = runtime.solve(&subject(70., 0.), &NoCollision, FRAME);
    let pitch = 30f32.to_radians();
    assert!(close(
        pose.position,
        Vec3::new(0., 10. * pitch.sin(), 10. * pitch.cos())
    ));
    let forward = pose.rotation * Vec3::NEG_Z;
    assert!(close(forward, (Vec3::ZERO - pose.position).normalize()));
}

#[test]
fn the_shoulder_camera_sits_behind_and_right_of_the_eye() {
    let mut runtime = runtime("shoulder");
    let pose = runtime.solve(&subject(0., 0.), &NoCollision, FRAME);
    assert!(close(pose.position, Vec3::new(0.6, 1.8, 2.3)), "{pose:?}");
    // It converges on the aim at its farthest reach: 300 m ahead of the eye.
    let target = Vec3::new(0., 1.6, -300.);
    let forward = pose.rotation * Vec3::NEG_Z;
    assert!(close(forward, (target - pose.position).normalize()));
}

fn wall_behind() -> BoxProbe {
    BoxProbe::new(vec![SolidBox {
        center: Vec3::new(0., 1.5, 2.),
        axes: Mat3::IDENTITY,
        half_extents: Vec3::new(5., 3., 0.25),
    }])
}

#[test]
fn a_wall_pulls_the_shoulder_camera_in_at_once_and_it_eases_back_out() {
    let mut runtime = runtime("shoulder");
    let open = runtime.solve(&subject(0., 0.), &NoCollision, FRAME);
    let pulled = runtime.solve(&subject(0., 0.), &wall_behind(), FRAME);
    let eye = Vec3::new(0., 1.6, 0.);
    let wanted = Vec3::new(0.6, 0.2, 2.3);
    // The probe sphere of 0.2 m touches the wall's face at z = 1.75.
    let expected = (1.75 - 0.2) / wanted.z * wanted.length();
    let distance = pulled.position.distance(eye);
    assert!((distance - expected).abs() < 1e-3, "{distance} {expected}");
    assert!(distance < open.position.distance(eye));
    // Clear again, it eases out over several frames rather than jumping.
    let first = runtime.solve(&subject(0., 0.), &NoCollision, FRAME);
    let eased = first.position.distance(eye);
    assert!(eased > distance && eased < wanted.length(), "{eased}");
    for _ in 0..120 {
        runtime.solve(&subject(0., 0.), &NoCollision, FRAME);
    }
    let settled = runtime.solve(&subject(0., 0.), &NoCollision, FRAME);
    assert!((settled.position.distance(eye) - wanted.length()).abs() < 1e-3);
}

#[test]
fn aiming_tightens_the_shoulder_offset_over_its_blend() {
    let mut runtime = runtime("shoulder");
    runtime.select_mode(FovMode::Aim);
    let halfway = runtime.solve(&subject(0., 0.), &NoCollision, 0.1);
    assert!(
        halfway.position.z < 2.3 && halfway.position.z > 1.5,
        "{halfway:?}"
    );
    let aimed = runtime.solve(&subject(0., 0.), &NoCollision, 0.1);
    assert!(close(aimed.position, Vec3::new(0.6, 1.7, 1.5)), "{aimed:?}");
    assert_eq!(aimed.fov_degrees, 45.);
}

#[test]
fn the_shoulder_camera_stops_following_pitch_at_its_limit() {
    let mut runtime = runtime("shoulder");
    let level = runtime.solve(&subject(0., 0.), &NoCollision, FRAME);
    let looking_up = runtime.solve(&subject(0., 40.), &NoCollision, FRAME);
    // Up is past the 0° limit, so the camera stays put and only turns.
    assert!(close(level.position, looking_up.position));
    assert!(level.rotation.angle_between(looking_up.rotation) > 0.1);
}

#[test]
fn the_field_of_view_blends_between_modes_and_rigs() {
    let mut runtime = runtime("eyes");
    runtime.select_mode(FovMode::Zoom);
    let halfway = runtime
        .solve(&subject(0., 0.), &NoCollision, 0.1)
        .fov_degrees;
    assert!((halfway - 45.).abs() < 1e-3, "{halfway}");
    let zoomed = runtime
        .solve(&subject(0., 0.), &NoCollision, 0.1)
        .fov_degrees;
    assert_eq!(zoomed, 20.);
    // Switching rig blends from the field of view in sight to the new one's.
    runtime.select_rig("shoulder").expect("a known rig");
    let start = runtime
        .solve(&subject(0., 0.), &NoCollision, 0.)
        .fov_degrees;
    assert_eq!(start, 20.);
    runtime.settle();
    assert_eq!(
        runtime
            .solve(&subject(0., 0.), &NoCollision, 0.)
            .fov_degrees,
        45.
    );
}

#[test]
fn an_unknown_rig_is_refused_with_the_known_ones() {
    let mut runtime = runtime("eyes");
    let error = runtime.select_rig("drone").expect_err("no such rig");
    assert_eq!(error.known, "eyes, shoulder, overview");
    assert_eq!(runtime.rig().id, "eyes");
}

#[test]
fn a_reloaded_profile_keeps_the_active_rig_and_mode() {
    let mut runtime = runtime("shoulder");
    runtime.select_mode(FovMode::Aim);
    runtime
        .replace_profile(profile())
        .expect("the same profile");
    assert_eq!(runtime.rig().id, "shoulder");
    assert_eq!(runtime.mode(), FovMode::Aim);
    let mut without = profile();
    without.rigs.retain(|rig| rig.id != "shoulder");
    runtime
        .replace_profile(without)
        .expect("a profile without it");
    assert_eq!(runtime.rig().id, "eyes");
}

#[test]
fn solving_is_deterministic() {
    let run = || {
        let mut runtime = runtime("shoulder");
        runtime.select_mode(FovMode::Aim);
        (0..30)
            .map(|frame| {
                let view = subject(frame as f32 * 3., -10.);
                runtime.solve(&view, &wall_behind(), FRAME)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(run(), run());
}

#[test]
fn look_rotation_has_a_frame_straight_down() {
    let rotation = look_rotation(Vec3::NEG_Y, Vec3::Y);
    assert!(close(rotation * Vec3::NEG_Z, Vec3::NEG_Y));
    assert!(rotation.is_normalized());
    assert_eq!(look_rotation(Vec3::ZERO, Vec3::Y), Quat::IDENTITY);
}
