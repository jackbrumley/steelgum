//! A character's stamina: spent by draining tiers, held drains and effort
//! costs, recovered after a delay, and locked out for draining tiers and
//! drains once it runs dry.

use super::profile::StaminaModel;

/// Whether draining tiers may be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Reserve {
    Ready,
    /// The pool ran dry; draining tiers stay locked until it recovers to
    /// the profile's `ready_at`.
    Exhausted,
}

/// What the body did this tick, for stamina.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Effort {
    /// Moving on the ground at a tier with this rate per second.
    Moving { rate: f32 },
    /// Standing still on the ground.
    Idle,
    /// Airborne, climbing or vaulting: neither recovering nor draining.
    Busy,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Stamina {
    amount: f32,
    /// Seconds left before anything recovers.
    wait: f32,
    reserve: Reserve,
}

impl Stamina {
    /// A full pool, or an empty record without one.
    pub(super) fn full(model: &StaminaModel) -> Self {
        Self {
            amount: match model {
                StaminaModel::None => 0.,
                StaminaModel::Pool { pool, .. } => *pool,
            },
            wait: 0.,
            reserve: Reserve::Ready,
        }
    }

    pub(super) fn amount(&self, model: &StaminaModel) -> Option<f32> {
        match model {
            StaminaModel::None => None,
            StaminaModel::Pool { .. } => Some(self.amount),
        }
    }

    pub(super) fn reserve(&self) -> Reserve {
        self.reserve
    }

    /// Whether a tier with this rate can be used now.
    pub(super) fn allows(&self, model: &StaminaModel, rate: f32) -> bool {
        match model {
            StaminaModel::None => true,
            StaminaModel::Pool { .. } => {
                rate >= 0. || (self.reserve == Reserve::Ready && self.amount > 0.)
            }
        }
    }

    /// Pay a one-off cost, such as a jump.
    pub(super) fn spend(&mut self, model: &StaminaModel, cost: f32) {
        if let StaminaModel::Pool {
            recovery_delay_seconds,
            ..
        } = model
            && cost > 0.
        {
            self.drain(cost, *recovery_delay_seconds);
        }
    }

    /// Advance one tick, with held drains spending `drain_rate` per second.
    pub(super) fn tick(
        &mut self,
        model: &StaminaModel,
        effort: Effort,
        drain_rate: f32,
        seconds: f32,
    ) {
        let StaminaModel::Pool {
            pool,
            idle_per_second,
            recovery_delay_seconds,
            ready_at,
        } = *model
        else {
            return;
        };
        let moving = match effort {
            Effort::Moving { rate } if rate < 0. => -rate,
            _ => 0.,
        };
        let spent = moving + drain_rate;
        if spent > 0. {
            self.drain(spent * seconds, recovery_delay_seconds);
            return;
        }
        if self.wait > 0. {
            self.wait = (self.wait - seconds).max(0.);
            return;
        }
        let gain = match effort {
            Effort::Moving { rate } => rate,
            Effort::Idle => idle_per_second,
            Effort::Busy => 0.,
        };
        self.amount = (self.amount + gain * seconds).min(pool);
        if self.reserve == Reserve::Exhausted && self.amount >= ready_at {
            self.reserve = Reserve::Ready;
        }
    }

    /// Keep the record within a reloaded profile's pool.
    pub(super) fn refit(&mut self, model: &StaminaModel) {
        match model {
            StaminaModel::None => *self = Self::full(model),
            StaminaModel::Pool { pool, .. } => self.amount = self.amount.min(*pool),
        }
    }

