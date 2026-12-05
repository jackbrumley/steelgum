//! Locks on speed tiers, each held by a named source.
//!
//! Something other than the player's own input can stop a tier: aiming
//! stops a sprint, a heavy load stops a run. Each lock names its tier and
//! the source holding it, so two sources can lock one tier and releasing
//! one keeps the other's lock. The profile's `controls.tier_locks` lock
//! tiers from input actions; a game or a declared command adds its own.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// The tiers locked now and the sources holding each lock. A tier is
/// locked while at least one source holds it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TierLocks {
    held: BTreeMap<String, BTreeSet<String>>,
}

impl TierLocks {
    /// Lock `tier` on behalf of `source`. Returns whether this source did
    /// not already hold the lock.
    pub fn lock(&mut self, tier: &str, source: &str) -> bool {
        self.held
            .entry(tier.to_owned())
            .or_default()
            .insert(source.to_owned())
    }

    /// Release `source`'s lock on `tier`. Returns whether it held one.
    /// The tier stays locked while another source holds it.
    pub fn unlock(&mut self, tier: &str, source: &str) -> bool {
        let Some(sources) = self.held.get_mut(tier) else {
            return false;
        };
        let released = sources.remove(source);
        if sources.is_empty() {
            self.held.remove(tier);
        }
        released
    }

    pub fn locked(&self, tier: &str) -> bool {
        self.held.contains_key(tier)
    }

    /// Every locked tier, in ID order.
    pub fn tiers(&self) -> impl Iterator<Item = &str> {
        self.held.keys().map(String::as_str)
    }

    /// The sources holding `tier`'s lock, in ID order.
    pub fn sources(&self, tier: &str) -> impl Iterator<Item = &str> {
        self.held
            .get(tier)
            .into_iter()
            .flatten()
            .map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tier_stays_locked_until_every_source_releases_it() {
        let mut locks = TierLocks::default();
        assert!(locks.lock("sprint", "aim"));
        assert!(!locks.lock("sprint", "aim"), "a source holds one lock");
        assert!(locks.lock("sprint", "load"));
        assert_eq!(locks.sources("sprint").collect::<Vec<_>>(), ["aim", "load"]);
        assert!(locks.unlock("sprint", "aim"));
        assert!(locks.locked("sprint"), "the load still holds it");
        assert!(!locks.unlock("sprint", "aim"));
        assert!(locks.unlock("sprint", "load"));
        assert!(!locks.locked("sprint"));
        assert_eq!(locks, TierLocks::default());
    }

    #[test]
    fn locks_on_different_tiers_are_independent() {
        let mut locks = TierLocks::default();
        locks.lock("sprint", "aim");
        locks.lock("run", "aim");
        locks.unlock("run", "aim");
        assert_eq!(locks.tiers().collect::<Vec<_>>(), ["sprint"]);
        assert!(!locks.unlock("walk", "aim"));
    }
}
