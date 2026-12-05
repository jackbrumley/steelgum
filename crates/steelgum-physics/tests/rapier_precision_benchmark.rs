//! Rapier `f32` against `f64`: step and query cost on the same scene, for the
//! large-world precision decision in `docs/precision-estimate.md`.
//!
//! Both builds use the same Rapier version and `enhanced-determinism`, as
//! `steelgum-physics` does. The scene stands in for a Steelgum game tick: a few
//! hundred static boxes, 100 capsule characters moved by Rapier's character
//! controller with a ground probe and a hitscan ray each, and piles of dynamic
//! crates. Each tick times the character queries and the physics step apart.
//!
//! It is a measurement, not a check, so it is ignored by default. Run it in
//! release mode on an otherwise idle machine:
//!
//! ```sh
//! cargo test --release -p steelgum-physics --test rapier_precision_benchmark \
//!     -- --ignored --nocapture
//! ```

use std::time::Duration;

/// Ticks measured per round, after the warm-up: ten seconds at 60 Hz.
const TICKS: usize = 600;
/// Ticks run before measuring, so the dynamic piles start to settle and the
/// caches are warm.
const WARM_UP: usize = 60;
/// Each build runs this many times, alternating, and the samples are pooled.
const ROUNDS: usize = 5;
const TICK_SECONDS: f64 = 1. / 60.;
const STATIC_GRID: usize = 20;
const CHARACTER_GRID: usize = 10;
const CHARACTER_SPACING: f64 = 24.;
const PILES: usize = 20;
const CRATES_PER_PILE: usize = 10;
const CRATE_HALF: f64 = 0.4;
const HITSCAN_RANGE: f64 = 300.;
const WALK_SPEED: f64 = 4.;

/// A box placed in the scene: its centre and half extents.
#[derive(Clone, Copy)]
struct Placed {
    center: [f64; 3],
    half: [f64; 3],
}

/// The static scene: a ground slab and a grid of walls and blocks of varied size.
fn static_boxes() -> Vec<Placed> {
    let extent = STATIC_GRID as f64 * 12.;
    let mut boxes = vec![Placed {
        center: [extent / 2., -0.5, extent / 2.],
        half: [extent, 0.5, extent],
    }];
    for row in 0..STATIC_GRID {
        for column in 0..STATIC_GRID {
            if boxes.len() == STATIC_GRID * STATIC_GRID {
                return boxes;
            }
            let variation = ((row * 7 + column * 13) % 5) as f64;
            let half = [
                0.5 + variation * 0.4,
                0.5 + variation * 0.3,
                0.5 + (4. - variation) * 0.4,
            ];
            boxes.push(Placed {
                center: [row as f64 * 12., half[1], column as f64 * 12.],
                half,
            });
        }
    }
    boxes
}

/// Character feet positions, between the static blocks.
fn character_spawns() -> Vec<[f64; 3]> {
    (0..CHARACTER_GRID * CHARACTER_GRID)
        .map(|index| {
            let row = (index / CHARACTER_GRID) as f64;
            let column = (index % CHARACTER_GRID) as f64;
            [
                row * CHARACTER_SPACING + 6.,
                0.05,
                column * CHARACTER_SPACING + 6.,
            ]
        })
        .collect()
}

/// Piles of dynamic crates beside the characters' walking circles, so the
/// characters push into them and keep some of them awake.
fn crates() -> Vec<[f64; 3]> {
    let mut centres = Vec::with_capacity(PILES * CRATES_PER_PILE);
    for pile in 0..PILES {
        let x = (pile % 5) as f64 * 2. * CHARACTER_SPACING + 6. + 4.5;
        let z = (pile / 5) as f64 * 2. * CHARACTER_SPACING + 6.;
        for level in 0..CRATES_PER_PILE {
            let y = CRATE_HALF + level as f64 * (2. * CRATE_HALF + 0.01);
            // Every other crate is offset a little, so the piles are not perfect.
            let shift = if level % 2 == 0 { 0. } else { 0.05 };
            centres.push([x + shift, y, z]);
        }
    }
    centres
}

/// The walking direction of a character on a tick: each walks a circle of
/// about 4 m radius, starting at its own phase.
fn walk_direction(character: usize, tick: usize) -> [f64; 2] {
    let angle = character as f64 * 2.399 + tick as f64 * WALK_SPEED * TICK_SECONDS / 4.;
    [angle.cos(), angle.sin()]
}

