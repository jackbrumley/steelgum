//! A scene's environment: sun, ambient light, sky and fog, and the lighting
//! every renderer draws a scene with.
//!
//! A scene declares an optional `environment` block (scene version 6). The
//! sun either follows a time of day at a latitude and date, or shines from a
//! fixed direction. [`resolve`] is the one place that decides the lighting a
//! scene is drawn with: the scene's own environment, else the project's
//! `rendering.environment`, else [`DEFAULT_LIGHTING`], with a day cycle from
//! `rendering.scenes` applied over it. The game runner, the editor viewport
//! and isolated renders all draw [`Lighting`], so the editor shows what the
//! game shows.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::rendering::{ProjectRendering, RenderEnvironment};

mod sun;
pub use sun::{SolarTime, sun_direction};

/// The most light any authored source may give, in its own unit.
const MAX_LIGHT: f32 = 200_000.;
/// The farthest fog distance, in metres.
const MAX_FOG_DISTANCE: f32 = 100_000.;
/// A sun lower than this, in degrees, fades out to nothing at the horizon.
const DAYLIGHT_FADE_DEGREES: f32 = 10.;

/// The lighting of a scene with no environment in a project with no
/// `rendering` section: a neutral studio light from above and behind.
pub const DEFAULT_LIGHTING: Lighting = Lighting {
    sky: SkyColors {
        zenith: [14, 22, 30],
        horizon: [14, 22, 30],
    },
    ambient_color: [255; 3],
    ambient_brightness: 120.,
    sun: SunLight {
        // (-4, 9, 5), normalised.
        from: [-0.36, 0.81, 0.45],
        color: [255; 3],
        illuminance: 9_000.,
        shadows: true,
    },
    fog: None,
};

/// The authored `environment` block of a scene.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Environment {
    pub sun: Sun,
    pub ambient: Ambient,
    pub sky: Sky,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fog: Option<Fog>,
}

/// The scene's one directional light.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sun {
    pub position: SunPosition,
    /// sRGB colour of the sunlight.
    pub color: [u8; 3],
    /// Illuminance in lux with the sun high in the sky.
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub illuminance: f32,
    pub shadows: bool,
}

/// Where the sun is.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SunPosition {
    /// The sun at a local solar time, latitude and date. Below the horizon
    /// it gives no light.
    TimeOfDay {
        /// Local solar time in hours, 0 to below 24.
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        hour: f32,
        /// Degrees north of the equator, −90 to 90.
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        latitude_degrees: f32,
        /// 1 to 366.
        day_of_year: u16,
        /// The compass direction of the scene's −Z axis, clockwise from north.
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        north_degrees: f32,
        /// When set, the clock runs and a whole day passes in this many seconds.
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            serialize_with = "crate::json_text::stored_f32::optional"
        )]
        day_length_seconds: Option<f32>,
    },
    /// A sun that shines from a fixed direction, whatever the time.
    Direction {
        /// The direction from the scene toward the sun; any length.
        #[serde(serialize_with = "crate::json_text::stored_f32::array")]
        from: [f32; 3],
    },
}

/// Light that reaches every surface equally.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ambient {
    pub color: [u8; 3],
    /// Brightness in candela per square metre.
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub brightness: f32,
}

/// What the camera sees where no object is.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Sky {
    Color {
        color: [u8; 3],
    },
    /// Blends from the horizon colour to the zenith colour overhead. Below
    /// the horizon the sky keeps the horizon colour.
    Gradient {
        zenith: [u8; 3],
        horizon: [u8; 3],
    },
}

/// Distance fog: objects blend linearly into the fog colour from `start`
/// metres to fully hidden at `end` metres.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Fog {
    pub color: [u8; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub start: f32,
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub end: f32,
}

/// The lighting a renderer draws a scene with, after the time of day.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Lighting {
    pub sky: SkyColors,
    pub ambient_color: [u8; 3],
    pub ambient_brightness: f32,
    pub sun: SunLight,
    pub fog: Option<Fog>,
}

