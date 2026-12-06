//! What the layer filter costs a query, measured by hand:
//! `cargo test --release -p steelgum-physics measure_layer_query_cost -- --ignored --nocapture`.
//! The same scene and calls ran against `SceneColliders::solids` before the
//! layers, so the figures in `docs/architecture.md` compare like with like.

use std::time::Instant;

use steelgum::CollisionLayer;

use steelgum::character::{Body, BodyShape, MoveLimits};

use super::{ColliderFilter, SceneColliders};

/// A 20 by 20 grid of 2 m crates on a floor, with a 1 m pad that blocks
/// nothing between each, written at version 6 so the migration gives the
/// crates every layer and the pads none.
fn scene() -> String {
    let mut objects = vec![
        r#"{"id":"floor","center":[0,-0.5,0],"size":[200,1,200],"color":[1,1,1],"solid":true}"#
            .to_owned(),
    ];
    for x in 0..20 {
        for z in 0..20 {
            let (cx, cz) = (x as f32 * 8. - 80., z as f32 * 8. - 80.);
            objects.push(format!(
                r#"{{"id":"crate-{x}-{z}","center":[{cx},1,{cz}],"size":[2,2,2],"color":[1,1,1],"solid":true}}"#
            ));
            objects.push(format!(
                r#"{{"id":"pad-{x}-{z}","center":[{},0.5,{}],"size":[1,1,1],"color":[1,1,1],"solid":false}}"#,
                cx + 4.,
                cz + 4.
            ));
        }
    }
    format!(r#"{{"version":6,"objects":[{}]}}"#, objects.join(","))
}

#[test]
#[ignore = "a measurement, run by hand in release"]
fn measure_layer_query_cost() {
    let scene = steelgum::scene_fixture::load(&scene()).unwrap();
    let start = Instant::now();
    let colliders = SceneColliders::new(&scene);
    let built = start.elapsed();
    let shape = BodyShape::Capsule {
        height: 1.8,
        radius: 0.3,
    };
    let limits = MoveLimits {
        max_step: 0.35,
        max_slope_degrees: 45.,
        snap_to_ground: 0.2,
    };
    for round in 0..3 {
        for layer in [CollisionLayer::Movement, CollisionLayer::Camera] {
            let start = Instant::now();
            let mut hits = 0;
            for index in 0..100_000 {
                let angle = index as f32 * 0.01;
                let origin = [angle.sin() * 50., 1., angle.cos() * 50.];
                let toward = [-origin[0], 0., -origin[2]];
                hits += usize::from(
                    colliders
                        .cast_ray(layer, origin, toward, 100., |_| false)
                        .is_some(),
                );
            }
            let rays = start.elapsed();
            let start = Instant::now();
            let mut feet = [3., 0., 3.];
            for index in 0..20_000 {
                let angle = index as f32 * 0.003;
                let step = [angle.sin() * 0.1, -0.01, angle.cos() * 0.1];
                feet = colliders
                    .move_character(
                        layer,
                        Body {
                            shape,
                            feet,
                            yaw_degrees: 0.,
                        },
                        step,
                        limits,
                        1. / 60.,
                        ColliderFilter::All,
                    )
                    .feet;
            }
            let moves = start.elapsed();
            eprintln!(
                "round {round} {layer:?}: {} colliders built in {:.1} ms, cast_ray {:.3} us each ({hits} hits), move_character {:.3} us each, feet {feet:?}",
                colliders.len(),
                built.as_secs_f64() * 1e3,
                rays.as_secs_f64() * 1e6 / 100_000.,
                moves.as_secs_f64() * 1e6 / 20_000.,
            );
        }
    }
}
