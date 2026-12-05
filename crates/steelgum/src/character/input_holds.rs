//! Holds on a character's input, each by a named source.
//!
//! A game stops the player steering the character while a camera shows
//! something else or the character is knocked down, yet the body still
//! falls, collides and rides what it stands on. Each hold names its
//! source, such as `overview` or `knockdown`, so two can overlap and
//! releasing one keeps the other.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::motor::Intent;

/// The sources holding a character's input now. Input is held while any
/// source holds it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputHolds {
    sources: BTreeSet<String>,
}

impl InputHolds {
    /// Hold input on behalf of `source`. Returns whether this source did
    /// not already hold it.
    pub fn hold(&mut self, source: &str) -> bool {
        self.sources.insert(source.to_owned())
    }

    /// Release `source`'s hold. Returns whether it held one. Input stays
    /// held while another source holds it.
    pub fn release(&mut self, source: &str) -> bool {
        self.sources.remove(source)
    }

    pub fn held(&self) -> bool {
        !self.sources.is_empty()
    }

    /// The sources holding input, in ID order.
    pub fn sources(&self) -> impl Iterator<Item = &str> {
        self.sources.iter().map(String::as_str)
    }

    /// The intent with the player's input removed while input is held:
    /// no movement, look, jump, stance, tier, free look or action-held
    /// tier locks and drains. What the game itself sets, such as the
    /// platform carry, its own tier locks and drains, is added after.
    pub fn filter(&self, intent: Intent) -> Intent {
        if self.held() {
            Intent {
                look_scale: intent.look_scale,
                ..Intent::default()
            }
        } else {
            intent
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_stays_held_until_every_source_releases_it() {
        let mut holds = InputHolds::default();
        assert!(!holds.held());
        assert!(holds.hold("overview"));
        assert!(!holds.hold("overview"), "a source holds once");
        assert!(holds.hold("knockdown"));
        assert!(holds.release("overview"));
        assert!(holds.held(), "the knockdown still holds input");
        assert_eq!(holds.sources().collect::<Vec<_>>(), ["knockdown"]);
        assert!(!holds.release("overview"));
        assert!(holds.release("knockdown"));
        assert!(!holds.held());
    }

    #[test]
    fn a_held_input_clears_the_players_intent() {
        let intent = Intent {
            movement: [0., 1.],
            look_pixels: [30., 0.],
            look_scale: 0.5,
            jump: true,
            free_look: true,
            tier: Some("sprint".to_owned()),
            ..Intent::default()
        };
        let mut holds = InputHolds::default();
        assert_eq!(holds.filter(intent.clone()), intent);
        holds.hold("overview");
        assert_eq!(
            holds.filter(intent),
            Intent {
                look_scale: 0.5,
                ..Intent::default()
            }
        );
    }
}