/// The sky's sRGB colours. A flat sky has the same colour at both.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct SkyColors {
    pub zenith: [u8; 3],
    pub horizon: [u8; 3],
}

impl SkyColors {
    pub fn flat(&self) -> bool {
        self.zenith == self.horizon
    }
}

/// The sun as a renderer draws it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct SunLight {
    /// Unit direction from the scene toward the sun.
    pub from: [f32; 3],
    pub color: [u8; 3],
    /// Lux, already faded for a low sun.
    pub illuminance: f32,
    pub shadows: bool,
}

/// The time an environment is drawn at.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Clock {
    /// A fixed hour, such as the runner's `--time-of-day` or an editor preview.
    pub hour: Option<f32>,
    /// Seconds of play since the scene was entered, for running clocks.
    pub elapsed_seconds: f64,
}

impl Clock {
    /// The scene's authored start, with no time passed.
    pub const START: Self = Self {
        hour: None,
        elapsed_seconds: 0.,
    };
}

impl Environment {
    /// Check every value. The error names the field at fault.
    pub fn validate(&self) -> Result<(), String> {
        self.sun.validate()?;
        if !in_range(self.ambient.brightness, 0., MAX_LIGHT) {
            return Err(format!(
                "environment.ambient.brightness must be from 0 to {MAX_LIGHT}"
            ));
        }
        if let Some(fog) = self.fog
            && !(fog.start.is_finite()
                && fog.end.is_finite()
                && 0. <= fog.start
                && fog.start < fog.end
                && fog.end <= MAX_FOG_DISTANCE)
        {
            return Err(format!(
                "environment.fog needs 0 <= start < end <= {MAX_FOG_DISTANCE} metres"
            ));
        }
        Ok(())
    }

    /// Whether the sun follows the time of day, so a clock hour moves it.
    pub fn follows_time_of_day(&self) -> bool {
        matches!(self.sun.position, SunPosition::TimeOfDay { .. })
    }

    /// The lighting at a clock time.
    pub fn lighting(&self, clock: Clock) -> Lighting {
        let (from, daylight) = match self.sun.position {
            SunPosition::Direction { from } => (normalized(from), 1.),
            SunPosition::TimeOfDay {
                hour,
                latitude_degrees,
                day_of_year,
                north_degrees,
                day_length_seconds,
            } => {
                let hour = clock.hour.unwrap_or_else(|| match day_length_seconds {
                    Some(length) => (f64::from(hour)
                        + clock.elapsed_seconds * 24. / f64::from(length))
                    .rem_euclid(24.) as f32,
                    None => hour,
                });
                let from = sun_direction(SolarTime {
                    hour,
                    latitude_degrees,
                    day_of_year,
                    north_degrees,
                });
                let fade = DAYLIGHT_FADE_DEGREES.to_radians().sin();
                (from, (from[1] / fade).clamp(0., 1.))
            }
        };
        Lighting {
            sky: match self.sky {
                Sky::Color { color } => SkyColors {
                    zenith: color,
                    horizon: color,
                },
                Sky::Gradient { zenith, horizon } => SkyColors { zenith, horizon },
            },
            ambient_color: self.ambient.color,
            ambient_brightness: self.ambient.brightness,
            sun: SunLight {
                from,
                color: self.sun.color,
                illuminance: self.sun.illuminance * daylight,
                shadows: self.sun.shadows && daylight > 0.,
            },
            fog: self.fog,
        }
    }
}

