use std::path::Path;

use steelgum::character::parse_profile;

use super::*;
use crate::runner::camera::JointSearch;

fn profile() -> CharacterProfile {
    parse_profile(
        include_str!("../../../../schemas/steelgum.character-profile/example.json"),
        Path::new("example.json"),
    )
    .expect("the example profile")
}

#[test]
fn a_turned_box_reaches_further_along_the_world_axes() {
    let mut profile = profile();
    profile.start_stance = "prone".to_owned();
    let facing = |yaw| subject(&profile, &CharacterMotor::new(&profile, [0.; 3], yaw));
    let ahead = facing(0.).half_extents;
    assert!(
        (ahead - Vec3::new(0.28, 0.215, 0.82)).length() < 1e-5,
        "{ahead}"
    );
    let across = facing(90.).half_extents;
    assert!(
        (across - Vec3::new(0.82, 0.215, 0.28)).length() < 1e-5,
        "{across}"
    );
}

#[test]
fn only_the_platform_stood_on_since_the_last_tick_carries() {
    let lift = |height: f32| ("lift".to_owned(), [0., height, 0.]);
    let raised = platform_motion(Some(&lift(1.)), Some(&lift(1.25)));
    assert_eq!(raised, [0., 0.25, 0.]);
    let other = ("floor".to_owned(), [0., 0., 0.]);
    assert_eq!(platform_motion(Some(&lift(1.)), Some(&other)), [0.; 3]);
    assert_eq!(platform_motion(None, Some(&lift(1.))), [0.; 3]);
    assert_eq!(platform_motion(Some(&lift(1.)), None), [0.; 3]);
}

#[test]
fn the_body_centre_and_facing_drive_the_transform() {
    let profile = profile();
    let motor = CharacterMotor::new(&profile, [1., 0.5, 2.], 90.);
    let mut transform = Transform::default();
    place_transform(&motor, &profile, &mut transform);
    assert!((transform.translation - Vec3::new(1., 0.5 + 0.89, 2.)).length() < 1e-5);
    // Facing 90 degrees looks towards -X.
    assert!((transform.forward().as_vec3() - Vec3::NEG_X).length() < 1e-5);
}

#[test]
fn the_camera_eye_sits_at_the_stance_eye_above_the_body_centre() {
    let mut profile = profile();
    let feet = [1., 0.5, 2.];
    let mut heights = Vec::new();
    for stance in ["stand", "prone"] {
        profile.start_stance = stance.to_owned();
        let motor = CharacterMotor::new(&profile, feet, 0.);
        let mut transform = Transform::default();
        place_transform(&motor, &profile, &mut transform);
        let height = eye_height(&motor, &profile, &transform);
        let eye = profile
            .stances
            .iter()
            .find(|candidate| candidate.id == stance)
            .expect("declared stance")
            .eye_height;
        // The rig adds the height to the body centre and reaches the eye.
        assert!(
            (transform.translation.y + height - (feet[1] + eye)).abs() < 1e-5,
            "{stance}: {height}"
        );
        heights.push(height);
    }
    assert!(
        heights[0] > heights[1],
        "lying down lowers the eye: {heights:?}"
    );
}

#[test]
fn the_camera_looks_with_the_motor_until_the_character_is_suspended() {
    let profile = profile();
    let mut motor = CharacterMotor::new(&profile, [1., 0.5, 2.], 90.);
    let mut transform = Transform::default();
    place_transform(&motor, &profile, &mut transform);
    let body = Entity::from_raw_u32(7).expect("an entity");
    let before = CameraSubject {
        eye_height: 0.,
        look: SubjectLook::Facing,
        joints: JointSearch::Under(body),
    };
    assert_eq!(view_look(&motor), [90., motor.pitch_degrees()]);
    let followed = follow_camera(&motor, &profile, &transform, &before);
    assert_eq!(followed.look, SubjectLook::Degrees(view_look(&motor)));
    assert_eq!(
        followed.eye_height,
        eye_height(&motor, &profile, &transform)
    );
    // The game's choice of body for joints stays.
    assert_eq!(followed.joints, JointSearch::Under(body));
    // Seated, the game places the entity, and the camera subject is kept.
    motor.suspend();
    assert_eq!(follow_camera(&motor, &profile, &transform, &before), before);
}
