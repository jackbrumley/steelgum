//! The shoulder camera's fallback spots against walls, corners and
//! ceilings, with the spots of the kind's example profile.

use std::cell::Cell;
use std::path::Path;

use glam::{Mat3, Quat, Vec3};

use super::shoulder::{ShoulderPlace, ShoulderState, shoulder};
use super::*;
use crate::kinds::{self, KindContext};

const FRAME: f32 = 1. / 60.;
const EYE: Vec3 = Vec3::new(0., 1.6, 0.);
const SUBJECT: SubjectPose = SubjectPose {
    origin: Vec3::ZERO,
    eye: EYE,
    mount_rotation: Quat::IDENTITY,
};

/// The example profile, which carries Groundsector's spots.
fn example() -> CameraProfile {
    let text = include_str!("../../../../schemas/steelgum.camera-profile/example.json");
    kinds::load::<CameraProfile>(
        serde_json::from_str(text).expect("JSON"),
        &KindContext {
            root: Path::new("."),
            document: Path::new("camera.json"),
            named_files: NamedFiles::Skip,
        },
    )
    .expect("the example profile is valid")
}

fn rig() -> Shoulder {
    match &example().rig("shoulder").expect("a shoulder rig").view {
        RigView::Shoulder(rig) => rig.clone(),
        RigView::FirstPerson(_) | RigView::Orbit(_) => panic!("the shoulder rig is a shoulder"),
    }
}

fn spot_id(rig: &Shoulder, place: ShoulderPlace) -> &str {
    match (place, &rig.fallback) {
        (ShoulderPlace::Own, _) => "own",
        (ShoulderPlace::Spot(index), ShoulderFallback::Spots(spots)) => &spots.spots[index].id,
        (ShoulderPlace::Spot(_), ShoulderFallback::PullIn) => panic!("a pull-in rig has no spots"),
    }
}

/// A box from `low` to `high`, axis-aligned.
fn solid(low: [f32; 3], high: [f32; 3]) -> SolidBox {
    let [low, high] = [Vec3::from_array(low), Vec3::from_array(high)];
    SolidBox {
        center: (low + high) / 2.,
        axes: Mat3::IDENTITY,
        half_extents: (high - low) / 2.,
    }
}

/// A wall just right of the eye, along the whole view.
fn right_wall() -> SolidBox {
    solid([0.5, 0., -10.], [1., 4., 10.])
}

/// A wall a metre behind the eye, across the whole view.
fn back_wall() -> SolidBox {
    solid([-10., 0., 1.], [10., 4., 1.5])
}

/// A ceiling 35 cm above the eye.
fn low_ceiling() -> SolidBox {
    solid([-10., 1.95, -10.], [10., 2.45, 10.])
}

/// A probe that counts its casts.
struct Counting<'a> {
    probe: &'a dyn CollisionProbe,
    casts: Cell<usize>,
}

impl CollisionProbe for Counting<'_> {
    fn clear_fraction(&self, from: Vec3, to: Vec3, radius: f32) -> f32 {
        self.casts.set(self.casts.get() + 1);
        self.probe.clear_fraction(from, to, radius)
    }
}

/// One frame looking along -Z at the hip.
fn step(
    rig: &Shoulder,
    previous: Option<ShoulderState>,
    probe: &dyn CollisionProbe,
) -> (Vec3, ShoulderState) {
    let (position, _, state) = shoulder(rig, &SUBJECT, Quat::IDENTITY, 0., previous, probe, FRAME);
    (position, state)
}

/// Where a fresh camera settles among `boxes`, with its state.
fn settled(rig: &Shoulder, boxes: Vec<SolidBox>) -> (Vec3, ShoulderState) {
    let probe = BoxProbe::new(boxes);
    let mut frame = step(rig, None, &probe);
    for _ in 0..240 {
        frame = step(rig, Some(frame.1), &probe);
    }
    frame
}

fn close(a: Vec3, b: Vec3) -> bool {
    a.distance(b) < 1e-3
}