impl Sun {
    fn validate(&self) -> Result<(), String> {
        if !in_range(self.illuminance, 0., MAX_LIGHT) {
            return Err(format!(
                "environment.sun.illuminance must be from 0 to {MAX_LIGHT} lux"
            ));
        }
        match self.position {
            SunPosition::Direction { from } => {
                if !from.iter().all(|axis| axis.is_finite())
                    || from.iter().all(|axis| axis.abs() <= 0.0001)
                {
                    return Err(
                        "environment.sun.position.from must be a finite, non-zero direction".into(),
                    );
                }
            }
            SunPosition::TimeOfDay {
                hour,
                latitude_degrees,
                day_of_year,
                north_degrees,
                day_length_seconds,
            } => {
                let problem = if !(hour.is_finite() && (0. ..24.).contains(&hour)) {
                    Some("hour must be from 0 to below 24")
                } else if !in_range(latitude_degrees, -90., 90.) {
                    Some("latitude_degrees must be from -90 to 90")
                } else if !(1..=366).contains(&day_of_year) {
                    Some("day_of_year must be from 1 to 366")
                } else if !in_range(north_degrees, -360., 360.) {
                    Some("north_degrees must be from -360 to 360")
                } else if day_length_seconds.is_some_and(|seconds| !in_range(seconds, 1., 86_400.))
                {
                    Some("day_length_seconds must be from 1 to 86400")
                } else {
                    None
                };
                if let Some(problem) = problem {
                    return Err(format!("environment.sun.position.{problem}"));
                }
            }
        }
        Ok(())
    }
}

impl From<RenderEnvironment> for Lighting {
    /// A project's `rendering.environment`: a flat sky and white ambient light.
    fn from(environment: RenderEnvironment) -> Self {
        Self {
            sky: SkyColors {
                zenith: environment.background,
                horizon: environment.background,
            },
            ambient_color: [255; 3],
            ambient_brightness: environment.ambient_brightness,
            sun: SunLight {
                from: normalized(environment.sun_from),
                color: environment.sun_color,
                illuminance: environment.sun_illuminance,
                shadows: environment.sun_shadows,
            },
            fog: None,
        }
    }
}

/// The lighting a scene is drawn with. See the module documentation for
/// the order of sources. `scene_path` is project-relative and picks the
/// scene's day cycle from `rendering.scenes`.
pub fn resolve(
    environment: Option<&Environment>,
    rendering: Option<&ProjectRendering>,
    scene_path: Option<&Path>,
    clock: Clock,
) -> Lighting {
    let base = match (environment, rendering) {
        (Some(environment), _) => environment.lighting(clock),
        (None, Some(rendering)) => Lighting::from(rendering.environment),
        (None, None) => DEFAULT_LIGHTING,
    };
    let cycle = rendering
        .zip(scene_path)
        .and_then(|(rendering, path)| rendering.scene(path)?.day_cycle.as_ref());
    match cycle {
        Some(cycle) => {
            let hour = clock
                .hour
                .unwrap_or_else(|| cycle.hour_after(clock.elapsed_seconds));
            cycle.apply(hour, base)
        }
        None => base,
    }
}

/// Whether a clock hour changes this scene's lighting: its sun follows the
/// time of day, or the project gives it a day cycle.
pub fn follows_clock(
    environment: Option<&Environment>,
    rendering: Option<&ProjectRendering>,
    scene_path: Option<&Path>,
) -> bool {
    environment.is_some_and(Environment::follows_time_of_day)
        || rendering
            .zip(scene_path)
            .and_then(|(rendering, path)| rendering.scene(path)?.day_cycle.as_ref())
            .is_some()
}

/// Check a fixed clock hour, as given on a command line.
pub fn parse_hour(text: &str) -> Result<f32, String> {
    text.trim()
        .parse::<f32>()
        .ok()
        .filter(|hour| hour.is_finite() && (0. ..24.).contains(hour))
        .ok_or_else(|| format!("the time of day must be an hour from 0 to below 24, not {text:?}"))
}

fn in_range(value: f32, low: f32, high: f32) -> bool {
    value.is_finite() && (low..=high).contains(&value)
}

fn normalized(direction: [f32; 3]) -> [f32; 3] {
    let length = direction
        .iter()
        .map(|value| value * value)
        .sum::<f32>()
        .sqrt();
    if length <= f32::EPSILON {
        // Validation rejects zero directions, so only unchecked data lands
        // here; it lights from straight above rather than producing NaN.
        return [0., 1., 0.];
    }
    direction.map(|value| value / length)
}

#[cfg(test)]
mod tests;
