//! Orbit rigs: run-time views within the rig's limits, centres that turn
//! with the subject or sit on an eye point, framing and pull-in.

use glam::{Mat3, Quat, Vec3};

use super::orbit::orbit;
use super::*;

fn close(a: Vec3, b: Vec3) -> bool {
    a.distance(b) < 1e-4
}

/// A subject at `[1, 0, 2]` with its eye 1.6 m up.
const SUBJECT: SubjectPose = SubjectPose {
    origin: Vec3::new(1., 0., 2.),
    eye: Vec3::new(1., 1.6, 2.),
    mount_rotation: Quat::IDENTITY,
};

/// An orbit 3 m from a point 1 m above the subject, from behind it (yaw
/// 0 looks towards -Z), level, with run-time distances from 1 to 6 m.
fn inspect() -> Orbit {
    Orbit {
        center: OrbitCenter::Subject { height: 1. },
        distance: 3.,
        yaw_degrees: 0.,
        pitch_degrees: 0.,
        follows_view: false,
        pitch_limits_degrees: [-60., 70.],
        framing_offset: 0.,
        distance_limits_metres: [1., 6.],
        pull_in: OrbitPullIn::None,
    }
}

fn level() -> Quat {
    view_rotation(0., 0.)
}

#[test]
fn an_orbit_request_turns_and_zooms_within_the_rig_limits() {
    let center = Vec3::new(1., 1., 2.);
    let (position, rotation) = orbit(&inspect(), &SUBJECT, level(), None, &NoCollision);
    assert!(close(position, center + Vec3::Z * 3.), "{position}");
    assert!(close(rotation * Vec3::NEG_Z, Vec3::NEG_Z));
    // From the subject's left (yaw 90 looks towards -X), 2 m away.
    let asked = OrbitView {
        yaw_degrees: 90.,
        pitch_degrees: 0.,
        distance: 2.,
        center_offset: [0., 0., 0.],
    };
    let (position, _) = orbit(&inspect(), &SUBJECT, level(), Some(&asked), &NoCollision);
    assert!(close(position, center + Vec3::X * 2.), "{position}");
    // Too far and too steep: kept to 6 m and 70° up.
    let asked = OrbitView {
        yaw_degrees: 0.,
        pitch_degrees: 85.,
        distance: 50.,
        center_offset: [0., 0., 0.],
    };
    let (position, rotation) = orbit(&inspect(), &SUBJECT, level(), Some(&asked), &NoCollision);
    assert!((position.distance(center) - 6.).abs() < 1e-4);
    let [_, pitch] = yaw_pitch(rotation);
    assert!((pitch + 70.).abs() < 1e-3, "{pitch}");
}

#[test]
fn a_framing_offset_moves_the_camera_aside_by_a_share_of_the_distance() {
    let rig = Orbit {
        framing_offset: 0.32,
        ..inspect()
    };
    let (position, rotation) = orbit(&rig, &SUBJECT, level(), None, &NoCollision);
    // 0.32 × 3 m to the right, looking parallel to the unframed camera.
    assert!(close(position, Vec3::new(1. + 0.96, 1., 5.)), "{position}");
    assert!(close(rotation * Vec3::NEG_Z, Vec3::NEG_Z));
}

#[test]
fn a_sphere_pull_in_stops_the_camera_before_a_wall() {
    // A wall 1.5 m behind the centre, across the camera's way.
    let wall = BoxProbe::new(vec![SolidBox {
        center: Vec3::new(1., 1., 4.),
        axes: Mat3::IDENTITY,
        half_extents: Vec3::new(5., 5., 0.5),
    }]);
    let open = orbit(&inspect(), &SUBJECT, level(), None, &wall).0;
    assert!(close(open, Vec3::new(1., 1., 5.)), "no pull-in stays put");
    let rig = Orbit {
        pull_in: OrbitPullIn::Sphere { radius: 0.2 },
        framing_offset: 0.32,
        ..inspect()
    };
    let (position, _) = orbit(&rig, &SUBJECT, level(), None, &wall);
    // The sphere touches the wall's near face at 3.5 m less its radius;
    // the framing shrinks with the distance.
    let share = (3.5 - 0.2 - 2.) / 3.;
    let expected = Vec3::new(1., 1., 2.) + Vec3::new(0.32, 0., 1.) * 3. * share;
    assert!(close(position, expected), "{position} vs {expected}");
}

