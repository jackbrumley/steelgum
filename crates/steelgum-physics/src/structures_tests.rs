use super::*;
use steelgum::CollisionLayer;

/// A scene with a floor, the given structure groups and objects.
fn scene(groups: &str, objects: &[String]) -> Scene {
    steelgum::scene_fixture::load(&format!(
        r#"{{"version": 4, "groups": [{groups}], "objects": [
          {{"id": "floor", "center": [0, -0.5, 0], "size": [40, 1, 40], "color": [1, 1, 1], "solid": true}},
          {}
        ]}}"#,
        objects.join(",\n")
    ))
    .unwrap()
}

fn object(id: &str, center: [f32; 3], size: [f32; 3]) -> String {
    format!(
        r#"{{"id": "{id}", "center": {center:?}, "size": {size:?}, "color": [1, 1, 1], "solid": true}}"#
    )
}

fn structure(id: &str, members: &[&str], density: f32, glue: f32) -> String {
    format!(
        r#"{{"id": "{id}", "name": "{id}", "members": {members:?}, "structure": {{"density": {density}, "glue": {glue}}}}}"#
    )
}

fn world(scene: &Scene) -> SceneColliders {
    SceneColliders::with_structures(scene)
}

/// A wall of 1 m by 1 m by 0.2 m bricks, five wide and three high, standing on
/// the floor, with a ledge glued only to the side of the top-right brick.
fn wall(glue: f32) -> Scene {
    let mut objects = Vec::new();
    let mut members = Vec::new();
    for row in 0..3 {
        for column in -2..=2 {
            let id = format!("brick-{row}-{}", column + 2);
            let center = [column as f32, row as f32 + 0.5, 0.];
            objects.push(object(&id, center, [1., 1., 0.2]));
            members.push(id);
        }
    }
    objects.push(object("ledge", [3., 2.5, 0.], [1., 1., 0.2]));
    members.push("ledge".into());
    let members: Vec<&str> = members.iter().map(String::as_str).collect();
    scene(&structure("wall", &members, 600., glue), &objects)
}

/// A post on the floor with an arm glued to its side and a hook hanging
/// from the arm's tip. The hook's glue is far stronger than the arm's.
fn gallows() -> Scene {
    let objects = [
        object("post", [0., 1.5, 0.], [0.2, 3., 0.2]),
        object("arm", [0.6, 2.9, 0.], [1., 0.2, 0.2]),
        object("hook", [0.9, 2.3, 0.], [0.2, 1., 0.2]),
    ];
    let group = r#"{"id": "gallows", "name": "Gallows", "members": ["post", "arm", "hook"],
      "structure": {"density": 600, "glue": 5000,
        "bonds": [{"between": ["arm", "hook"], "glue": 1000000}]}}"#;
    scene(group, &objects)
}

/// Push the arm away from the post hard enough to break its glue.
fn knock_off_the_arm(world: &mut SceneColliders) {
    world
        .apply_impulse("arm", [1.1, 2.9, 0.], [400., 0., 0.])
        .unwrap();
}

fn run(world: &mut SceneColliders, steps: usize) {
    for _ in 0..steps {
        world.step();
    }
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    Vector::from_array(a).distance(Vector::from_array(b))
}

#[test]
fn a_glued_wall_stands_under_gravity_without_moving() {
    let scene = wall(5_000.);
    let mut world = world(&scene);
    run(&mut world, 300);
    for piece in world.pieces() {
        let authored = scene.object(piece.id).unwrap();
        assert!(!piece.loose, "{} fell", piece.id);
        assert_eq!(piece.center, authored.center, "{} moved", piece.id);
        assert_eq!(piece.rotation, [0., 0., 0., 1.]);
    }
    assert!(world.broken_bonds().is_empty());
    assert!(world.released().is_empty());
    // 1 m × 1 m × 0.2 m at 600 kg/m³.
    assert!((world.piece_mass("ledge").unwrap() - 120.).abs() < 1e-3);
}

