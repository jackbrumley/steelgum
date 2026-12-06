use glam::Vec3;

use super::*;
use crate::animation::figure::{Digit, FigurePoint, Segment, Side};
use crate::animation::locomotion::{Cycle, gait_figure};
use crate::animation::retarget::RigSolver;
use crate::animation::test_rigs::{ENGINE, body, load, locomotion, map_for};

const PROFILE: &str = include_str!("../../../../../schemas/steelgum.hold-profile/example.json");
const FRAMES: &str = include_str!("../../../../../schemas/steelgum.hold-frames/example.json");

fn standing() -> Figure {
    let profile = locomotion();
    let gait = profile.gait("stand").expect("the example stands");
    gait_figure(&profile, gait, &Cycle::default(), false)
}

fn held(item: &str, mode: HoldMode) -> (Figure, Figure, Held, ItemHold) {
    let profile: HoldProfile = load(PROFILE);
    let frames: HoldFrames = load(FRAMES);
    let item = frames.item(item).expect("the example has the item").clone();
    let before = standing();
    let mut figure = before;
    let held = hold(
        &mut figure,
        &HoldRequest {
            profile: &profile,
            style: profile.style("shouldered").expect("the example style"),
            item: &item,
            mode,
            aim_degrees: [0., 0.],
        },
    )
    .expect("the example grasps exist");
    (before, figure, held, item)
}

fn at(held: &Held, point: [f32; 3]) -> Vec3 {
    held.item.transform_point3(Vec3::from_array(point))
}

#[test]
fn the_examples_name_only_grasps_the_profile_has() {
    let profile: HoldProfile = load(PROFILE);
    let frames: HoldFrames = load(FRAMES);
    assert_eq!(check_grasps(&profile, &frames), Vec::new());
}

#[test]
fn a_braced_item_rests_in_the_shoulder_with_the_eye_on_its_sight_line() {
    let (before, figure, held, item) = held("m4a1", HoldMode::Aim);
    let brace = at(&held, item.brace.expect("the rifle has a brace point"));
    let shoulder = figure[FigurePoint::ShoulderRight];
    assert!(
        brace.distance(shoulder) < 0.1,
        "brace {brace}, shoulder {shoulder}"
    );
    // The item points along the aim, straight ahead.
    let forward = held.item.transform_vector3(Vec3::NEG_Z);
    assert!(forward.dot(Vec3::NEG_Z) > 0.999, "{forward}");
    // The eye sits on the line through the sight along the aim.
    let eye = held.eye.expect("aiming sights");
    let sight = at(&held, item.sight);
    let off_line = (eye - sight).reject_from_normalized(forward).length();
    assert!(off_line < 1e-4, "{off_line}");
    // The shoulders shrug up into it, and the limbs keep their lengths.
    for side in Side::BOTH {
        let shoulder = side.arm()[0];
        assert!(figure[shoulder].y > before[shoulder].y);
        for segment in [Segment::upper_arm(side), Segment::forearm(side)] {
            assert!((figure.length(segment) - before.length(segment)).abs() < 1e-3);
        }
    }
}

#[test]
fn an_unbraced_item_is_held_out_in_front_of_the_eye() {
    let (_, figure, held, item) = held("usp", HoldMode::Aim);
    let grip = at(&held, item.primary.at);
    let eye = held.eye.expect("aiming sights");
    assert!(grip.z < figure[FigurePoint::Chest].z - 0.3, "{grip}");
    assert!((grip.y - eye.y).abs() < 0.15, "grip {grip}, eye {eye}");
}

#[test]
fn at_the_ready_the_aim_drops_and_the_eye_is_free() {
    let (_, _, held, _) = held("m4a1", HoldMode::Ready);
    let forward = held.item.transform_vector3(Vec3::NEG_Z);
    assert!(forward.y < -0.4, "{forward}");
    assert_eq!(held.eye, None);
}