#[test]
fn open_space_keeps_the_own_offset_with_one_cast_besides_the_aim() {
    let rig = rig();
    let probe = Counting {
        probe: &NoCollision,
        casts: Cell::new(0),
    };
    let (position, state) = step(&rig, None, &probe);
    assert_eq!(state.place, ShoulderPlace::Own);
    assert!(
        close(position, EYE + Vec3::new(0.62, 0.2, 2.3)),
        "{position}"
    );
    // One cast for the offset and one for the aim's convergence.
    assert_eq!(probe.casts.get(), 2);
}

#[test]
fn a_wall_on_the_right_moves_the_camera_to_the_left_shoulder() {
    let rig = rig();
    let (position, state) = settled(&rig, vec![right_wall()]);
    assert_eq!(spot_id(&rig, state.place), "left");
    assert!(
        close(position, EYE + Vec3::new(-0.62, 0.2, 2.3)),
        "{position}"
    );
}

#[test]
fn a_blocked_frame_casts_every_spot_once() {
    let rig = rig();
    let walls = BoxProbe::new(vec![right_wall()]);
    let probe = Counting {
        probe: &walls,
        casts: Cell::new(0),
    };
    step(&rig, None, &probe);
    // The own offset, eight spots and the aim.
    assert_eq!(probe.casts.get(), 10);
}

#[test]
fn a_corner_swings_the_camera_out_to_the_open_side() {
    let rig = rig();
    let (position, state) = settled(&rig, vec![right_wall(), back_wall()]);
    assert_eq!(spot_id(&rig, state.place), "swing_left");
    // Clear of both walls by the probe radius, and well away from the eye.
    assert!(position.x <= 0.5 - rig.probe_radius + 1e-4, "{position}");
    assert!(position.z <= 1. - rig.probe_radius + 1e-4, "{position}");
    assert!(position.distance(EYE) > 1.5, "{position}");
}

#[test]
fn a_low_ceiling_keeps_the_camera_under_it_on_its_own_side() {
    let rig = rig();
    let (position, state) = settled(&rig, vec![low_ceiling()]);
    // Every raised spot keeps less room under the ceiling.
    assert_eq!(state.place, ShoulderPlace::Own);
    assert!(position.y <= 1.95 - rig.probe_radius + 1e-4, "{position}");
    assert!(position.x > 0. && position.distance(EYE) > 1., "{position}");
}

#[test]
fn moving_between_spots_eases_without_jumps() {
    let rig = rig();
    let (start, mut state) = settled(&rig, Vec::new());
    let wall = BoxProbe::new(vec![right_wall()]);
    let mut previous = start;
    let mut largest = 0f32;
    for frame in 0..120 {
        let (position, next) = step(&rig, Some(state), &wall);
        // A wall pulls the camera in at once, so it never shows through it.
        assert!(
            position.x <= 0.5 - rig.probe_radius + 1e-4,
            "{frame}: {position}"
        );
        if frame > 0 {
            largest = largest.max(position.distance(previous));
        }
        (previous, state) = (position, next);
    }
    assert_eq!(spot_id(&rig, state.place), "left");
    assert!(largest < 0.15, "a step of {largest} m");
    assert!(
        close(previous, EYE + Vec3::new(-0.62, 0.2, 2.3)),
        "{previous}"
    );
    // Clear again, it swings back to the right without a jump.
    let mut largest = 0f32;
    for _ in 0..240 {
        let (position, next) = step(&rig, Some(state), &NoCollision);
        largest = largest.max(position.distance(previous));
        (previous, state) = (position, next);
    }
    assert_eq!(state.place, ShoulderPlace::Own);
    assert!(largest < 0.15, "a step of {largest} m");
    assert!(close(previous, start), "{previous}");
}

