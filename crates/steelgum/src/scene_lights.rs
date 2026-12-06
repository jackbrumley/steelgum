//! Lights carried by scene objects.
//!
//! An object with a `light` is a fixture: renderers draw its box glowing in
//! the light's colour and cast the light from its centre. A spot light points
//! along the object's local −Y axis, so an unrotated spot shines straight
//! down and the object's `rotation` aims it. Lights need scene version 6.

use serde::{Deserialize, Serialize};

/// The brightest light an object may give, in lumens.
pub const MAX_INTENSITY: f32 = 10_000_000.;
/// The farthest a light may reach, in metres.
pub const MAX_RANGE: f32 = 1_000.;

/// A point or spot light on a scene object.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Light {
    /// Shines equally in every direction.
    Point {
        /// sRGB colour.
        color: [u8; 3],
        /// Luminous power in lumens.
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        intensity: f32,
        /// Metres beyond which the light has no effect.
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        range: f32,
    },
    /// Shines in a cone along the object's local −Y axis.
    Spot {
        color: [u8; 3],
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        intensity: f32,
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        range: f32,
        /// The full width of the cone in degrees, above 0 and below 180.
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        cone_degrees: f32,
    },
}

impl Light {
    pub fn color(&self) -> [u8; 3] {
        match *self {
            Self::Point { color, .. } | Self::Spot { color, .. } => color,
        }
    }

    pub fn intensity(&self) -> f32 {
        match *self {
            Self::Point { intensity, .. } | Self::Spot { intensity, .. } => intensity,
        }
    }

    pub fn range(&self) -> f32 {
        match *self {
            Self::Point { range, .. } | Self::Spot { range, .. } => range,
        }
    }

    /// Check every value. The error names the field at fault.
    pub fn validate(&self) -> Result<(), String> {
        if !(self.intensity().is_finite() && (0. ..=MAX_INTENSITY).contains(&self.intensity())) {
            return Err(format!(
                "light.intensity must be from 0 to {MAX_INTENSITY} lumens"
            ));
        }
        if !(self.range().is_finite() && self.range() > 0. && self.range() <= MAX_RANGE) {
            return Err(format!(
                "light.range must be above 0 and at most {MAX_RANGE} metres"
            ));
        }
        if let Self::Spot { cone_degrees, .. } = *self
            && !(cone_degrees.is_finite() && cone_degrees > 0. && cone_degrees < 180.)
        {
            return Err("light.cone_degrees must be above 0 and below 180".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authored_lights_round_trip_and_validate() {
        let spot: Light = serde_json::from_str(
            r#"{"kind":"spot","color":[255,240,200],"intensity":800,"range":12,"cone_degrees":50}"#,
        )
        .expect("a spot light parses");
        assert_eq!(spot.validate(), Ok(()));
        let point: Light = serde_json::from_str(
            r#"{"kind":"point","color":[255,255,255],"intensity":400,"range":6}"#,
        )
        .expect("a point light parses");
        assert_eq!(point.validate(), Ok(()));
        assert!(
            serde_json::from_str::<Light>(
                r#"{"kind":"point","color":[255,255,255],"intensity":400,"range":6,"cone_degrees":30}"#
            )
            .is_err(),
            "a point light has no cone"
        );
    }

    #[test]
    fn rejects_out_of_range_values_by_field() {
        let light = |intensity, range, cone_degrees| Light::Spot {
            color: [255; 3],
            intensity,
            range,
            cone_degrees,
        };
        assert!(
            light(-1., 5., 40.)
                .validate()
                .is_err_and(|error| error.contains("intensity"))
        );
        assert!(
            light(100., 0., 40.)
                .validate()
                .is_err_and(|error| error.contains("range"))
        );
        assert!(
            light(100., 5., 180.)
                .validate()
                .is_err_and(|error| error.contains("cone_degrees"))
        );
    }
}