#[test]
fn hands_take_the_items_frames_and_the_index_finger_finds_the_trigger() {
    let profile = locomotion();
    let skeleton = body(&ENGINE, &standing(), 1.);
    let solver = RigSolver::new(&map_for(&ENGINE), &skeleton).expect("the map fits");
    let (_, figure, held, item) = held("m4a1", HoldMode::Aim);
    let world = solver.world(&figure, &profile.feet, &held.detail);
    let joint = |name: &str| skeleton.require(name).expect("the joint exists");
    // The right hand turns to the grip's frame: its fingers point along it.
    let wanted = held
        .item
        .transform_vector3(Vec3::from_array(item.primary.fingers));
    let hand = joint("hand_r");
    let middle = world[joint("middle_01_r")].w_axis.truncate() - world[hand].w_axis.truncate();
    // A straight hand's middle knuckle lies along its fingers.
    let curled = middle.normalize().dot(wanted.normalize());
    assert!(curled > 0.95, "{curled}");
    // The index finger's tip comes to the trigger.
    let trigger = held.detail.hands[Side::Right.index()]
        .contacts
        .iter()
        .find(|contact| contact.digit == Digit::Index)
        .expect("the rifle names its trigger")
        .at;
    let tip = world[joint("index_03_r")].w_axis.truncate();
    let free = solver.world(
        &figure,
        &profile.feet,
        &Detail {
            hands: held.detail.hands.clone().map(|mut hand| {
                hand.contacts.clear();
                hand
            }),
            ..held.detail.clone()
        },
    );
    let free_tip = free[joint("index_03_r")].w_axis.truncate();
    assert!(tip.distance(trigger) < 0.03, "{}", tip.distance(trigger));
    assert!(tip.distance(trigger) < free_tip.distance(trigger));
}

/// The body's balance point: each segment's share of the body's mass at
/// its middle, after Winter's anthropometric table (Biomechanics and
/// Motor Control of Human Movement, 4th edition, table 4.1). Hands and
/// feet sit at the wrists and ankles. A held item's own mass is left out.
fn balance_point(figure: &Figure) -> Vec3 {
    use FigurePoint as P;
    let middle = |from: P, to: P| (figure[from] + figure[to]) / 2.;
    let mut parts = vec![
        (0.142, middle(P::Pelvis, P::LowerSpine)),
        (0.139, middle(P::LowerSpine, P::Chest)),
        (0.216, middle(P::Chest, P::Neck)),
        (0.081, middle(P::Neck, P::Head)),
    ];
    for side in Side::BOTH {
        let [shoulder, elbow, wrist] = side.arm();
        let [hip, knee, ankle] = side.leg();
        parts.extend([
            (0.028, middle(shoulder, elbow)),
            (0.016, middle(elbow, wrist)),
            (0.006, figure[wrist]),
            (0.1, middle(hip, knee)),
            (0.0465, middle(knee, ankle)),
            (0.0145, figure[ankle]),
        ]);
    }
    let total: f32 = parts.iter().map(|(share, _)| share).sum();
    assert!((total - 1.).abs() < 1e-3, "{total}");
    parts.iter().map(|(share, at)| *at * *share).sum()
}

/// The ball of the test body's foot lies this far ahead of its ankle, and
/// its heel this far behind, in metres.
const FOOT: [f32; 2] = [0.12, 0.05];

#[test]
fn a_held_item_leaves_the_balance_point_over_the_feet() {
    let profile: HoldProfile = load(PROFILE);
    let frames: HoldFrames = load(FRAMES);
    let locomotion = locomotion();
    let style = profile.style("shouldered").expect("the example style");
    for stance in ["stand", "crouch"] {
        let gait = locomotion.gait(stance).expect("the example has the stance");
        for item in &frames.items {
            for mode in [HoldMode::Aim, HoldMode::Ready] {
                let mut figure = gait_figure(&locomotion, gait, &Cycle::default(), false);
                let request = HoldRequest {
                    profile: &profile,
                    style,
                    item,
                    mode,
                    aim_degrees: [0., 0.],
                };
                hold(&mut figure, &request).expect("the example grasps exist");
                let case = format!("{stance}, {}, {mode:?}", item.id);
                let balance = balance_point(&figure);
                let ankles = [FigurePoint::AnkleLeft, FigurePoint::AnkleRight].map(|at| figure[at]);
                let [ahead, behind] = FOOT;
                let front = ankles[0].z.min(ankles[1].z) - ahead;
                let back = ankles[0].z.max(ankles[1].z) + behind;
                let [left, right] = [ankles[0].x.min(ankles[1].x), ankles[0].x.max(ankles[1].x)];
                assert!(
                    (front..=back).contains(&balance.z) && (left..=right).contains(&balance.x),
                    "{case}: balance {balance} outside the feet {ankles:?}"
                );
            }
        }
    }
}