#[test]
fn a_tie_goes_to_the_spot_in_use_and_then_the_earlier_spot() {
    // Straight behind is blocked by a post; two mirrored spots keep the
    // same room either side of it.
    let mut rig = rig();
    rig.offset = [0., 0., 2.];
    rig.aim_offset = rig.offset;
    let ShoulderFallback::Spots(spots) = &mut rig.fallback else {
        panic!("the example has spots");
    };
    spots.spots.truncate(2);
    for (spot, (id, x)) in spots.spots.iter_mut().zip([("west", -1.5), ("east", 1.5)]) {
        spot.id = id.into();
        spot.offset = [x, 0., 1.];
        spot.aim_offset = spot.offset;
    }
    let post = BoxProbe::new(vec![solid([-0.1, 0., 0.5], [0.1, 4., 1.])]);
    let (_, fresh) = step(&rig, None, &post);
    assert_eq!(spot_id(&rig, fresh.place), "west");
    let east = ShoulderState {
        distance: 1.8,
        place: ShoulderPlace::Spot(1),
        offset: Vec3::new(1.5, 0., 1.),
        swing: Vec3::ZERO,
        focus: 300.,
    };
    let (_, kept) = step(&rig, Some(east), &post);
    assert_eq!(spot_id(&rig, kept.place), "east");
}

#[test]
fn the_runtime_names_the_spot_in_use() {
    let mut runtime = CameraRuntime::new(example()).expect("a runtime");
    let mut input = runtime.default_input();
    input.rig = "shoulder".into();
    assert_eq!(runtime.shoulder_spot(), None);
    let wall = BoxProbe::new(vec![right_wall()]);
    runtime
        .solve(&SUBJECT, &input, &wall, FRAME)
        .expect("a rig");
    assert_eq!(runtime.shoulder_spot(), Some("left"));
    runtime
        .solve(&SUBJECT, &input, &NoCollision, FRAME)
        .expect("a rig");
    assert_eq!(runtime.shoulder_spot(), None);
}