/// The hitscan direction of a character on a tick: level, slightly down, sweeping.
fn aim_direction(character: usize, tick: usize) -> [f64; 3] {
    let angle = character as f64 * 0.731 + tick as f64 * 0.05;
    [angle.cos(), -0.02, angle.sin()]
}

/// Samples from one build.
#[derive(Default)]
struct Timings {
    query: Vec<Duration>,
    step: Vec<Duration>,
    /// Sum of the characters' final coordinates, so the work cannot be
    /// optimised away and the two builds can be compared for sanity.
    checksum: f64,
    hits: usize,
}

impl Timings {
    fn extend(&mut self, other: Timings) {
        self.query.extend(other.query);
        self.step.extend(other.step);
        self.checksum += other.checksum;
        self.hits += other.hits;
    }
}

/// Mean, median and 95th percentile of a set of samples, in microseconds.
/// The median resists other load on the machine better than the mean.
struct Summary {
    mean: f64,
    median: f64,
    p95: f64,
}

fn summary(samples: &[Duration]) -> Summary {
    let mut micros: Vec<f64> = samples
        .iter()
        .map(|sample| sample.as_secs_f64() * 1e6)
        .collect();
    micros.sort_by(f64::total_cmp);
    let mean = micros.iter().sum::<f64>() / micros.len() as f64;
    let rank = |percent: usize| micros[(micros.len() * percent).div_ceil(100).saturating_sub(1)];
    Summary {
        mean,
        median: rank(50),
        p95: rank(95),
    }
}

/// One build of the same scenario. `$narrow` turns the scenario's `f64`
/// layout into the build's `Real`.
macro_rules! scenario {
    ($module:ident, $rapier:ident, $narrow:expr) => {
        mod $module {
            use std::time::Instant;

            use $rapier::control::{
                CharacterAutostep, CharacterLength, KinematicCharacterController,
            };
            use $rapier::parry::query::ShapeCastOptions;
            use $rapier::prelude::*;

            use super::{Placed, Timings};

            fn real(value: f64) -> Real {
                ($narrow)(value)
            }

            fn vector([x, y, z]: [f64; 3]) -> Vector {
                Vector::new(real(x), real(y), real(z))
            }

            struct Character {
                body: RigidBodyHandle,
                feet: Vector,
            }

            struct Bench {
                world: PhysicsWorld,
                characters: Vec<Character>,
                controller: KinematicCharacterController,
                capsule: Capsule,
            }

            const HEIGHT: f64 = 1.8;
            const RADIUS: f64 = 0.35;

            impl Bench {
                fn new() -> Self {
                    let mut world = PhysicsWorld::new();
                    world.integration_parameters.dt = real(super::TICK_SECONDS);
                    for Placed { center, half } in super::static_boxes() {
                        let collider =
                            ColliderBuilder::cuboid(real(half[0]), real(half[1]), real(half[2]))
                                .translation(vector(center));
                        world.insert_collider(collider, None);
                    }
                    for centre in super::crates() {
                        let half = real(super::CRATE_HALF);
                        let body = world
                            .insert_body(RigidBodyBuilder::dynamic().translation(vector(centre)));
                        world
                            .insert_collider(ColliderBuilder::cuboid(half, half, half), Some(body));
                    }
                    let capsule = Capsule::new_y(real(HEIGHT / 2. - RADIUS), real(RADIUS));
                    let characters = super::character_spawns()
                        .into_iter()
                        .map(|feet| {
                            let feet = vector(feet);
                            let body = world.insert_body(
                                RigidBodyBuilder::kinematic_position_based()
                                    .translation(centre(feet)),
                            );
                            world.insert_collider(
                                ColliderBuilder::new(SharedShape::new(capsule)),
                                Some(body),
                            );
                            Character { body, feet }
                        })
                        .collect();
                    Self {
                        world,
                        characters,
                        controller: controller(),
                        capsule,
                    }
                }

                /// The character work of one tick: move, probe the ground and fire.
                fn queries(&mut self, tick: usize) -> usize {
                    let mut hits = 0;
                    let dt = real(super::TICK_SECONDS);
                    for (index, character) in self.characters.iter_mut().enumerate() {
                        let filter = QueryFilter::default().exclude_rigid_body(character.body);
                        let queries = self.world.query_pipeline_with_filter(filter);
                        let pose = Pose::from_translation(centre(character.feet));
                        let [x, z] = super::walk_direction(index, tick);
                        let step = super::WALK_SPEED * super::TICK_SECONDS;
                        let desired = vector([x * step, -0.1, z * step]);
                        let movement = self.controller.move_shape(
                            dt,
                            &queries,
                            &self.capsule,
                            &pose,
                            desired,
                            |_| {},
                        );
                        character.feet += movement.translation;

                        let probe = Pose::from_translation(centre(character.feet));
                        let down = vector([0., -1., 0.]);
                        let options = ShapeCastOptions::with_max_time_of_impact(real(0.5));
                        if queries
                            .cast_shape(&probe, down, &self.capsule, options)
                            .is_some()
                        {
                            hits += 1;
                        }

                        let eye = character.feet + vector([0., 1.6, 0.]);
                        let aim = vector(super::aim_direction(index, tick)).normalize();
                        let ray = Ray::new(eye, aim);
                        if queries
                            .cast_ray_and_get_normal(&ray, real(super::HITSCAN_RANGE), true)
                            .is_some()
                        {
                            hits += 1;
                        }
                    }
                    for character in &self.characters {
                        self.world.bodies[character.body]
                            .set_next_kinematic_translation(centre(character.feet));
                    }
                    hits
                }

                fn checksum(&self) -> f64 {
                    self.characters
                        .iter()
                        .map(|character| {
                            f64::from(character.feet.x + character.feet.y + character.feet.z)
                        })
                        .sum()
                }
            }

            fn centre(feet: Vector) -> Vector {
                feet + vector([0., HEIGHT / 2., 0.])
            }

            /// The settings Steelgum's character movement uses.
            fn controller() -> KinematicCharacterController {
                KinematicCharacterController {
                    autostep: Some(CharacterAutostep {
                        max_height: CharacterLength::Absolute(real(0.35)),
                        min_width: CharacterLength::Absolute(real(RADIUS)),
                        include_dynamic_bodies: false,
                    }),
                    max_slope_climb_angle: real(45_f64.to_radians()),
                    min_slope_slide_angle: real(45_f64.to_radians()),
                    snap_to_ground: Some(CharacterLength::Absolute(real(0.2))),
                    ..KinematicCharacterController::default()
                }
            }

            pub fn run() -> Timings {
                let mut bench = Bench::new();
                let mut timings = Timings::default();
                for tick in 0..super::WARM_UP + super::TICKS {
                    let started = Instant::now();
                    let hits = bench.queries(tick);
                    let queried = Instant::now();
                    bench.world.step();
                    let stepped = Instant::now();
                    if tick >= super::WARM_UP {
                        timings.query.push(queried - started);
                        timings.step.push(stepped - queried);
                        timings.hits += hits;
                    }
                }
                timings.checksum = bench.checksum();
                timings
            }
        }
    };
}

