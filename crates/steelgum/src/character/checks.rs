//! The rules of a character profile that its schema cannot state.

use std::collections::BTreeMap;

use super::profile::{
    CharacterProfile, Climb, FreeLook, Jump, Look, MAX_SPEED, StaminaModel, Stance, TierDirections,
    Vault,
};
use super::world::BodyShape;
use crate::identity::valid_label;
use crate::kinds::Problem;

/// Every problem with a profile, each at the JSON Pointer of its value.
pub(super) fn check(profile: &CharacterProfile) -> Vec<Problem> {
    let mut problems = Problems::default();
    check_ids(profile, &mut problems);
    for (index, stance) in profile.stances.iter().enumerate() {
        check_stance(profile, index, stance, &mut problems);
    }
    check_controls(profile, &mut problems);
    check_tier_rules(profile, &mut problems);
    check_effort(profile, &mut problems);
    check_drains(profile, &mut problems);
    if let Look::Free {
        pitch_degrees,
        free_look,
        ..
    } = &profile.look
    {
        let [low, high] = *pitch_degrees;
        if !(-90. ..=90.).contains(&low) || !(-90. ..=90.).contains(&high) || low > high {
            problems.add(
                "/look/pitch_degrees",
                "needs the lowest and highest pitch from -90 to 90 degrees, lowest first",
            );
        }
        if let FreeLook::Held {
            pitch_degrees: [low, high],
            ..
        } = free_look
            && !(*low <= 0. && 0. <= *high && *low >= -180. && *high <= 180.)
        {
            problems.add(
                "/look/free_look/pitch_degrees",
                "needs the lowest and highest head pitch from -180 to 180 degrees, with 0 between them",
            );
        }
    }
    problems.0
}

#[derive(Default)]
struct Problems(Vec<Problem>);

impl Problems {
    fn add(&mut self, pointer: impl Into<String>, message: impl Into<String>) {
        self.0.push(Problem {
            pointer: pointer.into(),
            message: message.into(),
        });
    }
}

/// Stance and tier IDs are stable IDs, unique, and the start stance and
/// base tier exist.
fn check_ids(profile: &CharacterProfile, problems: &mut Problems) {
    let stances = profile.stances.iter().map(|stance| stance.id.as_str());
    let tiers = profile.tiers.iter().map(|tier| tier.id.as_str());
    for (group, ids) in [
        ("stances", stances.collect::<Vec<_>>()),
        ("tiers", tiers.collect()),
    ] {
        let mut seen = BTreeMap::new();
        for (index, id) in ids.into_iter().enumerate() {
            let pointer = format!("/{group}/{index}/id");
            if !valid_label(id) {
                problems.add(
                    pointer,
                    format!("{id:?} must be a stable ID: lowercase letters, digits, - and _"),
                );
            } else if let Some(first) = seen.insert(id, index) {
                problems.add(pointer, format!("{id:?} repeats {group} entry {first}"));
            }
        }
    }
    if profile.stance(&profile.start_stance).is_none() {
        problems.add(
            "/start_stance",
            format!("{:?} is not one of the stances", profile.start_stance),
        );
    }
    if profile.tier(&profile.base_tier).is_none() {
        problems.add(
            "/base_tier",
            format!("{:?} is not one of the tiers", profile.base_tier),
        );
    }
}

fn check_stance(
    profile: &CharacterProfile,
    index: usize,
    stance: &Stance,
    problems: &mut Problems,
) {
    let at = |field: &str| format!("/stances/{index}{field}");
    match stance.shape {
        BodyShape::Capsule { height, radius } if radius * 2. >= height => {
            problems.add(at("/shape/radius"), "must be less than half the height");
        }
        BodyShape::Box { size } if !size.iter().all(|side| (0.01..=50.).contains(side)) => {
            problems.add(
                at("/shape/size"),
                "each side must be from 0.01 to 50 metres",
            );
        }
        _ => {}
    }
    let height = stance.shape.height();
    if stance.eye_height > height {
        problems.add(
            at("/eye_height"),
            format!("must be within the shape's height of {height} m"),
        );
    }
    if profile.step_height >= height {
        problems.add(
            "/step_height",
            format!(
                "must be lower than stance {:?}'s height of {height} m",
                stance.id
            ),
        );
    }
    if !stance.speeds.contains_key(&profile.base_tier) {
        problems.add(
            at("/speeds"),
            format!("needs a speed for the base tier {:?}", profile.base_tier),
        );
    }
    for (tier, speed) in &stance.speeds {
        let pointer = at(&format!("/speeds/{tier}"));
        if profile.tier(tier).is_none() {
            problems.add(pointer, format!("{tier:?} is not one of the tiers"));
        } else if !(0. ..=MAX_SPEED).contains(speed) {
            problems.add(pointer, format!("must be from 0 to {MAX_SPEED} m/s"));
        }
    }
}

