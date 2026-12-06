use std::path::Path;

use steelgum::character::{Intent, parse_profile};

use super::*;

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
    assert_eq!(view_look(&motor), [90., motor.pitch_degrees()]);
    assert_eq!(
        follow_camera(&motor, &profile, &transform),
        Some((
            eye_height(&motor, &profile, &transform),
            SubjectLook::Degrees(view_look(&motor))
        ))
    );
    // Seated, the game places the entity, and the camera subject is kept.
    motor.suspend();
    assert_eq!(follow_camera(&motor, &profile, &transform), None);
}

#[test]
fn the_camera_follows_a_free_look_glance_while_the_body_keeps_its_facing() {
    let profile = profile();
    let scene = steelgum::scene_fixture::load(
        r#"{"version":1,"objects":[{"id":"floor","center":[0,-0.5,0],"size":[20,1,20],"color":[1,1,1],"solid":true}]}"#,
    )
    .expect("a floor");
    let colliders = steelgum_physics::SceneColliders::new(&scene);
    let world = CharacterQueries {
        colliders: &colliders,
        layer: steelgum::CollisionLayer::Movement,
        filter: ColliderFilter::All,
    };
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 90.);
    let glance = Intent {
        look_degrees: [30., 0.],
        look_scale: 1.,
        free_look: true,
        ..Intent::default()
    };
    motor.step(&profile, &glance, &world, 1. / 60.);
    assert_eq!(motor.yaw_degrees(), 90.);
    assert_eq!(view_look(&motor), [120., 0.]);
    let mut transform = Transform::default();
    place_transform(&motor, &profile, &mut transform);
    let (_, look) = follow_camera(&motor, &profile, &transform).expect("a placed character");
    assert_eq!(look, SubjectLook::Degrees([120., 0.]));
}

/// A character standing on a 20 m floor, under a roof `ceiling` metres up
/// when given, as the runner holds it.
fn standing(profile: &CharacterProfile) -> CharacterMotion {
    let motor = CharacterMotor::new(profile, [0.; 3], 0.);
    CharacterMotion {
        motor,
        start: ([0.; 3], 0.),
        platform: None,
        locked_tiers: BTreeSet::new(),
    }
}

fn room(ceiling: Option<f32>) -> steelgum_physics::SceneColliders {
    let roof = ceiling.map_or(String::new(), |height| {
        format!(
            r#",{{"id":"roof","center":[0,{},0],"size":[20,1,20],"color":[1,1,1],"solid":true}}"#,
            height + 0.5
        )
    });
    let scene = steelgum::scene_fixture::load(&format!(
        r#"{{"version":1,"objects":[{{"id":"floor","center":[0,-0.5,0],"size":[20,1,20],"color":[1,1,1],"solid":true}}{roof}]}}"#
    ))
    .expect("a room");
    steelgum_physics::SceneColliders::new(&scene)
}

fn shot(stance: Option<&str>) -> Shot {
    let mut shot = serde_json::json!({"name": "low", "position": [1, 2]});
    if let Some(stance) = stance {
        shot["stance"] = stance.into();
    }
    serde_json::from_value(shot).expect("a shot")
}

#[test]
fn a_shot_stance_gives_the_character_that_stance_eye_and_collider() {
    let profile = profile();
    let colliders = room(None);
    for stance in &profile.stances {
        let mut motion = standing(&profile);
        motion.place([1., 0.01, 2.], 0., 0.);
        place_stance(&mut motion, &profile, &shot(Some(&stance.id)), &colliders)
            .expect("every stance fits on an open floor");
        assert_eq!(motion.motor.stance(), stance.id);
        let mut transform = Transform::default();
        place_transform(&motion.motor, &profile, &mut transform);
        let eye = transform.translation.y + eye_height(&motion.motor, &profile, &transform);
        assert!(
            (eye - (0.01 + stance.eye_height)).abs() < 1e-5,
            "{}",
            stance.id
        );
        assert_eq!(motion.motor.body(&profile).shape, stance.shape);
        let half_height = subject(&profile, &motion.motor).half_extents.y;
        assert!((half_height - stance.shape.height() / 2.).abs() < 1e-5);
    }
}

#[test]
fn a_shot_without_a_stance_returns_to_the_start_stance() {
    let profile = profile();
    let colliders = room(None);
    let mut motion = standing(&profile);
    place_stance(&mut motion, &profile, &shot(Some("prone")), &colliders).expect("prone fits");
    place_stance(&mut motion, &profile, &shot(None), &colliders).expect("standing fits");
    assert_eq!(motion.motor.stance(), profile.start_stance);
}

#[test]
fn a_shot_stance_the_profile_lacks_or_the_room_cannot_hold_is_refused() {
    let profile = profile();
    let mut motion = standing(&profile);
    let error = place_stance(&mut motion, &profile, &shot(Some("kneel")), &room(None))
        .expect_err("kneel is not a stance");
    assert_eq!(
        ErrorChain(&error).to_string(),
        "stance \"kneel\" is not one of the character profile's stances: stand, crouch, prone"
    );
    let low = room(Some(1.5));
    place_stance(&mut motion, &profile, &shot(Some("crouch")), &low).expect("crouching fits");
    let error = place_stance(&mut motion, &profile, &shot(None), &low)
        .expect_err("standing does not fit under 1.5 m");
    assert_eq!(
        error,
        StanceError::Blocked {
            stance: "stand".to_owned()
        }
    );
    assert_eq!(motion.motor.stance(), "crouch");
}