scenario!(single, rapier3d, |value: f64| value as f32);
scenario!(double, rapier3d_f64, |value: f64| value);

fn report(label: &str, timings: &Timings) {
    for (part, samples) in [("step", &timings.step), ("queries", &timings.query)] {
        let Summary { mean, median, p95 } = summary(samples);
        println!("{label} {part}: mean {mean:.1} µs, median {median:.1} µs, p95 {p95:.1} µs");
    }
    println!(
        "{label}: {} ticks, {} hits, checksum {:.3}",
        timings.step.len(),
        timings.hits,
        timings.checksum,
    );
}

fn ratio(part: &str, single: &[Duration], double: &[Duration]) {
    let (single, double) = (summary(single), summary(double));
    println!(
        "f64 / f32 {part}: mean {:.2}x, median {:.2}x, p95 {:.2}x",
        double.mean / single.mean,
        double.median / single.median,
        double.p95 / single.p95,
    );
}

#[test]
#[ignore = "benchmark: run in release mode with --ignored --nocapture"]
fn rapier_f32_against_f64() {
    let mut single_timings = Timings::default();
    let mut double_timings = Timings::default();
    for _ in 0..ROUNDS {
        single_timings.extend(single::run());
        double_timings.extend(double::run());
    }
    report("rapier3d (f32)", &single_timings);
    report("rapier3d-f64", &double_timings);
    ratio("step", &single_timings.step, &double_timings.step);
    ratio("queries", &single_timings.query, &double_timings.query);
    assert_eq!(single_timings.step.len(), ROUNDS * TICKS);
    assert_eq!(double_timings.step.len(), ROUNDS * TICKS);
    assert!(single_timings.checksum.is_finite() && double_timings.checksum.is_finite());
}