#[test]
fn spot_solving_is_deterministic() {
    let rig = rig();
    let probe = BoxProbe::new(vec![right_wall(), back_wall()]);
    let run = || {
        let mut state = None;
        (0..60)
            .map(|frame| {
                let view = view_rotation(frame as f32 * 2., -10.);
                let (position, rotation, next) =
                    shoulder(&rig, &SUBJECT, view, 0.5, state, &probe, FRAME);
                state = Some(next);
                (position, rotation, next)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(run(), run());
}

/// A wall two metres ahead of the eye, across the whole view.
fn wall_ahead() -> BoxProbe {
    BoxProbe::new(vec![solid([-10., 0., -2.5], [10., 4., -2.])])
}

/// One frame with its rotation, looking along -Z at the hip.
fn turn(
    rig: &Shoulder,
    previous: Option<ShoulderState>,
    probe: &dyn CollisionProbe,
) -> (Quat, ShoulderState) {
    let (_, rotation, state) = shoulder(rig, &SUBJECT, Quat::IDENTITY, 0., previous, probe, FRAME);
    (rotation, state)
}

/// Frames until the converge distance is within 5% of `target`, from `state`.
fn frames_to_converge(
    rig: &Shoulder,
    mut state: ShoulderState,
    probe: &dyn CollisionProbe,
    target: f32,
) -> usize {
    (1..=600)
        .find(|_| {
            state = turn(rig, Some(state), probe).1;
            (state.focus / target).ln().abs() < 1.05f32.ln()
        })
        .expect("the distance converges")
}

#[test]
fn near_to_far_and_far_to_near_take_the_same_time() {
    let rig = rig();
    let near = turn(&rig, None, &wall_ahead()).1;
    let far = turn(&rig, None, &NoCollision).1;
    assert!((near.focus - 2.).abs() < 1e-3, "{}", near.focus);
    assert!((far.focus - 300.).abs() < 1e-3, "{}", far.focus);
    let outwards = frames_to_converge(&rig, near, &NoCollision, far.focus);
    let inwards = frames_to_converge(&rig, far, &wall_ahead(), near.focus);
    assert_eq!(outwards, inwards);
    // A ratio of 150 shrinks below 5% after ln(ln 150 / ln 1.05), about
    // 4.6, time constants of 0.0714 s: 20 frames.
    assert!((19..=21).contains(&outwards), "{outwards} frames");
}

#[test]
fn sweeping_the_aim_past_a_near_wall_turns_the_camera_without_a_jump() {
    let largest_turn = |rig: &Shoulder| {
        let mut state = turn(rig, None, &wall_ahead()).1;
        let mut previous = turn(rig, Some(state), &wall_ahead()).0;
        let mut largest = 0f32;
        for _ in 0..60 {
            let (rotation, next) = turn(rig, Some(state), &NoCollision);
            largest = largest.max(rotation.angle_between(previous).to_degrees());
            (previous, state) = (rotation, next);
        }
        largest
    };
    let eased = largest_turn(&rig());
    let mut snapping = rig();
    snapping.converge_seconds = 0.;
    let snapped = largest_turn(&snapping);
    assert!(eased < 4.5, "a turn of {eased}°");
    assert!(snapped > 7.5, "a snap of {snapped}°");
}

#[test]
fn settling_converges_at_once_for_a_capture_shot() {
    let mut runtime = CameraRuntime::new(example()).expect("a runtime");
    let mut input = runtime.default_input();
    input.rig = "shoulder".into();
    for _ in 0..30 {
        runtime
            .solve(&SUBJECT, &input, &wall_ahead(), FRAME)
            .expect("a rig");
    }
    runtime.settle();
    let settled = runtime
        .solve(&SUBJECT, &input, &NoCollision, FRAME)
        .expect("a rig");
    let mut fresh = CameraRuntime::new(example()).expect("a runtime");
    let expected = fresh
        .solve(&SUBJECT, &input, &NoCollision, FRAME)
        .expect("a rig");
    assert_eq!(settled.rotation, expected.rotation);
    assert_eq!(settled.position, expected.position);
}

#[test]
fn converge_easing_is_deterministic() {
    let rig = rig();
    let wall = wall_ahead();
    let run = || {
        let mut state = None;
        (0..60)
            .map(|frame| {
                let probe: &dyn CollisionProbe = if frame % 20 < 10 { &NoCollision } else { &wall };
                let (rotation, next) = turn(&rig, state, probe);
                state = Some(next);
                (rotation, next.focus)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(run(), run());
}

#[test]
fn a_camera_pulled_into_the_body_reports_it() {
    let mut runtime = CameraRuntime::new(example()).expect("a runtime");
    let mut input = runtime.default_input();
    input.rig = "shoulder".into();
    let open = runtime
        .solve(&SUBJECT, &input, &NoCollision, FRAME)
        .expect("a rig");
    assert!(!open.inside_subject);
    // Walls close on every side but the front leave no spot room.
    let boxed_in = BoxProbe::new(vec![
        solid([0.3, 0., -10.], [1., 4., 10.]),
        solid([-1., 0., -10.], [-0.3, 4., 10.]),
        solid([-10., 0., 0.3], [10., 4., 1.]),
        solid([-10., 1.9, -10.], [10., 2.5, 10.]),
    ]);
    let inside = runtime
        .solve(&SUBJECT, &input, &boxed_in, FRAME)
        .expect("a rig");
    assert!(inside.inside_subject, "{inside:?}");
    assert!(inside.position.distance(EYE) < 0.45);
}

/// The solver's cost per frame against 64 boxes, in release builds:
/// `cargo test -p steelgum --release camera::shoulder_tests::measure -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, run by hand in release builds"]
fn measure_the_cost_per_frame() {
    let rig = rig();
    let mut boxes = vec![right_wall(), back_wall()];
    boxes.extend((0..62).map(|index| {
        let x = 20. + (index % 8) as f32 * 3.;
        let z = -20. + (index / 8) as f32 * 3.;
        solid([x, 0., z], [x + 1., 3., z + 1.])
    }));
    let cases = [
        ("open space", BoxProbe::new(boxes[2..].to_vec())),
        ("corner", BoxProbe::new(boxes)),
    ];
    for (name, probe) in &cases {
        let frames = 100_000;
        let mut state = None;
        let started = std::time::Instant::now();
        for frame in 0..frames {
            let view = view_rotation((frame % 360) as f32 * 0.01, -10.);
            let (_, _, next) = shoulder(&rig, &SUBJECT, view, 0., state, probe, FRAME);
            state = Some(std::hint::black_box(next));
        }
        let each = started.elapsed().as_secs_f64() / f64::from(frames) * 1e9;
        println!(
            "{name}: {each:.0} ns per frame with {} boxes",
            probe.boxes().len()
        );
    }
}
