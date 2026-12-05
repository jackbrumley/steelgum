//! Explicit joint overrides, laid over a sampled pose: a quick way to try a
//! rotation without writing a clip.

use std::collections::BTreeMap;

use glam::{EulerRot, Quat, Vec3};
use serde::{Deserialize, Serialize};
use steelgum::animation::{Pose, Skeleton};

use crate::{ModelError, Result};
use steelgum_platform::error_chain::ErrorChain;

/// One joint's override in local space, relative to its parent joint.
/// Give a rotation as a quaternion or as Euler angles, not both.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct JointOverride {
    /// Quaternion `[x, y, z, w]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<[f32; 4]>,
    /// Degrees about X, then Y, then Z, each about the axes the previous
    /// rotation left (intrinsic XYZ, glam's `EulerRot::XYZ`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub euler_degrees: Option<[f32; 3]>,
    /// Metres from the parent joint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<[f32; 3]>,
    /// Compose with the sampled pose instead of replacing it: the rotation
    /// applies after the joint's own, and the translation is added.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub relative: bool,
}

impl JointOverride {
    fn rotation(&self, joint: &str) -> Result<Option<Quat>> {
        match (self.rotation, self.euler_degrees) {
            (Some(_), Some(_)) => Err(ModelError::invalid(format!(
                "Joint {joint}: give rotation or euler_degrees, not both"
            ))),
            (Some(quaternion), None) => {
                let quaternion = Quat::from_array(quaternion);
                if !quaternion.is_finite() || quaternion.length() < 1e-6 {
                    return Err(ModelError::invalid(format!(
                        "Joint {joint}: rotation must be a finite, non-zero quaternion [x, y, z, w]"
                    )));
                }
                Ok(Some(quaternion.normalize()))
            }
            (None, Some(degrees)) => {
                if !degrees.iter().all(|value| value.is_finite()) {
                    return Err(ModelError::invalid(format!(
                        "Joint {joint}: euler_degrees must be finite"
                    )));
                }
                let [x, y, z] = degrees.map(f32::to_radians);
                Ok(Some(Quat::from_euler(EulerRot::XYZ, x, y, z)))
            }
            (None, None) => Ok(None),
        }
    }
}

/// Apply overrides by joint name to `pose`.
pub fn apply_overrides(
    skeleton: &Skeleton,
    pose: &mut Pose,
    overrides: &BTreeMap<String, JointOverride>,
) -> Result<()> {
    for (name, change) in overrides {
        let joint = skeleton
            .require(name)
            .map_err(|error| ModelError::invalid(ErrorChain(&error).to_string()))?;
        let rotation = change.rotation(name)?;
        let translation = change.translation.map(Vec3::from_array);
        if translation.is_some_and(|translation| !translation.is_finite()) {
            return Err(ModelError::invalid(format!(
                "Joint {name}: translation must be finite"
            )));
        }
        let local = &mut pose.joints[joint];
        if let Some(rotation) = rotation {
            local.rotation = if change.relative {
                (local.rotation * rotation).normalize()
            } else {
                rotation
            };
        }
        if let Some(translation) = translation {
            local.translation = if change.relative {
                local.translation + translation
            } else {
                translation
            };
        }
    }
    Ok(())
}