#[test]
fn a_blast_breaks_glue_near_its_centre_only() {
    let scene = wall(17_000.);
    let mut world = world(&scene);
    let center = [0., 1.5, 0.6];
    world
        .blast(Blast {
            center,
            impulse: 1_000.,
            radius: 1.5,
        })
        .unwrap();
    world.step();
    let broken = world.broken_bonds();
    assert!(!broken.is_empty());
    for bond in broken {
        assert!(
            distance(bond.point, center) < 1.5,
            "{:?} broke {} m away",
            bond.between,
            distance(bond.point, center)
        );
    }
    // The centre brick is blown out; the corners and the ledge still stand.
    assert!(world.released().contains(&"brick-1-2".to_owned()));
    for id in ["brick-0-0", "brick-0-4", "brick-2-0", "brick-2-4", "ledge"] {
        assert!(!world.piece(id).unwrap().loose, "{id} came loose");
    }
    run(&mut world, 30);
    let blown = world.piece("brick-1-2").unwrap();
    assert!(
        blown.center[2] < -0.5,
        "the centre brick flew away from the blast: {blown:?}"
    );
}

#[test]
fn unsupported_pieces_fall_while_supported_pieces_stay() {
    let scene = gallows();
    let mut world = world(&scene);
    knock_off_the_arm(&mut world);
    world.step();
    let broken: Vec<_> = world
        .broken_bonds()
        .iter()
        .map(|bond| bond.between.clone())
        .collect();
    assert_eq!(broken, [["post".to_owned(), "arm".to_owned()]]);
    assert_eq!(world.released(), ["arm", "hook"]);
    run(&mut world, 300);
    let post = world.piece("post").unwrap();
    assert!(!post.loose);
    assert_eq!(post.center, [0., 1.5, 0.]);
    for id in ["arm", "hook"] {
        let piece = world.piece(id).unwrap();
        assert!(piece.center[1] < 1., "{id} fell: {piece:?}");
        assert!(piece.sleeping, "{id} came to rest: {piece:?}");
    }
}

#[test]
fn an_impulse_at_a_point_gives_the_expected_linear_and_angular_response() {
    let size = [1., 0.2, 0.4];
    let scene = scene(
        &structure("board", &["plank"], 500., 1.),
        &[object("plank", [0., 10., 0.], size)],
    );
    let mut world = world(&scene);
    let mass = 500. * size.iter().product::<f32>();
    assert!((world.piece_mass("plank").unwrap() - mass).abs() < 1e-3);
    assert!(world.piece("plank").unwrap().loose, "nothing holds it up");

    // Push the end of the plank sideways.
    let impulse = 4.;
    world
        .apply_impulse("plank", [0.5, 10., 0.], [0., 0., impulse])
        .unwrap();
    world.step();
    let plank = world.piece("plank").unwrap();
    let expected = [0., -9.81 * STEP_SECONDS, impulse / mass];
    for (actual, expected) in plank.linear_velocity.iter().zip(expected) {
        assert!((actual - expected).abs() < 1e-4, "{plank:?}");
    }
    // r × J = (0.5, 0, 0) × (0, 0, J) turns the plank about −y.
    let inertia_y = mass / 12. * (size[0] * size[0] + size[2] * size[2]);
    let spin = -0.5 * impulse / inertia_y;
    let [x, y, z] = plank.angular_velocity;
    assert!(x.abs() < 1e-4 && z.abs() < 1e-4, "{plank:?}");
    assert!((y - spin).abs() < 1e-3 * spin.abs(), "{y} vs {spin}");
}

#[test]
fn glued_loose_pieces_hold_when_set_down_and_break_when_dropped() {
    let pair = |height: f32| {
        let objects = [
            object("under", [0., height + 0.25, 0.], [0.5, 0.5, 0.5]),
            object("over", [0., height + 0.75, 0.], [0.5, 0.5, 0.5]),
        ];
        // The upper block weighs 736 N. Setting the pair down from 2 cm
        // loads the glue to about 12 kN for one substep; landing from 8 m,
        // to about 40 kN.
        world(&scene(
            &structure("pair", &["under", "over"], 600., 20_000.),
            &objects,
        ))
    };
    let mut gentle = pair(0.02);
    let mut broken = Vec::new();
    for _ in 0..120 {
        gentle.step();
        broken.extend_from_slice(gentle.broken_bonds());
    }
    assert!(broken.is_empty(), "{broken:?}");

    let mut dropped = pair(8.);
    for _ in 0..180 {
        dropped.step();
        broken.extend_from_slice(dropped.broken_bonds());
    }
    assert_eq!(broken.len(), 1, "{broken:?}");
    assert_eq!(broken[0].between, ["under", "over"]);
}

