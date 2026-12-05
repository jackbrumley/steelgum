//! Timed stamina drains held by input actions, such as holding a breath.
//!
//! Each drain the profile names is idle, running or spent. Holding its
//! actions starts it when stamina is in reserve. It runs until they are
//! released, its time limit passes or stamina runs dry, and a spent drain
//! waits for the actions to be released before it can run again.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::motor::MotorEvent;
use super::profile::CharacterProfile;
use super::stamina::Stamina;

/// A drain that is not idle. An idle drain has no entry.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum Phase {
    /// Spending stamina, for this many seconds so far.
    Running { seconds: f32 },
    /// Stopped by its time limit or an empty pool while still held.
    Spent,
}

/// Every drain's phase, by drain ID.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Drains {
    phases: BTreeMap<String, Phase>,
}

impl Drains {
    /// Advance every drain one tick of `seconds` with the drains `held`
    /// now. Returns the stamina per second the running drains spend.
    pub(super) fn update(
        &mut self,
        profile: &CharacterProfile,
        held: &BTreeSet<String>,
        stamina: &Stamina,
        seconds: f32,
        events: &mut Vec<MotorEvent>,
    ) -> f32 {
        let reserve = stamina.allows(&profile.stamina, -1.);
        let mut rate = 0.;
        for drain in &profile.drains {
            let id = &drain.id;
            let before = self.phases.get(id).copied();
            let after = match before {
                _ if !held.contains(id) => None,
                None if reserve => Some(Phase::Running { seconds: 0. }),
                None => Some(Phase::Spent),
                // A drain runs the whole ticks that fit in its limit, so
                // rounding in the sum of tick lengths never adds or drops one.
                Some(Phase::Running { seconds: run })
                    if !reserve || run >= drain.max_seconds - seconds / 2. =>
                {
                    Some(Phase::Spent)
                }
                Some(phase) => Some(phase),
            };
            let was_running = matches!(before, Some(Phase::Running { .. }));
            let running = matches!(after, Some(Phase::Running { .. }));
            if running && !was_running {
                events.push(MotorEvent::DrainStarted { drain: id.clone() });
            } else if was_running && !running {
                events.push(MotorEvent::DrainStopped { drain: id.clone() });
            }
            match after {
                Some(Phase::Running { seconds: run }) => {
                    rate += drain.stamina_per_second;
                    self.phases.insert(
                        id.clone(),
                        Phase::Running {
                            seconds: run + seconds,
                        },
                    );
                }
                Some(Phase::Spent) => {
                    self.phases.insert(id.clone(), Phase::Spent);
                }
                None => {
                    self.phases.remove(id);
                }
            }
        }
        self.phases.retain(|id, _| profile.drain(id).is_some());
        rate
    }

    /// Stop every drain, as when the character is suspended.
    pub(super) fn stop(&mut self, events: &mut Vec<MotorEvent>) {
        for (id, phase) in std::mem::take(&mut self.phases) {
            if let Phase::Running { .. } = phase {
                events.push(MotorEvent::DrainStopped { drain: id });
            }
        }
    }

    /// Forget drains an edited profile no longer has.
    pub(super) fn refit(&mut self, profile: &CharacterProfile) {
        self.phases.retain(|id, _| profile.drain(id).is_some());
    }

    /// The running drains, in ID order.
    pub(super) fn running(&self) -> impl Iterator<Item = &str> {
        self.phases
            .iter()
            .filter(|(_, phase)| matches!(phase, Phase::Running { .. }))
            .map(|(id, _)| id.as_str())
    }
}
