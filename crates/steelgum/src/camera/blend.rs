//! A value that eases from one setting to another over a fixed time, such
//! as a field of view moving to the aim setting or a shoulder camera
//! tightening in. Deterministic: the same steps give the same values.

/// Where a blended value is: settled, or on its way to a new setting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Blend {
    /// At `value`, going nowhere.
    Settled { value: f32 },
    /// From `from` to `to` over `seconds`, `elapsed` of which have passed.
    Blending {
        from: f32,
        to: f32,
        seconds: f32,
        elapsed: f32,
    },
}

impl Blend {
    pub fn settled(value: f32) -> Self {
        Self::Settled { value }
    }

    /// The value now. A blend follows a smoothstep, so it starts and ends
    /// without a jolt.
    pub fn value(&self) -> f32 {
        match *self {
            Self::Settled { value } => value,
            Self::Blending {
                from,
                to,
                seconds,
                elapsed,
            } => {
                let share = (elapsed / seconds).clamp(0., 1.);
                let eased = share * share * (3. - 2. * share);
                from + (to - from) * eased
            }
        }
    }

    /// The value the blend is heading for.
    pub fn target(&self) -> f32 {
        match *self {
            Self::Settled { value } => value,
            Self::Blending { to, .. } => to,
        }
    }

    /// Head for `to` from the value now, over `seconds`. A blend of no
    /// time, or towards the target it already has, changes nothing but the
    /// target.
    pub fn head_for(&mut self, to: f32, seconds: f32) {
        if to == self.target() {
            return;
        }
        *self = if seconds > 0. {
            Self::Blending {
                from: self.value(),
                to,
                seconds,
                elapsed: 0.,
            }
        } else {
            Self::settled(to)
        };
    }

    /// Jump to the target at once, as a capture does when a shot starts.
    pub fn finish(&mut self) {
        *self = Self::settled(self.target());
    }

    /// Advance by `seconds` of play and return the new value.
    pub fn advance(&mut self, seconds: f32) -> f32 {
        if let Self::Blending {
            to,
            seconds: length,
            elapsed,
            ..
        } = self
        {
            *elapsed += seconds.max(0.);
            if *elapsed >= *length {
                *self = Self::settled(*to);
            }
        }
        self.value()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blend_eases_from_its_value_to_its_target_and_settles() {
        let mut blend = Blend::settled(60.);
        blend.head_for(30., 0.2);
        assert_eq!(blend.value(), 60.);
        let half = blend.advance(0.1);
        assert!((half - 45.).abs() < 1e-4, "{half}");
        assert_eq!(blend.advance(0.1), 30.);
        assert_eq!(blend, Blend::settled(30.));
    }

    #[test]
    fn heading_back_midway_starts_from_the_value_reached() {
        let mut blend = Blend::settled(0.);
        blend.head_for(1., 1.);
        let reached = blend.advance(0.5);
        blend.head_for(0., 1.);
        assert_eq!(blend.value(), reached);
        assert_eq!(blend.target(), 0.);
    }

    #[test]
    fn no_time_or_finishing_jumps_to_the_target() {
        let mut blend = Blend::settled(1.);
        blend.head_for(2., 0.);
        assert_eq!(blend, Blend::settled(2.));
        blend.head_for(3., 5.);
        blend.finish();
        assert_eq!(blend.value(), 3.);
    }
}
