//! Changing a character's stance: by a toggle action while stepping, or
//! straight away, as a capture shot or a restart puts a body in a stance.
//! Both go through the same fit check, so a stance never changes into a
//! body the world has no room for.

use thiserror::Error;

use super::{CharacterMotor, Intent, Motion, MotorEvent};
use crate::character::profile::CharacterProfile;
use crate::character::world::{Body, CharacterWorld};

/// Why [`CharacterMotor::set_stance`] refused a stance.
#[derive(Clone, Debug, Error, PartialEq)]
pub enum StanceError {
    #[error("stance {stance:?} is not one of the character profile's stances: {known}")]
    Unknown { stance: String, known: String },
    #[error("stance {stance:?} does not fit where the character is")]
    Blocked { stance: String },
    #[error(
        "the character changes stance only on the ground; it is {phase}, so it keeps stance {current:?}"
    )]
    NotGrounded { phase: String, current: String },
}

impl CharacterMotor {
    /// Put a grounded character in `stance` at once, as a capture shot does
    /// after [`Self::place`]. The profile must have the stance and the body
    /// in it must fit where the character is, as for a toggled stance.
    /// Returns [`MotorEvent::StanceChanged`] when the stance changed, and
    /// nothing when the character was already in it.
    pub fn set_stance(
        &mut self,
        profile: &CharacterProfile,
        stance: &str,
        world: &impl CharacterWorld,
    ) -> Result<Option<MotorEvent>, StanceError> {
        if profile.stance(stance).is_none() {
            let known: Vec<&str> = profile
                .stances
                .iter()
                .map(|item| item.id.as_str())
                .collect();
            return Err(StanceError::Unknown {
                stance: stance.to_owned(),
                known: known.join(", "),
            });
        }
        if self.motion != Motion::Grounded {
            return Err(StanceError::NotGrounded {
                phase: format!("{:?}", self.phase()).to_lowercase(),
                current: self.stance.clone(),
            });
        }
        if self.stance == stance {
            return Ok(None);
        }
        if !self.fits(profile, stance, world) {
            return Err(StanceError::Blocked {
                stance: stance.to_owned(),
            });
        }
        self.stance = stance.to_owned();
        Ok(Some(MotorEvent::StanceChanged {
            stance: stance.to_owned(),
        }))
    }

    /// Change stance when the intent toggles one: into it, or back to the
    /// start stance when it is the current one. A stance that does not fit
    /// is refused with [`MotorEvent::StanceBlocked`].
    pub(super) fn toggle_stance(
        &mut self,
        profile: &CharacterProfile,
        intent: &Intent,
        world: &impl CharacterWorld,
        events: &mut Vec<MotorEvent>,
    ) {
        let Some(toggled) = &intent.toggle_stance else {
            return;
        };
        if self.motion != Motion::Grounded {
            return;
        }
        let target = if *toggled == self.stance {
            &profile.start_stance
        } else {
            toggled
        };
        if profile.stance(target).is_none() {
            return;
        }
        if self.fits(profile, target, world) {
            self.stance.clone_from(target);
            events.push(MotorEvent::StanceChanged {
                stance: target.clone(),
            });
        } else {
            events.push(MotorEvent::StanceBlocked {
                stance: target.clone(),
            });
        }
    }

    /// Whether the body in `stance`, a stance of the profile, fits where
    /// the character is.
    fn fits(&self, profile: &CharacterProfile, stance: &str, world: &impl CharacterWorld) -> bool {
        let Some(stance) = profile.stance(stance) else {
            return false;
        };
        world.body_fits(Body {
            shape: stance.shape,
            ..self.body(profile)
        })
    }
}