/// Every action is a stable ID, every stance but the start stance has a
/// toggle and every tier but the base tier has a hold.
fn check_controls(profile: &CharacterProfile, problems: &mut Problems) {
    for (pointer, action) in profile.actions() {
        if !valid_label(action) {
            problems.add(pointer, format!("{action:?} is not an input action ID"));
        }
    }
    let controls = &profile.controls;
    for (index, stance) in profile.stances.iter().enumerate() {
        let toggled = controls.stances.contains_key(&stance.id);
        if stance.id == profile.start_stance && toggled {
            problems.add(
                format!("/controls/stances/{}", stance.id),
                "the start stance is where every toggle returns, so it has no action",
            );
        } else if stance.id != profile.start_stance && !toggled {
            problems.add(
                format!("/stances/{index}"),
                format!(
                    "stance {:?} needs an action in /controls/stances",
                    stance.id
                ),
            );
        }
    }
    for (index, tier) in profile.tiers.iter().enumerate() {
        let held = controls.tiers.contains_key(&tier.id);
        if tier.id == profile.base_tier && held {
            problems.add(
                format!("/controls/tiers/{}", tier.id),
                "the base tier needs no action",
            );
        } else if tier.id != profile.base_tier && !held {
            problems.add(
                format!("/tiers/{index}"),
                format!("tier {:?} needs an action in /controls/tiers", tier.id),
            );
        }
    }
    for (group, map) in [("stances", &controls.stances), ("tiers", &controls.tiers)] {
        for id in map.keys() {
            let known = match group {
                "stances" => profile.stance(id).is_some(),
                _ => profile.tier(id).is_some(),
            };
            if !known {
                problems.add(
                    format!("/controls/{group}/{id}"),
                    format!("{id:?} is not one of the {group}"),
                );
            }
        }
    }
}

/// The base tier applies everywhere, since a body falls back to it, so it
/// has no direction limit and nothing locks it.
fn check_tier_rules(profile: &CharacterProfile, problems: &mut Problems) {
    for (index, tier) in profile.tiers.iter().enumerate() {
        if tier.id == profile.base_tier && tier.directions != TierDirections::Any {
            problems.add(
                format!("/tiers/{index}/directions"),
                "the base tier is where a body moves outside every other tier's directions, so it applies in any direction",
            );
        }
    }
    for (tier, actions) in &profile.controls.tier_locks {
        let pointer = format!("/controls/tier_locks/{tier}");
        if profile.tier(tier).is_none() {
            problems.add(pointer, format!("{tier:?} is not one of the tiers"));
        } else if *tier == profile.base_tier {
            problems.add(
                pointer,
                "the base tier is where a locked tier falls back to, so it cannot be locked",
            );
        } else if actions.is_empty() {
            problems.add(pointer, "needs at least one action, or leave the tier out");
        }
        for (index, action) in actions.iter().enumerate() {
            if actions[..index].contains(action) {
                problems.add(
                    format!("/controls/tier_locks/{tier}/{index}"),
                    format!("{action:?} is listed twice"),
                );
            }
        }
    }
}

/// Drains have stable, unique IDs, distinct actions and a pool to spend.
fn check_drains(profile: &CharacterProfile, problems: &mut Problems) {
    let pooled = matches!(profile.stamina, StaminaModel::Pool { .. });
    for (index, drain) in profile.drains.iter().enumerate() {
        let at = format!("/drains/{index}");
        if !valid_label(&drain.id) {
            problems.add(
                format!("{at}/id"),
                format!(
                    "{:?} must be a stable ID: lowercase letters, digits, - and _",
                    drain.id
                ),
            );
        } else if let Some(first) = profile.drains[..index]
            .iter()
            .position(|other| other.id == drain.id)
        {
            problems.add(
                format!("{at}/id"),
                format!("{:?} repeats drains entry {first}", drain.id),
            );
        }
        if !pooled {
            problems.add(at.clone(), "spends stamina, so it needs a stamina pool");
        }
        for (held, action) in drain.actions.iter().enumerate() {
            if drain.actions[..held].contains(action) {
                problems.add(
                    format!("{at}/actions/{held}"),
                    format!("{action:?} is listed twice"),
                );
            }
        }
    }
}

/// Climbs and vaults use the jump action; effort costs need a stamina pool.
fn check_effort(profile: &CharacterProfile, problems: &mut Problems) {
    let jumps = !matches!(profile.jump, Jump::None);
    let climb = match &profile.climb {
        Climb::None => None,
        Climb::Ledge {
            max_height,
            stamina_cost,
            ..
        } => Some((*max_height, *stamina_cost)),
    };
    let vault = match &profile.vault {
        Vault::None => None,
        Vault::Over {
            max_height,
            stamina_cost,
            ..
        } => Some((*max_height, *stamina_cost)),
    };
    for (name, traversal) in [("climb", climb), ("vault", vault)] {
        let Some((max_height, _)) = traversal else {
            continue;
        };
        if !jumps {
            problems.add(
                format!("/{name}"),
                "is started with the jump action, so it needs a jump",
            );
        }
        if max_height <= profile.step_height {
            problems.add(
                format!("/{name}/max_height"),
                "must be above the step height, which is walked up",
            );
        }
    }
    let StaminaModel::None = profile.stamina else {
        if let StaminaModel::Pool { pool, ready_at, .. } = profile.stamina
            && ready_at > pool
        {
            problems.add("/stamina/ready_at", "must not exceed the pool");
        }
        return;
    };
    let mut costs = vec![];
    if let Jump::Impulse { stamina_cost, .. } = profile.jump {
        costs.push(("/jump/stamina_cost".to_owned(), stamina_cost));
    }
    costs.extend(climb.map(|(_, cost)| ("/climb/stamina_cost".to_owned(), cost)));
    costs.extend(vault.map(|(_, cost)| ("/vault/stamina_cost".to_owned(), cost)));
    costs.extend(profile.tiers.iter().enumerate().map(|(index, tier)| {
        (
            format!("/tiers/{index}/stamina_per_second"),
            tier.stamina_per_second,
        )
    }));
    for (pointer, value) in costs {
        if value != 0. {
            problems.add(pointer, "must be 0 without a stamina pool");
        }
    }
}
