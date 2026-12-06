//! Renderer-independent clock and lighting interpolation.
use serde::{Deserialize, Serialize};

use crate::environment::{Lighting, SkyColors, SunLight};

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DayCycle {
    pub start_hour: f32,
    pub day_seconds: f32,
    pub keyframes: Vec<LightingKeyframe>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LightingKeyframe {
    pub hour: f32,
    pub azimuth_degrees: f32,
    pub elevation_degrees: f32,
    pub background: [u8; 3],
    pub sun_color: [u8; 3],
    pub ambient_brightness: f32,
    pub sun_illuminance: f32,
}

impl DayCycle {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !(0. ..24.).contains(&self.start_hour) || !(1. ..=86_400.).contains(&self.day_seconds) {
            return Err(
                "day cycle requires a start hour in [0, 24) and a day length from 1 to 86400 seconds",
            );
        }
        if !(2..=48).contains(&self.keyframes.len())
            || self
                .keyframes
                .windows(2)
                .any(|pair| pair[0].hour >= pair[1].hour)
            || self.keyframes.iter().any(|key| {
                !(0. ..24.).contains(&key.hour)
                    || !(0. ..360.).contains(&key.azimuth_degrees)
                    || !(-89. ..=89.).contains(&key.elevation_degrees)
                    || ![key.ambient_brightness, key.sun_illuminance]
                        .into_iter()
                        .all(|value| (0. ..=200_000.).contains(&value))
            })
        {
            return Err(
                "day cycle needs 2–48 lighting keyframes in ascending hour order with valid angles and light levels",
            );
        }
        Ok(())
    }

    pub fn hour_after(&self, elapsed_seconds: f64) -> f32 {
        ((f64::from(self.start_hour) + elapsed_seconds * 24. / f64::from(self.day_seconds))
            .rem_euclid(24.)) as f32
    }

    /// The keyframes' sky, sun and ambient brightness at `hour`, over the
    /// rest of `base`, such as its fog and ambient colour.
    pub fn apply(&self, hour: f32, base: Lighting) -> Lighting {
        let Some(first) = self.keyframes.first() else {
            return base;
        };
        let hour = hour.rem_euclid(24.);
        let next = self.keyframes.partition_point(|key| key.hour <= hour);
        let (before, after, from, to) = match next {
            0 => {
                let last = self.keyframes.last().unwrap_or(first);
                (last, first, last.hour - 24., first.hour)
            }
            index if index == self.keyframes.len() => {
                let last = &self.keyframes[index - 1];
                (last, first, last.hour, first.hour + 24.)
            }
            index => {
                let before = &self.keyframes[index - 1];
                let after = &self.keyframes[index];
                (before, after, before.hour, after.hour)
            }
        };
        let fraction = (hour - from) / (to - from);
        let mix = |a: f32, b: f32| a + (b - a) * fraction;
        let rgb = |a: [u8; 3], b: [u8; 3]| {
            std::array::from_fn(|axis| mix(f32::from(a[axis]), f32::from(b[axis])).round() as u8)
        };
        let azimuth_delta =
            (after.azimuth_degrees - before.azimuth_degrees + 180.).rem_euclid(360.) - 180.;
        let (sin_az, cos_az) = (before.azimuth_degrees + azimuth_delta * fraction)
            .to_radians()
            .sin_cos();
        let (sin_el, cos_el) = mix(before.elevation_degrees, after.elevation_degrees)
            .to_radians()
            .sin_cos();
        let background = rgb(before.background, after.background);
        Lighting {
            sky: SkyColors {
                zenith: background,
                horizon: background,
            },
            ambient_brightness: mix(before.ambient_brightness, after.ambient_brightness),
            sun: SunLight {
                from: [sin_az * cos_el, sin_el, cos_az * cos_el],
                color: rgb(before.sun_color, after.sun_color),
                illuminance: mix(before.sun_illuminance, after.sun_illuminance),
                shadows: base.sun.shadows,
            },
            ..base
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midnight_wraps_clock_and_interpolates_lighting() {
        let key = |hour, light| LightingKeyframe {
            hour,
            azimuth_degrees: 0.,
            elevation_degrees: 40.,
            background: [0; 3],
            sun_color: [255; 3],
            ambient_brightness: light,
            sun_illuminance: light,
        };
        let cycle = DayCycle {
            start_hour: 23.,
            day_seconds: 24.,
            keyframes: vec![key(2., 30.), key(22., 10.)],
        };
        let base = crate::environment::DEFAULT_LIGHTING;
        assert_eq!(cycle.validate(), Ok(()));
        assert_eq!(cycle.hour_after(2.), 1.);
        assert_eq!(cycle.apply(0., base).ambient_brightness, 20.);
        assert_eq!(cycle.apply(22., base).sun.illuminance, 10.);
    }
}