#[test]
fn a_facing_centre_turns_with_the_subject_and_an_eye_centre_sits_on_it() {
    let rig = Orbit {
        center: OrbitCenter::Facing {
            offset: [0.5, 1., 0.],
        },
        ..inspect()
    };
    // Facing -X (yaw 90), 0.5 m to the right is towards -Z.
    let facing_left = view_rotation(90., 20.);
    let (position, _) = orbit(&rig, &SUBJECT, facing_left, None, &NoCollision);
    let center = Vec3::new(1., 1., 1.5);
    assert!(close(position, center + Vec3::Z * 3.), "{position}");
    let rig = Orbit {
        center: OrbitCenter::Eye {
            eye: EyePoint::Joint {
                joint: "hand_r".into(),
                when_missing: WhenMissing::Error,
            },
        },
        ..inspect()
    };
    let as_rig = Rig {
        id: "hand".into(),
        view: RigView::Orbit(rig.clone()),
        fov: FovModes {
            default_degrees: 50.,
            aim_degrees: 50.,
            zoom_degrees: 50.,
            blend_seconds: 0.,
        },
        near_clip: 0.05,
    };
    assert!(as_rig.needs_subject());
    let hand = Vec3::new(1.3, 1.1, 1.8);
    let anchors = Anchors {
        joint: |name: &str| (name == "hand_r").then_some(hand),
        point: |_: &str| None,
        mount: |_: &str| None,
    };
    let (subject, source) =
        subject_pose(&as_rig, SUBJECT.origin, 1.6, &anchors).expect("the hand is found");
    assert_eq!(source, EyeSource::Joint);
    let (position, _) = orbit(&rig, &subject, level(), None, &NoCollision);
    assert!(close(position, hand + Vec3::Z * 3.), "{position}");
}

#[test]
fn an_orbit_request_for_the_authored_view_shows_the_same_camera() {
    let mut runtime = CameraRuntime::new(super::tests::profile()).expect("a runtime");
    let mut input = runtime.default_input();
    input.rig = "overview".into();
    input.orbit = Some(OrbitView {
        yaw_degrees: 0.,
        pitch_degrees: 30.,
        distance: 10.,
        center_offset: [0., 0., 0.],
    });
    let asked = runtime
        .solve(&SUBJECT, &input, &NoCollision, 0.)
        .expect("a pose");
    input.orbit = None;
    let authored = runtime
        .solve(&SUBJECT, &input, &NoCollision, 0.)
        .expect("a pose");
    // The test profile's overview is 10 m at 30°, so asking for the same
    // view shows the same camera.
    assert!(close(asked.position, authored.position));
}

#[test]
fn an_orbit_request_moves_the_centre_in_the_facing_frame() {
    // Facing -X (yaw 90): 0.5 m right is towards -Z, and 0.9 m up.
    let facing_left = view_rotation(90., 0.);
    let asked = OrbitView {
        yaw_degrees: 90.,
        pitch_degrees: 0.,
        distance: 2.,
        center_offset: [0.5, 0.9, 0.],
    };
    let (plain, _) = orbit(
        &inspect(),
        &SUBJECT,
        facing_left,
        Some(&OrbitView {
            center_offset: [0., 0., 0.],
            ..asked
        }),
        &NoCollision,
    );
    let (moved, _) = orbit(
        &inspect(),
        &SUBJECT,
        facing_left,
        Some(&asked),
        &NoCollision,
    );
    assert!(
        close(moved - plain, Vec3::new(0., 0.9, -0.5)),
        "{}",
        moved - plain
    );
    let bad = OrbitView {
        center_offset: [0., f32::NAN, 0.],
        ..asked
    };
    assert!(!bad.is_finite());
}
