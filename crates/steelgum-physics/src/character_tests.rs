use super::*;

const STANDING: BodyShape = BodyShape::Capsule {
    height: 1.78,
    radius: 0.28,
};
const TICK: f32 = 1. / 60.;
const LIMITS: MoveLimits = MoveLimits {
    max_step: 0.35,
    max_slope_degrees: 45.,
    snap_to_ground: 0.2,
};

const SCENE: &str = r#"{"version":1,"objects":[
  {"id":"floor","center":[0,-0.5,0],"size":[40,1,40],"color":[1,1,1],"solid":true},
  {"id":"wall","center":[0,1.5,-5],"size":[10,3,1],"color":[1,1,1],"solid":true},
  {"id":"step","center":[5,0.15,0],"size":[2,0.3,4],"color":[1,1,1],"solid":true},
  {"id":"ledge","center":[-5,0.6,0],"size":[2,1.2,4],"color":[1,1,1],"solid":true},
  {"id":"low-cover","center":[0,1.6,5],"size":[4,0.8,2],"color":[1,1,1],"solid":true}
]}"#;

fn colliders() -> SceneColliders {
    SceneColliders::new(&steelgum::scene_fixture::load(SCENE).unwrap())
}

fn standing(feet: [f32; 3]) -> Body {
    Body {
        shape: STANDING,
        feet,
        yaw_degrees: 0.,
    }
}

/// Walk for a number of ticks at a fixed horizontal velocity with gravity.
fn walk(
    colliders: &SceneColliders,
    mut feet: [f32; 3],
    velocity: [f32; 2],
    ticks: usize,
    filter: ColliderFilter<'_>,
) -> BodyMove {
    let mut last = None;
    for _ in 0..ticks {
        let step = [
            velocity[0] * TICK,
            -9.81 * TICK * TICK * 4.,
            velocity[1] * TICK,
        ];
        let moved = colliders.move_character(
            CollisionLayer::Movement,
            standing(feet),
            step,
            LIMITS,
            TICK,
            filter,
        );
        feet = moved.feet;
        last = Some(moved);
    }
    last.unwrap()
}

#[test]
fn walking_into_a_wall_stops_at_its_face() {
    let moved = walk(
        &colliders(),
        [0., 0., 0.],
        [0., -4.],
        120,
        ColliderFilter::All,
    );
    // The wall's near face is at z = -4.5; the capsule radius keeps the feet clear.
    let radius = 0.28;
    assert!(moved.feet[2] > -4.5 + radius - 0.05, "{:?}", moved.feet);
    assert!(moved.feet[2] < -4.5 + radius + 0.05, "{:?}", moved.feet);
    assert!(moved.grounded);
    let ground = moved.ground.expect("the body stands on the floor");
    assert_eq!(ground.id, "floor");
    // The solver rests the body a small gap above the floor's top at
    // zero, and the gap reaches back down to it.
    assert!(ground.gap > 0.001 && ground.gap < 0.03, "{}", ground.gap);
    assert!(
        (moved.feet[1] - ground.gap).abs() < 1e-4,
        "{:?} {}",
        moved.feet,
        ground.gap
    );
    assert!(moved.touched.contains(&"wall".to_owned()));
}

#[test]
fn a_skipped_object_is_walked_through() {
    let skip_wall = |id: &str| id == "wall";
    let moved = walk(
        &colliders(),
        [0., 0., 0.],
        [0., -4.],
        120,
        ColliderFilter::Skip(&skip_wall),
    );
    assert!(moved.feet[2] < -6., "{:?}", moved.feet);
    assert!(!moved.touched.contains(&"wall".to_owned()));
}

#[test]
fn a_low_step_is_climbed_and_a_tall_ledge_blocks() {
    let colliders = colliders();
    let onto_step = walk(&colliders, [2., 0., 0.], [4., 0.], 60, ColliderFilter::All);
    assert!(
        onto_step.feet[1] > 0.25,
        "climbed onto the step: {:?}",
        onto_step.feet
    );
    assert_eq!(
        onto_step.ground.map(|ground| ground.id).as_deref(),
        Some("step")
    );

    let at_ledge = walk(
        &colliders,
        [-2., 0., 0.],
        [-4., 0.],
        60,
        ColliderFilter::All,
    );
    assert!(
        at_ledge.feet[1] < 0.05,
        "stayed on the floor: {:?}",
        at_ledge.feet
    );
    assert!(at_ledge.feet[0] > -4. + 0.28 - 0.05, "{:?}", at_ledge.feet);
}

#[test]
fn standing_room_is_checked_under_low_cover() {
    let colliders = colliders();
    let crouched = BodyShape::Capsule {
        height: 1.18,
        radius: 0.28,
    };
    // The cover's underside is at y = 1.2.
    let under = Body {
        shape: crouched,
        ..standing([0., 0., 5.])
    };
    assert!(colliders.character_fits(CollisionLayer::Movement, under, ColliderFilter::All));
    assert!(!colliders.character_fits(
        CollisionLayer::Movement,
        standing([0., 0., 5.]),
        ColliderFilter::All
    ));
    assert_eq!(
        colliders.character_overlaps(
            CollisionLayer::Movement,
            standing([0., 0., 5.]),
            ColliderFilter::All
        ),
        ["low-cover"]
    );
    assert!(colliders.character_fits(
        CollisionLayer::Movement,
        standing([0., 0., 0.]),
        ColliderFilter::All
    ));
}

