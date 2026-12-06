//! Each collision layer filters its own queries.

use steelgum::logic::Logic;
use steelgum::{CollisionLayer, CollisionLayers, Scene};

use steelgum::character::{Body, BodyShape, MoveLimits};

use super::{ColliderFilter, SceneColliders};

const RADIUS: f32 = 0.3;
const STANDING: BodyShape = BodyShape::Capsule {
    height: 1.8,
    radius: RADIUS,
};
const LIMITS: MoveLimits = MoveLimits {
    max_step: 0.35,
    max_slope_degrees: 45.,
    snap_to_ground: 0.2,
};

fn standing(feet: [f32; 3]) -> Body {
    Body {
        shape: STANDING,
        feet,
        yaw_degrees: 0.,
    }
}
const TICK: f32 = 1. / 60.;

/// A floor, a ceiling the camera and shots stop at but bodies pass, a pane
/// only bodies collide with, a mannequin that stops cameras and shots, and
/// a door that blocks everything.
fn scene() -> Scene {
    load(
        r#"{"version": 6, "objects": [
          {"id": "floor", "center": [0, -0.5, 0], "size": [40, 1, 40], "color": [1, 1, 1], "solid": true},
          {"id": "ceiling", "center": [0, 3, 0], "size": [4, 0.2, 4], "color": [1, 1, 1], "solid": true},
          {"id": "pane", "center": [10, 1, 0], "size": [0.1, 2, 4], "color": [1, 1, 1], "solid": true},
          {"id": "mannequin", "center": [-10, 0.9, 0], "size": [0.5, 1.8, 0.3], "color": [1, 1, 1], "solid": true},
          {"id": "door", "center": [0, 1, -10], "size": [4, 2, 0.2], "color": [1, 1, 1], "solid": true}
        ]}"#,
        &[
            ("ceiling", r#"["camera", "projectiles"]"#),
            ("pane", r#"["movement"]"#),
            ("mannequin", r#"["camera", "projectiles"]"#),
        ],
    )
}

/// Load a version 6 scene, one object per line, whose solid objects the
/// migration gives every layer, then give the listed objects other layers.
fn load(older: &str, layers: &[(&str, &str)]) -> Scene {
    const EVERY: &str = r#""blocks": ["movement", "bodies", "camera", "projectiles"]"#;
    let text = steelgum::scene_fixture::upgrade(older, "scene.json");
    let lines: Vec<String> = text
        .lines()
        .map(|line| {
            let listed = layers
                .iter()
                .find(|(id, _)| line.contains(&format!(r#""id": "{id}""#)));
            match listed {
                Some((_, blocks)) => line.replacen(EVERY, &format!(r#""blocks": {blocks}"#), 1),
                None => line.to_owned(),
            }
        })
        .collect();
    let text = lines.join("\n");
    for (id, blocks) in layers {
        assert!(
            text.contains(&format!(r#""blocks": {blocks}"#)),
            "{id} was relayered"
        );
    }
    Scene::from_json(&text).unwrap()
}

fn first(
    colliders: &SceneColliders,
    layer: CollisionLayer,
    from: [f32; 3],
    to: [f32; 3],
) -> Option<String> {
    colliders
        .cast_ray(layer, from, to, 100., |_| false)
        .map(|hit| hit.object_id)
}

#[test]
fn a_ceiling_that_blocks_the_camera_stops_camera_rays_but_not_movement() {
    let colliders = SceneColliders::new(&scene());
    let up = [0., 1., 0.];
    assert_eq!(
        first(&colliders, CollisionLayer::Camera, [0., 1., 0.], up).as_deref(),
        Some("ceiling")
    );
    assert_eq!(
        first(&colliders, CollisionLayer::Projectiles, [0., 1., 0.], up).as_deref(),
        Some("ceiling")
    );
    assert_eq!(
        first(&colliders, CollisionLayer::Movement, [0., 1., 0.], up),
        None
    );
    // A body jumps straight up through it, but a camera probe stops below it.
    let jump = |layer| {
        colliders
            .move_character(
                layer,
                standing([0., 0., 0.]),
                [0., 3., 0.],
                LIMITS,
                TICK,
                ColliderFilter::All,
            )
            .feet[1]
    };
    assert!(jump(CollisionLayer::Movement) > 2.9, "passes the ceiling");
    assert!(
        jump(CollisionLayer::Camera) < 1.2,
        "stops under the ceiling"
    );
}

#[test]
fn a_pane_stops_bodies_but_not_cameras_or_shots() {
    let colliders = SceneColliders::new(&scene());
    let east = [1., 0., 0.];
    assert_eq!(
        first(&colliders, CollisionLayer::Movement, [5., 1., 0.], east).as_deref(),
        Some("pane")
    );
    assert_eq!(
        first(&colliders, CollisionLayer::Camera, [5., 1., 0.], east),
        None
    );
    assert_eq!(
        first(&colliders, CollisionLayer::Projectiles, [5., 1., 0.], east),
        None
    );
    let walked = colliders.move_character(
        CollisionLayer::Movement,
        standing([9., 0., 0.]),
        [2., 0., 0.],
        LIMITS,
        TICK,
        ColliderFilter::All,
    );
    assert!(walked.feet[0] < 10. - RADIUS + 0.05, "{:?}", walked.feet);
    assert!(
        walked.touched.contains(&"pane".to_owned()),
        "{:?}",
        walked.touched
    );
}

#[test]
fn a_mannequin_stops_shots_and_cameras_and_lets_a_body_stand_in_it() {
    let colliders = SceneColliders::new(&scene());
    let west = [-1., 0., 0.];
    let hits: Vec<_> = colliders
        .ray_hits(CollisionLayer::Projectiles, [-5., 1., 0.], west, 100.)
        .into_iter()
        .map(|hit| hit.object_id)
        .collect();
    assert_eq!(hits, ["mannequin"]);
    assert!(
        colliders
            .ray_hits(CollisionLayer::Movement, [-5., 1., 0.], west, 100.)
            .is_empty()
    );
    let inside = standing([-10., 0., 0.]);
    assert!(colliders.character_fits(CollisionLayer::Movement, inside, ColliderFilter::All));
    assert!(!colliders.character_fits(CollisionLayer::Camera, inside, ColliderFilter::All));
}

#[test]
fn opening_a_door_through_scene_logic_changes_what_it_blocks() {
    let scene = scene();
    let mut colliders = SceneColliders::new(&scene);
    let mut logic = Logic::new(&scene).unwrap();
    let north = [0., 0., -1.];
    assert_eq!(
        first(&colliders, CollisionLayer::Movement, [0., 1., 0.], north).as_deref(),
        Some("door")
    );
    // Open: bodies pass through, shots still stop at it.
    logic
        .set_blocks("door", CollisionLayers::of(&[CollisionLayer::Projectiles]))
        .unwrap();
    colliders.follow(&logic).unwrap();
    assert_eq!(
        first(&colliders, CollisionLayer::Movement, [0., 1., 0.], north),
        None
    );
    assert_eq!(
        first(&colliders, CollisionLayer::Projectiles, [0., 1., 0.], north).as_deref(),
        Some("door")
    );
    // Closed again.
    logic.set_blocks("door", CollisionLayers::ALL).unwrap();
    colliders.follow(&logic).unwrap();
    assert_eq!(
        first(&colliders, CollisionLayer::Movement, [0., 1., 0.], north).as_deref(),
        Some("door")
    );
}

#[test]
fn a_loose_piece_falls_through_objects_that_do_not_block_bodies() {
    let scene = load(
        r#"{"version": 4, "groups": [{"id": "rock", "name": "Rock", "members": ["stone"],
            "structure": {"density": 600, "glue": 1}}], "objects": [
          {"id": "floor", "center": [0, -0.5, 0], "size": [40, 1, 40], "color": [1, 1, 1], "solid": true},
          {"id": "awning", "center": [0, 3, 0], "size": [4, 0.2, 4], "color": [1, 1, 1], "solid": true},
          {"id": "net", "center": [0, 1, 0], "size": [4, 0.2, 4], "color": [1, 1, 1], "solid": true},
          {"id": "stone", "center": [0, 5, 0], "size": [0.5, 0.5, 0.5], "color": [1, 1, 1], "solid": true}
        ]}"#,
        &[
            ("awning", r#"["movement", "camera"]"#),
            ("net", r#"["bodies"]"#),
        ],
    );
    let mut world = SceneColliders::with_structures(&scene);
    for _ in 0..240 {
        world.step();
    }
    let stone = world.piece("stone").unwrap();
    assert!(stone.loose);
    // It passes the awning, which characters stand on, and rests on the
    // net, which only simulated bodies collide with.
    assert!((stone.center[1] - 1.35).abs() < 0.05, "{:?}", stone.center);
}

#[test]
fn a_collider_is_a_sensor_only_when_it_blocks_nothing() {
    let scene = load(
        r#"{"version": 6, "objects": [
          {"id": "marker", "center": [0, 1, 0], "size": [1, 1, 1], "color": [1, 1, 1], "solid": false},
          {"id": "lens", "center": [5, 1, 0], "size": [1, 1, 1], "color": [1, 1, 1], "solid": true}
        ]}"#,
        &[("lens", r#"["camera"]"#)],
    );
    let colliders = SceneColliders::new(&scene);
    assert_eq!(colliders.is_sensor("marker"), Some(true));
    assert_eq!(colliders.is_sensor("lens"), Some(false));
}
