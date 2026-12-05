use glam::{Mat3, Quat, Vec3};

use super::solve::first_person;
use super::tests::profile;
use super::*;

const FRAME: f32 = 1. / 60.;

fn close(a: Vec3, b: Vec3) -> bool {
    a.distance(b) < 1e-4
}

/// A subject at the origin with its eye 1.6 m up.
const SUBJECT: SubjectPose = SubjectPose {
    origin: Vec3::ZERO,
    eye: Vec3::new(0., 1.6, 0.),
    mount_rotation: Quat::IDENTITY,
};

/// A runtime and the input it is solved with, as a runner keeps them.
struct Camera {
    runtime: CameraRuntime,
    input: CameraInput,
}

impl Camera {
    /// Settled on `rig`, looking along -Z in the default mode.
    fn on(rig: &str) -> Self {
        let mut runtime = CameraRuntime::new(profile()).expect("a runtime");
        let mut input = runtime.default_input();
        input.rig = rig.to_owned();
        runtime
            .solve(&SUBJECT, &input, &NoCollision, 0.)
            .expect("a known rig");
        runtime.settle();
        Self { runtime, input }
    }

    fn solve(&mut self, look: [f32; 2], probe: &dyn CollisionProbe, seconds: f32) -> CameraPose {
        self.input.look_degrees = look;
        self.runtime
            .solve(&SUBJECT, &self.input, probe, seconds)
            .expect("a known rig")
    }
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
fn the_camera_input_is_plain_data() {
    let input = CameraInput {
        rig: "shoulder".into(),
        look_degrees: [30., -5.],
        mode: FovMode::Aim,
        orbit: Some(OrbitView {
            yaw_degrees: 90.,
            pitch_degrees: 10.,
            distance: 2.,
            center_offset: [0., 0., 0.],
        }),
    };
    let text = serde_json::to_string(&input).expect("serialisable");
    assert_eq!(
        text,
        r#"{"rig":"shoulder","look_degrees":[30.0,-5.0],"mode":"aim","orbit":{"yaw_degrees":90.0,"pitch_degrees":10.0,"distance":2.0,"center_offset":[0.0,0.0,0.0]}}"#
    );
    assert_eq!(serde_json::from_str::<CameraInput>(&text).ok(), Some(input));
    let subject: SubjectPose =
        serde_json::from_str(&serde_json::to_string(&SUBJECT).expect("serialisable"))
            .expect("deserialisable");
    assert_eq!(subject, SUBJECT);
}

#[test]
fn first_person_sits_at_the_eye_and_looks_with_the_subject() {
    let mut camera = Camera::on("eyes");
    let pose = camera.solve([30., 10.], &NoCollision, FRAME);
    assert!(close(pose.position, Vec3::new(0., 1.6, 0.)));
    // Compare directions: an angle between near-equal rotations loses precision in acos.
    assert!(close(
        pose.rotation * Vec3::NEG_Z,
        view_rotation(30., 10.) * Vec3::NEG_Z
    ));
    assert_eq!(pose.near_clip, 0.02);
    assert_eq!(pose.fov_degrees, 70.);
    let rig = profile().rig("eyes").cloned().expect("eyes");
    assert_eq!(rig.hidden_regions(), ["head"]);
    assert!(rig.needs_subject());
}

/// Anchors with the subject's joints from `joint`, no points and no
/// scene objects.
fn anchors(joint: impl Fn(&str) -> Option<Vec3>) -> impl EyeAnchors {
    Anchors {
        joint,
        point: |_: &str| None,
        mount: |_: &str| None,
    }
}

/// A subject with no joints in a scene with no objects.
fn bare() -> impl EyeAnchors {
    anchors(|_| None)
}

/// The eye and its source of a resolved pose.
fn eye_of(resolved: Result<(SubjectPose, EyeSource), String>) -> Result<(Vec3, EyeSource), String> {
    resolved.map(|(pose, source)| (pose.eye, source))
}

#[test]
fn a_joint_eye_is_found_by_name_or_reported() {
    let joint = EyePoint::Joint {
        joint: "head".into(),
        when_missing: WhenMissing::Error,
    };
    let head = Vec3::new(0.1, 1.7, 0.);
    let head_only = anchors(|name| (name == "head").then_some(head));
    assert_eq!(
        eye_of(resolve_eye(&joint, Vec3::ZERO, 1.6, &head_only)),
        Ok((head, EyeSource::Joint))
    );
    let missing = resolve_eye(&joint, Vec3::ZERO, 1.6, &bare()).expect_err("no joint");
    assert!(missing.contains("\"head\""), "{missing}");
    assert_eq!(
        eye_of(resolve_eye(&EyePoint::Subject, Vec3::X, 1.5, &bare())),
        Ok((Vec3::new(1., 1.5, 0.), EyeSource::Subject))
    );
}

#[test]
fn a_joint_eye_may_fall_back_to_the_eye_height_and_says_so() {
    let joint = EyePoint::Joint {
        joint: "head".into(),
        when_missing: WhenMissing::SubjectEye,
    };
    assert_eq!(
        eye_of(resolve_eye(&joint, Vec3::X, 1.5, &bare())),
        Ok((Vec3::new(1., 1.5, 0.), EyeSource::Missing))
    );
    let head = Vec3::new(0.1, 1.7, 0.);
    assert_eq!(
        eye_of(resolve_eye(&joint, Vec3::X, 1.5, &anchors(|_| Some(head)))),
        Ok((head, EyeSource::Joint))
    );
}

#[test]
fn the_overview_orbits_its_point_looking_down() {
    assert!(!profile().rig("overview").expect("overview").needs_subject());
    let mut camera = Camera::on("overview");
    let pose = camera.solve([70., 0.], &NoCollision, FRAME);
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
    let mut camera = Camera::on("shoulder");
    let pose = camera.solve([0., 0.], &NoCollision, FRAME);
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
    let mut camera = Camera::on("shoulder");
    let open = camera.solve([0., 0.], &NoCollision, FRAME);
    let pulled = camera.solve([0., 0.], &wall_behind(), FRAME);
    let eye = Vec3::new(0., 1.6, 0.);
    let wanted = Vec3::new(0.6, 0.2, 2.3);
    // The probe sphere of 0.2 m touches the wall's face at z = 1.75.
    let expected = (1.75 - 0.2) / wanted.z * wanted.length();
    let distance = pulled.position.distance(eye);
    assert!((distance - expected).abs() < 1e-3, "{distance} {expected}");
    assert!(distance < open.position.distance(eye));
    // Clear again, it eases out over several frames rather than jumping.
    let first = camera.solve([0., 0.], &NoCollision, FRAME);
    let eased = first.position.distance(eye);
    assert!(eased > distance && eased < wanted.length(), "{eased}");
    for _ in 0..120 {
        camera.solve([0., 0.], &NoCollision, FRAME);
    }
    let settled = camera.solve([0., 0.], &NoCollision, FRAME);
    assert!((settled.position.distance(eye) - wanted.length()).abs() < 1e-3);
}

#[test]
fn aiming_tightens_the_shoulder_offset_over_its_blend() {
    let mut camera = Camera::on("shoulder");
    camera.input.mode = FovMode::Aim;
    let halfway = camera.solve([0., 0.], &NoCollision, 0.1);
    assert!(
        halfway.position.z < 2.3 && halfway.position.z > 1.5,
        "{halfway:?}"
    );
    let aimed = camera.solve([0., 0.], &NoCollision, 0.1);
    assert!(close(aimed.position, Vec3::new(0.6, 1.7, 1.5)), "{aimed:?}");
    assert_eq!(aimed.fov_degrees, 45.);
}

#[test]
fn the_shoulder_camera_stops_following_pitch_at_its_limit() {
    let mut camera = Camera::on("shoulder");
    let level = camera.solve([0., 0.], &NoCollision, FRAME);
    let looking_up = camera.solve([0., 40.], &NoCollision, FRAME);
    // Up is past the 0° limit, so the camera stays put and only turns.
    assert!(close(level.position, looking_up.position));
    assert!(level.rotation.angle_between(looking_up.rotation) > 0.1);
}

#[test]
fn the_field_of_view_blends_between_modes_and_rigs() {
    let mut camera = Camera::on("eyes");
    camera.input.mode = FovMode::Zoom;
    let halfway = camera.solve([0., 0.], &NoCollision, 0.1).fov_degrees;
    assert!((halfway - 45.).abs() < 1e-3, "{halfway}");
    let zoomed = camera.solve([0., 0.], &NoCollision, 0.1).fov_degrees;
    assert_eq!(zoomed, 20.);
    // Switching rig blends from the field of view in sight to the new one's.
    camera.input.rig = "shoulder".into();
    let start = camera.solve([0., 0.], &NoCollision, 0.).fov_degrees;
    assert_eq!(start, 20.);
    camera.runtime.settle();
    assert_eq!(camera.solve([0., 0.], &NoCollision, 0.).fov_degrees, 45.);
}

#[test]
fn an_unknown_rig_is_refused_with_the_known_ones() {
    let mut camera = Camera::on("eyes");
    camera.input.rig = "drone".into();
    let error = camera
        .runtime
        .solve(&SUBJECT, &camera.input, &NoCollision, FRAME)
        .expect_err("no such rig");
    assert_eq!(error.known, "eyes, shoulder, overview");
}

#[test]
fn a_reloaded_profile_starts_afresh_and_follows_the_input() {
    let mut camera = Camera::on("shoulder");
    camera.input.mode = FovMode::Aim;
    camera
        .runtime
        .replace_profile(profile())
        .expect("the same profile");
    camera.solve([0., 0.], &NoCollision, 0.);
    camera.runtime.settle();
    let pose = camera.solve([0., 0.], &NoCollision, 0.);
    assert!(close(pose.position, Vec3::new(0.6, 1.7, 1.5)), "{pose:?}");
}

#[test]
fn solving_is_deterministic() {
    let run = || {
        let mut camera = Camera::on("shoulder");
        camera.input.mode = FovMode::Aim;
        (0..30)
            .map(|frame| camera.solve([frame as f32 * 3., -10.], &wall_behind(), FRAME))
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

/// A rover turned 90° left (facing -X) at `[10, 1, 0]`, as a mount.
fn rover() -> MountPose {
    MountPose::of_scene_object([10., 1., 0.], Some([0., 90., 0.]))
}

fn mounted(look: MountLook) -> FirstPerson {
    FirstPerson {
        eye: EyePoint::Mount {
            object: "rover".into(),
            offset: [0., 0.5, -0.2],
            look,
        },
        offset: [0., 0., 0.],
        hidden: HiddenParts {
            regions: Vec::new(),
            joints: Vec::new(),
            joint_weight: 0.5,
        },
    }
}

#[test]
fn a_mount_eye_rides_the_object_and_looks_as_its_rig_says() {
    let scene = Anchors {
        joint: |_: &str| None,
        point: |_: &str| None,
        mount: |object: &str| (object == "rover").then(rover),
    };
    let rig = mounted(MountLook::Subject);
    let (subject, source) =
        resolve_eye(&rig.eye, Vec3::ZERO, 1.6, &scene).expect("the rover is in the scene");
    assert_eq!(source, EyeSource::Mount);
    // 0.5 m up and 0.2 m forward along the rover, which faces -X.
    assert!(close(subject.eye, Vec3::new(9.8, 1.5, 0.)), "{subject:?}");
    let forward = |rotation: Quat| rotation * Vec3::NEG_Z;
    // The subject looks 30° right of -Z.
    let look = view_rotation(-30., 0.);
    let (position, rotation) = first_person(&rig, &subject, look);
    assert!(close(position, subject.eye));
    assert!(close(forward(rotation), forward(look)));
    let (_, rotation) = first_person(&mounted(MountLook::Mount), &subject, look);
    assert!(close(forward(rotation), Vec3::NEG_X));
    // Turned with the rover: 30° right of the rover's -X facing.
    let (_, rotation) = first_person(&mounted(MountLook::MountAndSubject), &subject, look);
    assert!(close(forward(rotation), forward(rover().rotation * look)));
    assert!(forward(rotation).x < -0.8 && forward(rotation).z < -0.4);
    // A scene without the object is an error naming it.
    let missing = resolve_eye(&rig.eye, Vec3::ZERO, 1.6, &bare()).expect_err("no rover");
    assert!(missing.contains("\"rover\""), "{missing}");
}

#[test]
fn a_midpoint_eye_sits_between_its_joints_and_a_subject_point_where_supplied() {
    let joints = |name: &str| match name {
        "foot_l" => Some(Vec3::new(-0.1, 0.05, 0.)),
        "foot_r" => Some(Vec3::new(0.3, 0.15, 0.2)),
        _ => None,
    };
    let sight = Vec3::new(0.05, 1.55, -0.3);
    let anchors = Anchors {
        joint: joints,
        point: |name: &str| (name == "eye").then_some(sight),
        mount: |_: &str| None,
    };
    let feet = EyePoint::Midpoint {
        joints: vec!["foot_l".into(), "foot_r".into()],
        when_missing: WhenMissing::Error,
    };
    let (between, source) =
        eye_of(resolve_eye(&feet, Vec3::ZERO, 1.6, &anchors)).expect("both feet");
    assert!(close(between, Vec3::new(0.1, 0.1, 0.1)), "{between}");
    assert_eq!(source, EyeSource::Midpoint);
    let point = |name: &str, when_missing| EyePoint::SubjectPoint {
        point: name.into(),
        when_missing,
    };
    assert_eq!(
        eye_of(resolve_eye(
            &point("eye", WhenMissing::Error),
            Vec3::ZERO,
            1.6,
            &anchors
        )),
        Ok((sight, EyeSource::SubjectPoint))
    );
    // A point the subject does not supply falls back or is reported.
    assert_eq!(
        eye_of(resolve_eye(
            &point("grip", WhenMissing::SubjectEye),
            Vec3::X,
            1.6,
            &anchors
        )),
        Ok((Vec3::new(1., 1.6, 0.), EyeSource::Missing))
    );
    let missing = resolve_eye(&point("grip", WhenMissing::Error), Vec3::X, 1.6, &anchors)
        .expect_err("no grip");
    assert!(missing.contains("\"grip\""), "{missing}");
    // One missing joint makes the whole midpoint missing.
    let hands = EyePoint::Midpoint {
        joints: vec!["hand_l".into(), "foot_r".into()],
        when_missing: WhenMissing::Error,
    };
    assert!(resolve_eye(&hands, Vec3::ZERO, 1.6, &anchors).is_err());
}