#[test]
fn a_box_body_turns_with_its_facing() {
    // A prone body 1.6 m long between two walls 1 m apart.
    let scene = steelgum::scene_fixture::load(
        r#"{"version":1,"objects":[
          {"id":"left","center":[-0.75,0.5,0],"size":[0.5,1,6],"color":[1,1,1],"solid":true},
          {"id":"right","center":[0.75,0.5,0],"size":[0.5,1,6],"color":[1,1,1],"solid":true}
        ]}"#,
    )
    .unwrap();
    let colliders = SceneColliders::new(&scene);
    let prone = |yaw_degrees| Body {
        shape: BodyShape::Box {
            size: [0.56, 0.43, 1.6],
        },
        feet: [0., 0., 0.],
        yaw_degrees,
    };
    assert!(colliders.character_fits(CollisionLayer::Movement, prone(0.), ColliderFilter::All));
    assert!(!colliders.character_fits(CollisionLayer::Movement, prone(90.), ColliderFilter::All));
}

#[test]
fn casts_find_the_distance_to_the_first_collider() {
    let colliders = colliders();
    let lifted = standing([0., 0.4, 0.]);
    let distance = colliders
        .cast_character(
            CollisionLayer::Movement,
            lifted,
            [0., 0., -1.],
            10.,
            ColliderFilter::All,
        )
        .expect("the wall ahead");
    assert!((distance - (4.5 - 0.28)).abs() < 0.01, "{distance}");
    assert_eq!(
        colliders.cast_character(
            CollisionLayer::Movement,
            lifted,
            [0., 0., -1.],
            3.,
            ColliderFilter::All
        ),
        None
    );
    assert_eq!(
        colliders.cast_character(
            CollisionLayer::Movement,
            lifted,
            [0.; 3],
            3.,
            ColliderFilter::All
        ),
        None
    );
}

/// A floor and one structure piece that starts in the air, so it falls
/// loose and settles: debris.
fn debris(size: [f32; 3]) -> SceneColliders {
    let scene = steelgum::scene_fixture::load(&format!(
        r#"{{"version": 4, "groups": [{{"id": "heap", "name": "Heap", "members": ["plank"],
              "structure": {{"density": 300, "glue": 1000}}}}],
            "objects": [
              {{"id": "floor", "center": [0, -0.5, 0], "size": [40, 1, 40], "color": [1, 1, 1], "solid": true}},
              {{"id": "plank", "center": [0, {}, 2], "size": {size:?}, "color": [1, 1, 1], "solid": true}}
            ]}}"#,
        size[1] / 2. + 0.3
    ))
    .unwrap();
    let mut colliders = SceneColliders::with_structures(&scene);
    for _ in 0..240 {
        colliders.step();
    }
    assert!(colliders.piece("plank").is_some_and(|piece| piece.loose));
    colliders
}

#[test]
fn loose_debris_is_found_by_a_filtered_overlap_and_stood_on() {
    let colliders = debris([2., 0.2, 1.2]);
    let on_plank = standing([0., 0., 2.]);
    assert_eq!(
        colliders.character_overlaps(
            CollisionLayer::Movement,
            on_plank,
            ColliderFilter::LoosePieces
        ),
        ["plank"]
    );
    assert!(
        colliders
            .character_overlaps(
                CollisionLayer::Movement,
                standing([0., 0., 0.]),
                ColliderFilter::LoosePieces
            )
            .is_empty()
    );
    // The floor is not debris.
    assert!(colliders.character_fits(
        CollisionLayer::Movement,
        standing([0., 0., -3.]),
        ColliderFilter::LoosePieces
    ));

    // Walking across, the body steps up onto the plank and stands on it.
    let mut feet = [0., 0., 0.];
    let mut stood_on = Vec::new();
    for _ in 0..45 {
        let moved = colliders.move_character(
            CollisionLayer::Movement,
            standing(feet),
            [0., -0.01, 2. * TICK],
            LIMITS,
            TICK,
            ColliderFilter::All,
        );
        feet = moved.feet;
        stood_on.extend(moved.ground.map(|ground| ground.id));
    }
    assert!(stood_on.contains(&"plank".to_owned()), "{stood_on:?}");
    assert!(feet[1] > 0.15, "{feet:?}");
}

#[test]
fn tall_debris_blocks_the_way() {
    let colliders = debris([2., 1.2, 0.4]);
    let moved = walk(&colliders, [0., 0., 0.], [0., 3.], 90, ColliderFilter::All);
    assert!(moved.feet[2] < 2. - 0.2, "{:?}", moved.feet);
    assert!(moved.touched.contains(&"plank".to_owned()));
}
