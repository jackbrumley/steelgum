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