    fn drain(&mut self, amount: f32, delay: f32) {
        self.amount = (self.amount - amount).max(0.);
        self.wait = delay;
        if self.amount <= 0. {
            self.reserve = Reserve::Exhausted;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const POOL: StaminaModel = StaminaModel::Pool {
        pool: 100.,
        idle_per_second: 20.,
        recovery_delay_seconds: 0.5,
        ready_at: 30.,
    };
    /// A tick that adds up exactly in binary, so the counts below are exact.
    const TICK: f32 = 0.125;

    #[test]
    fn draining_empties_the_pool_and_locks_draining_tiers_until_ready() {
        let mut stamina = Stamina::full(&POOL);
        assert!(stamina.allows(&POOL, -50.));
        // 6.25 a tick empties 100 in 16 ticks.
        for _ in 0..16 {
            stamina.tick(&POOL, Effort::Moving { rate: -50. }, 0., TICK);
        }
        assert_eq!(stamina.amount(&POOL), Some(0.));
        assert_eq!(stamina.reserve(), Reserve::Exhausted);
        assert!(!stamina.allows(&POOL, -50.));
        assert!(stamina.allows(&POOL, 5.), "walking needs no reserve");

        // The half-second delay passes before anything recovers.
        for _ in 0..4 {
            stamina.tick(&POOL, Effort::Idle, 0., TICK);
        }
        assert_eq!(stamina.amount(&POOL), Some(0.));
        // 2.5 a tick idle reaches 30 after 12 ticks.
        for _ in 0..11 {
            stamina.tick(&POOL, Effort::Idle, 0., TICK);
        }
        assert_eq!(stamina.reserve(), Reserve::Exhausted);
        stamina.tick(&POOL, Effort::Idle, 0., TICK);
        assert_eq!(stamina.amount(&POOL), Some(30.));
        assert_eq!(stamina.reserve(), Reserve::Ready);
    }

    #[test]
    fn costs_wait_before_recovery_and_busy_ticks_recover_nothing() {
        let mut stamina = Stamina::full(&POOL);
        stamina.spend(&POOL, 40.);
        assert_eq!(stamina.amount(&POOL), Some(60.));
        stamina.tick(&POOL, Effort::Idle, 0., 0.5);
        assert_eq!(stamina.amount(&POOL), Some(60.));
        stamina.tick(&POOL, Effort::Busy, 0., 1.);
        assert_eq!(stamina.amount(&POOL), Some(60.));
        stamina.tick(&POOL, Effort::Moving { rate: 10. }, 0., 1.);
        assert_eq!(stamina.amount(&POOL), Some(70.));
        stamina.tick(&POOL, Effort::Idle, 0., 10.);
        assert_eq!(stamina.amount(&POOL), Some(100.));
    }

    #[test]
    fn a_held_drain_spends_with_a_tier_and_holds_off_recovery() {
        let mut stamina = Stamina::full(&POOL);
        // A drain of 40 a second alone, then on top of walking.
        stamina.tick(&POOL, Effort::Idle, 40., 0.5);
        assert_eq!(stamina.amount(&POOL), Some(80.));
        stamina.tick(&POOL, Effort::Moving { rate: 10. }, 40., 0.5);
        assert_eq!(stamina.amount(&POOL), Some(60.), "walking recovers nothing");
        // On top of a draining tier both spend.
        stamina.tick(&POOL, Effort::Moving { rate: -40. }, 40., 0.25);
        assert_eq!(stamina.amount(&POOL), Some(40.));
        // The recovery delay starts again when the drain stops.
        stamina.tick(&POOL, Effort::Idle, 0., 0.5);
        assert_eq!(stamina.amount(&POOL), Some(40.));
        stamina.tick(&POOL, Effort::Idle, 0., 0.5);
        assert_eq!(stamina.amount(&POOL), Some(50.));
    }

    #[test]
    fn without_a_pool_there_is_no_amount_and_every_tier_is_allowed() {
        let mut stamina = Stamina::full(&StaminaModel::None);
        stamina.spend(&StaminaModel::None, 10.);
        assert_eq!(stamina.amount(&StaminaModel::None), None);
        assert!(stamina.allows(&StaminaModel::None, -10.));
    }
}
