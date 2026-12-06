//! What one character motor tick costs through real scene colliders.
//!
//! Run it in release, single-threaded, when a change to the motor or its
//! queries needs a number:
//!
//! ```sh
//! cargo test --release -p steelgum-physics character_cost -- --ignored --nocapture --test-threads=1
//! ```

use std::path::Path;
use std::time::Instant;

use steelgum::character::{CharacterMotor, CharacterProfile, Intent, parse_profile};

use super::*;

const TICK: f32 = 1. / 60.;
const TICKS: usize = 20_000;

fn profile() -> CharacterProfile {
    parse_profile(
        include_str!("../../../schemas/steelgum.character-profile/example.json"),
        Path::new("example.json"),
    )
    .expect("the example profile")
}

/// A floor with cover, a step and a wall to walk into.
fn colliders() -> SceneColliders {
    let json = r#"{"version":1,"objects":[
      {"id":"floor","center":[0,-0.5,0],"size":[80,1,80],"color":[1,1,1],"solid":true},
      {"id":"cover","center":[0,0.45,0],"size":[2,0.9,0.5],"color":[1,1,1],"solid":true},
      {"id":"step","center":[3,0.1,-2],"size":[2,0.2,2],"color":[1,1,1],"solid":true},
      {"id":"wall","center":[0,1,-6],"size":[10,2,0.5],"color":[1,1,1],"solid":true}
    ]}"#;
    SceneColliders::new(&steelgum::scene_fixture::load(json).expect("the cost scene"))
}

/// A script that walks, sprints in every direction, turns and jumps.
/// With `rules`, aiming also locks the sprint and holds the breath drain
/// on every other second, and free look is held on every other two seconds.
fn script(rules: bool) -> Vec<Intent> {
    (0..TICKS)
        .map(|tick| Intent {
            locked_tiers: if rules && tick % 120 < 60 {
                ["sprint".to_owned()].into()
            } else {
                Default::default()
            },
            drains: if rules && tick % 120 < 60 {
                ["breath".to_owned()].into()
            } else {
                Default::default()
            },
            movement: [((tick / 40) % 3) as f32 - 1., ((tick / 90) % 3) as f32 - 1.],
            look_pixels: [((tick % 11) as f32) - 5., 0.],
            look_scale: 1.,
            jump: tick % 45 == 0,
            free_look: rules && tick % 240 < 120,
            tier: (tick % 100 < 60).then(|| "sprint".to_owned()),
            ..Intent::default()
        })
        .collect()
}

#[test]
#[ignore = "a measurement, not a check: run it in release with --nocapture"]
fn character_cost_per_tick() {
    for rules in [false, true] {
        let micros = best_mean_micros(&script(rules));
        println!(
            "character motor tick, locks, drains and free look {}: {micros:.2} µs (best of 5 runs of {TICKS} ticks)",
            if rules { "held" } else { "idle" }
        );
    }
}

/// The best mean microseconds per tick over five runs of the script.
fn best_mean_micros(script: &[Intent]) -> f64 {
    let profile = profile();
    let colliders = colliders();
    let world = CharacterQueries {
        colliders: &colliders,
        layer: CollisionLayer::Movement,
        filter: ColliderFilter::All,
    };
    let mut best = f64::MAX;
    for _ in 0..5 {
        let mut motor = CharacterMotor::new(&profile, [0., 0., 3.], 0.);
        let started = Instant::now();
        for intent in script {
            motor.step(&profile, intent, &world, TICK);
        }
        let micros = started.elapsed().as_secs_f64() * 1e6 / TICKS as f64;
        best = best.min(micros);
    }
    best
}