#[test]
fn falling_debris_breaks_the_glue_it_lands_on() {
    // The shelf is glued to a static post; a heavy block drops onto it.
    let objects = [
        object("post", [0., 1., 0.], [0.2, 2., 0.2]),
        object("shelf", [0.6, 1.9, 0.], [1., 0.2, 1.]),
        object("block", [0.6, 4., 0.], [0.5, 0.5, 0.5]),
    ];
    let groups = [
        structure("rack", &["shelf"], 600., 30_000.),
        structure("weight", &["block"], 2_000., 1.),
    ]
    .join(",");
    let mut world = world(&scene(&groups, &objects));
    let mut released = Vec::new();
    for _ in 0..90 {
        world.step();
        released.extend_from_slice(world.released());
    }
    assert_eq!(released, ["shelf"]);
}

#[test]
fn the_same_inputs_give_an_identical_result() {
    let simulate = || {
        let mut world = world(&wall(6_000.));
        let mut broken = Vec::new();
        for step in 0..240 {
            if step == 10 {
                world
                    .blast(Blast {
                        center: [0.5, 1., 0.5],
                        impulse: 1_800.,
                        radius: 3.,
                    })
                    .unwrap();
            }
            world.step();
            broken.extend_from_slice(world.broken_bonds());
        }
        let poses: Vec<_> = world
            .pieces()
            .map(|piece| {
                (
                    piece.id.to_owned(),
                    piece.center.map(f32::to_bits),
                    piece.rotation.map(f32::to_bits),
                )
            })
            .collect();
        (poses, broken)
    };
    let first = simulate();
    assert!(!first.1.is_empty());
    // Bit patterns, so even a last-digit difference fails.
    assert_eq!(first, simulate());
}

#[test]
fn ray_casts_see_pieces_where_they_have_moved() {
    let mut world = world(&gallows());
    knock_off_the_arm(&mut world);
    run(&mut world, 300);
    let arm = world.piece("arm").unwrap().center;
    let down = world
        .cast_ray(
            CollisionLayer::Projectiles,
            [arm[0], 10., arm[2]],
            [0., -1., 0.],
            20.,
            |_| false,
        )
        .unwrap();
    assert_eq!(down.object_id, "arm");
    // Where the arm was there is now only air.
    let across = world.cast_ray(
        CollisionLayer::Projectiles,
        [5., 2.9, 0.],
        [-1., 0., 0.],
        4.5,
        |_| false,
    );
    assert!(across.is_none(), "{across:?}");
}

#[test]
fn impulses_need_known_objects_and_finite_values_and_pieces_cannot_be_moved() {
    let mut world = world(&gallows());
    assert_eq!(
        world.apply_impulse("ghost", [0.; 3], [1., 0., 0.]),
        Err(ImpulseError::UnknownObject("ghost".into()))
    );
    assert_eq!(
        world.apply_impulse("arm", [0.; 3], [f32::NAN, 0., 0.]),
        Err(ImpulseError::Invalid)
    );
    let blast = |impulse, radius| Blast {
        center: [0.; 3],
        impulse,
        radius,
    };
    assert_eq!(world.blast(blast(10., 0.)), Err(ImpulseError::Invalid));
    assert_eq!(
        world.blast(blast(f32::INFINITY, 1.)),
        Err(ImpulseError::Invalid)
    );
    // The floor is static and absorbs any push.
    world
        .apply_impulse("floor", [0.; 3], [0., -1e6, 0.])
        .unwrap();
    world.step();
    assert!(world.released().is_empty());
    assert_eq!(
        world.move_object("arm", [5., 0.5, 0.]),
        Err(crate::MoveError::Simulated("arm".into()))
    );
}