#[test]
fn standing_at_the_aim_the_torso_leans_forward() {
    let profile: HoldProfile = load(PROFILE);
    let frames: HoldFrames = load(FRAMES);
    let locomotion = locomotion();
    let gait = locomotion.gait("stand").expect("the example stands");
    let style = profile.style("shouldered").expect("the example style");
    for item in &frames.items {
        let mut figure = gait_figure(&locomotion, gait, &Cycle::default(), false);
        let request = HoldRequest {
            profile: &profile,
            style,
            item,
            mode: HoldMode::Aim,
            aim_degrees: [0., 0.],
        };
        hold(&mut figure, &request).expect("the example grasps exist");
        // Pelvis to neck, ahead of upright in degrees: a shooter leans a
        // little into the item and never back from it.
        let torso = figure[FigurePoint::Neck] - figure[FigurePoint::Pelvis];
        let lean = (-torso.z).atan2(torso.y).to_degrees();
        assert!((3. ..=20.).contains(&lean), "{}: {lean}", item.id);
    }
}

/// The index finger on the trigger bends each knuckle within the reach's
/// limits and swings its base sideways no further than the spread.
#[test]
fn the_trigger_finger_stays_within_its_knuckles_limits() {
    let profile = locomotion();
    let hold_profile: HoldProfile = load(PROFILE);
    let skeleton = body(&ENGINE, &standing(), 1.);
    let solver = RigSolver::new(&map_for(&ENGINE), &skeleton).expect("the map fits");
    let rest = skeleton.world(&skeleton.rest_pose());
    for item in ["m4a1", "usp"] {
        let (_, figure, held, _) = held(item, HoldMode::Aim);
        let world = solver.world(&figure, &profile.feet, &held.detail);
        let joint = |name: &str| skeleton.require(name).expect("the joint exists");
        let position = |matrix: glam::Mat4| matrix.w_axis.truncate();
        let hand = joint("hand_r");
        // The right hand's rest axes, as the rig map's hand driver reads them.
        let fingers = position(rest[joint("middle_01_r")]) - position(rest[hand]);
        let across = position(rest[joint("index_01_r")]) - position(rest[joint("pinky_01_r")]);
        let basis = hand_basis(fingers, across.cross(fingers));
        let bend_axis = basis.z_axis;
        let chain = [
            hand,
            joint("index_01_r"),
            joint("index_02_r"),
            joint("index_03_r"),
        ];
        let turn = |at: usize| glam::Quat::from_mat4(&(world[at] * rest[at].inverse())).normalize();
        let [least, most] = hold_profile.reach.bend_degrees;
        for at in 1..chain.len() {
            let knuckle = chain[at];
            // The segment beyond this knuckle, at rest, and turned by this
            // knuckle alone: the parent's turn undone.
            let next = chain.get(at + 1).copied();
            let rest_segment = match next {
                Some(next) => position(rest[next]) - position(rest[knuckle]),
                None => position(rest[knuckle]) - position(rest[chain[at - 1]]),
            }
            .normalize();
            let local = turn(chain[at - 1]).inverse() * turn(knuckle);
            let segment = local * rest_segment;
            let bend = rest_segment
                .reject_from_normalized(bend_axis)
                .cross(segment.reject_from_normalized(bend_axis))
                .dot(bend_axis)
                .atan2(
                    rest_segment
                        .reject_from_normalized(bend_axis)
                        .dot(segment.reject_from_normalized(bend_axis)),
                )
                .to_degrees();
            assert!(
                (least - 1. ..=most + 1.).contains(&bend),
                "{item}: knuckle {at} bends {bend} degrees"
            );
            if at == 1 {
                let spread = segment.dot(bend_axis).asin().to_degrees()
                    - rest_segment.dot(bend_axis).asin().to_degrees();
                assert!(
                    spread.abs() <= hold_profile.reach.spread_degrees + 1.,
                    "{item}: the base swings {spread} degrees"
                );
            }
        }
    }
}
