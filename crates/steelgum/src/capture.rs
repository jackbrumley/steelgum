//! The runner capture interface: what a game's capture mode accepts, and the
//! shot lists Steelgum writes for it.
//!
//! A runner that supports version 2 prints its [`CaptureInterface`] as JSON
//! when started with [`INTERFACE_FLAG`]. Steelgum checks a capture request
//! against it before running the game: the shot fields the game declares, the
//! orbit targets it can frame and the motions it can hold at a fixed phase.
//! See docs/agent-interface.md.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use thiserror::Error;

use crate::identity;
use crate::object_properties::{
    PropertyDefinition, PropertyValue, describe, expected_value, validate_definitions,
};
use steelgum_platform::error_chain::ErrorChain;

mod results;
mod shot_list;

pub use results::{CaptureResults, RESULTS_FILE, RESULTS_VERSION, ScreenshotResult};
pub use shot_list::{InputStep, Shot, ShotList, WARM_UP_FRAMES};

/// The shot list version Steelgum writes for a runner that describes its interface.
pub const SHOT_LIST_VERSION: u32 = 2;
/// The runner prints its capture interface as JSON on stdout and exits.
pub const INTERFACE_FLAG: &str = "--capture-interface";
/// Shots in one request, before strips are expanded.
pub const MAX_SHOTS: usize = 8;
/// Screenshots one capture run may take, counting each strip frame.
pub const MAX_SCREENSHOTS: usize = 32;
/// Frames in one animation strip.
pub const MAX_STRIP_FRAMES: u64 = 12;
/// Frames each strip frame after the first waits when its shot sets no `wait_frames`.
/// The player and camera stay put, so only the pose changes.
const STRIP_WAIT_FRAMES: u64 = 8;

/// Shot fields every runner reads, in version 1 and 2.
const VERSION_1_FIELDS: [&str; 10] = [
    "name",
    "position",
    "yaw_degrees",
    "pitch_degrees",
    "aim",
    "weapon",
    "stance",
    "orbit",
    "wait_frames",
    "input",
];
/// Orbit fields every runner reads, and those version 2 adds.
const ORBIT_FIELDS: [&str; 4] = ["yaw_degrees", "pitch_degrees", "distance", "height"];
const ORBIT_VERSION_2_FIELDS: [&str; 2] = ["focus", "target"];
const POSE_FIELDS: [&str; 3] = ["motion", "phase", "strip"];

/// Shot fields Steelgum defines, which a game cannot declare again.
pub(crate) fn engine_shot_field(id: &str) -> bool {
    VERSION_1_FIELDS.contains(&id) || id == "pose" || id == RIG_FIELD || id == RIG_ORBIT_FIELD
}

/// The shot field that names the camera rig to show the shot through.
const RIG_FIELD: &str = "rig";
/// The shot field that shows an orbit rig from a yaw, pitch and distance.
const RIG_ORBIT_FIELD: &str = "rig_orbit";

/// What a runner's capture mode accepts, as it reports with [`INTERFACE_FLAG`].
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureInterface {
    pub version: u32,
    /// The runner renders captures into an image without opening a window.
    #[serde(default)]
    pub offscreen: bool,
    /// Extra shot fields the game reads, such as a camera `view`.
    #[serde(default)]
    pub shot_fields: Vec<PropertyDefinition>,
    /// Named points an orbit can centre on, such as `feet` or `hands`.
    #[serde(default)]
    pub orbit_targets: Vec<String>,
    /// Motions a shot's `pose` can hold at a fixed phase, such as `walk`.
    #[serde(default)]
    pub motions: Vec<String>,
    /// Camera rigs a shot's `rig` can name. They come from the project's
    /// camera profile, not the game's declaration, so whoever reads the
    /// interface for a project fills them in with
    /// [`crate::camera::rig_names`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rigs: Vec<String>,
}

#[derive(Debug, Error)]
pub enum CaptureError {
    #[error("the runner's capture interface is not valid JSON")]
    Json(#[from] serde_json::Error),
    #[error("the runner's capture interface {0}")]
    Interface(String),
    #[error("shot {shot}: {message}")]
    Shot { shot: String, message: String },
    #[error("{0}")]
    Request(String),
}

impl CaptureInterface {
    /// The interface of a runner that predates [`INTERFACE_FLAG`]: version 1,
    /// in a visible window, with no declared extras.
    pub fn version_1() -> Self {
        Self {
            version: 1,
            offscreen: false,
            shot_fields: Vec::new(),
            orbit_targets: Vec::new(),
            motions: Vec::new(),
            rigs: Vec::new(),
        }
    }

    /// Read and check the JSON a runner printed for [`INTERFACE_FLAG`].
    pub fn parse(text: &str) -> Result<Self, CaptureError> {
        let interface: Self = serde_json::from_str(text.trim())?;
        let invalid = |message: String| Err(CaptureError::Interface(message));
        if interface.version != SHOT_LIST_VERSION {
            return invalid(format!(
                "has version {}; this Steelgum reads version {SHOT_LIST_VERSION}",
                interface.version
            ));
        }
        validate_definitions(&interface.shot_fields)
            .map_err(|error| CaptureError::Interface(ErrorChain(&error).to_string()))?;
        if let Some(field) = interface
            .shot_fields
            .iter()
            .find(|field| engine_shot_field(&field.id))
        {
            return invalid(format!(
                "declares shot field {:?}, which Steelgum already defines",
                field.id
            ));
        }
        for (list, names) in [
            ("orbit_targets", &interface.orbit_targets),
            ("motions", &interface.motions),
            ("rigs", &interface.rigs),
        ] {
            let unique: BTreeSet<_> = names.iter().collect();
            if unique.len() != names.len() || !names.iter().all(|name| identity::valid_label(name))
            {
                return invalid(format!("{list} must be unique stable IDs"));
            }
        }
        Ok(interface)
    }
}

/// The shot list to write for the runner, and the images it will produce.
#[derive(Debug, PartialEq)]
pub struct ShotPlan {
    pub list: Value,
    pub images: Vec<PlannedImage>,
}

/// One image a capture returns.
#[derive(Debug, PartialEq)]
pub enum PlannedImage {
    /// A screenshot the runner saves as `<name>.png`.
    Shot(String),
    /// Screenshots the runner saves as `<frame>.png`, which Steelgum joins
    /// left to right into `<name>.png`.
    Strip { name: String, frames: Vec<String> },
}

/// Check a capture request against the runner's interface and write its shot list.
///
/// A shot with `pose.strip` becomes that many shots through one cycle of
/// the motion, from `pose.phase`, returned as one strip image.
pub fn plan(interface: &CaptureInterface, shots: Vec<Value>) -> Result<ShotPlan, CaptureError> {
    if !(1..=MAX_SHOTS).contains(&shots.len()) {
        return Err(CaptureError::Request(format!(
            "Request between 1 and {MAX_SHOTS} shots"
        )));
    }
    let mut listed = Vec::new();
    let mut images = Vec::new();
    for shot in shots {
        let Value::Object(shot) = shot else {
            return Err(CaptureError::Request("Each shot must be an object".into()));
        };
        let name = shot
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("unnamed")
            .to_owned();
        let fail = |message: String| CaptureError::Shot {
            shot: name.clone(),
            message,
        };
        check_shot(interface, &shot).map_err(fail)?;
        // A version 2 runner reads the shot as a Shot. Read it the same way
        // here, so a missing position is named before the game starts.
        if interface.version >= SHOT_LIST_VERSION {
            let parsed: Shot = serde_json::from_value(Value::Object(shot.clone()))
                .map_err(|error| fail(ErrorChain(&error).to_string()))?;
            parsed.check().map_err(|message| fail(message.into()))?;
        }
        let steps = shot.get("input").and_then(Value::as_array);
        for step in steps.into_iter().flatten() {
            if let Some(step) = step.get("shot").and_then(Value::as_str) {
                images.push(PlannedImage::Shot(step.to_owned()));
            }
        }
        match strip(&shot).map_err(fail)? {
            None => {
                images.push(PlannedImage::Shot(name.clone()));
                listed.push(Value::Object(shot));
            }
            Some((count, start)) => {
                let mut frames = Vec::new();
                for index in 0..count {
                    let frame = format!("{name}-{}", index + 1);
                    let mut copy = shot.clone();
                    copy.insert("name".into(), json!(frame));
                    copy.insert(
                        "pose".into(),
                        json!({
                            "motion": shot["pose"]["motion"],
                            "phase": (start + index as f64 / count as f64).fract(),
                        }),
                    );
                    if index > 0 && !shot.contains_key("wait_frames") {
                        copy.insert("wait_frames".into(), json!(STRIP_WAIT_FRAMES));
                    }
                    listed.push(Value::Object(copy));
                    frames.push(frame);
                }
                images.push(PlannedImage::Strip { name, frames });
            }
        }
    }
    let screenshots = images
        .iter()
        .map(|image| match image {
            PlannedImage::Shot(_) => 1,
            PlannedImage::Strip { frames, .. } => frames.len(),
        })
        .sum::<usize>();
    if screenshots > MAX_SCREENSHOTS {
        return Err(CaptureError::Request(format!(
            "The request takes {screenshots} screenshots; the limit is {MAX_SCREENSHOTS}"
        )));
    }
    let mut names = BTreeSet::new();
    for image in &images {
        let (name, frames) = match image {
            PlannedImage::Shot(name) => (name, &[][..]),
            PlannedImage::Strip { name, frames } => (name, frames.as_slice()),
        };
        for name in std::iter::once(name).chain(frames) {
            if !identity::valid_file_stem(name) {
                return Err(CaptureError::Request(format!(
                    "Screenshot name {name:?} must use lowercase letters, digits and hyphens"
                )));
            }
            if !names.insert(name) {
                return Err(CaptureError::Request(format!(
                    "Screenshot name {name:?} is used twice"
                )));
            }
        }
    }
    let mut list = json!({"version": interface.version, "shots": listed});
    if interface.version >= SHOT_LIST_VERSION {
        list["offscreen"] = json!(interface.offscreen);
    }
    Ok(ShotPlan { list, images })
}

/// Check the fields Steelgum owns and the values of the game's declared fields.
///
/// The runner still checks ranges such as pitch, which it reports by name.
pub(crate) fn check_shot(
    interface: &CaptureInterface,
    shot: &Map<String, Value>,
) -> Result<(), String> {
    let version_2 = interface.version >= SHOT_LIST_VERSION;
    let needs_version_2 = |field: &str| {
        format!(
            "{field} needs runner capture interface version {SHOT_LIST_VERSION}; this runner reads version {}",
            interface.version
        )
    };
    if !version_2 {
        // A version 1 runner checks its own fields.
        if let Some(field) = ["pose", RIG_FIELD, RIG_ORBIT_FIELD]
            .into_iter()
            .find(|field| shot.contains_key(*field))
        {
            return Err(needs_version_2(field));
        }
        if let Some(Value::Object(orbit)) = shot.get("orbit")
            && let Some(field) = ORBIT_VERSION_2_FIELDS
                .iter()
                .find(|field| orbit.contains_key(**field))
        {
            return Err(needs_version_2(&format!("orbit.{field}")));
        }
        return Ok(());
    }
    for (field, value) in shot {
        if engine_shot_field(field) {
            continue;
        }
        let Some(declared) = interface.shot_fields.iter().find(|item| &item.id == field) else {
            let declared: Vec<_> = interface
                .shot_fields
                .iter()
                .map(|f| f.id.as_str())
                .collect();
            return Err(format!(
                "unknown field {field:?}; this game declares {}",
                if declared.is_empty() {
                    "no extra shot fields".to_owned()
                } else {
                    declared.join(", ")
                }
            ));
        };
        let typed: PropertyValue = serde_json::from_value(value.clone())
            .map_err(|_| format!("{field} must be a number, text or true or false"))?;
        expected_value(&declared.kind, &typed)
            .map_err(|expected| format!("{field} is {}, but {expected}", describe(&typed)))?;
    }
    if let Some(orbit) = shot.get("orbit") {
        check_orbit(interface, orbit)?;
    }
    if let Some(rig) = shot.get(RIG_FIELD) {
        check_rig(interface, rig)?;
    }
    if let Some(view) = shot.get(RIG_ORBIT_FIELD) {
        check_rig_orbit(view, shot.contains_key(RIG_FIELD))?;
    }
    if let Some(pose) = shot.get("pose") {
        check_pose(interface, pose)?;
        if shot.contains_key("input") && pose.get("strip").is_some() {
            return Err("a pose strip cannot play an input script".into());
        }
    }
    Ok(())
}

/// A `rig_orbit` is an orbit view of finite numbers for the shot's `rig`.
/// Whether that rig is an orbit is project data the runner checks.
fn check_rig_orbit(view: &Value, has_rig: bool) -> Result<(), String> {
    if !has_rig {
        return Err("rig_orbit needs a rig to show".into());
    }
    let view: crate::camera::OrbitView = serde_json::from_value(view.clone()).map_err(|error| {
        format!(
            "rig_orbit must be {{\"yaw_degrees\", \"pitch_degrees\", \"distance\", \"center_offset\"}}: {}",
            ErrorChain(&error)
        )
    })?;
    if !view.is_finite() {
        return Err("rig_orbit must be finite numbers".into());
    }
    Ok(())
}

fn check_orbit(interface: &CaptureInterface, orbit: &Value) -> Result<(), String> {
    let Value::Object(orbit) = orbit else {
        return Err("orbit must be an object".into());
    };
    if let Some(field) = orbit.keys().find(|field| {
        !ORBIT_FIELDS.contains(&field.as_str()) && !ORBIT_VERSION_2_FIELDS.contains(&field.as_str())
    }) {
        return Err(format!("unknown orbit field {field:?}"));
    }
    let number = |field: &str| {
        orbit
            .get(field)
            .map(|value| value.as_f64().unwrap_or(f64::NAN))
    };
    if !number("yaw_degrees").is_some_and(f64::is_finite) {
        return Err("orbit.yaw_degrees must be a finite number".into());
    }
    if !number("pitch_degrees").is_none_or(|pitch| (-80.0..=80.0).contains(&pitch)) {
        return Err("orbit.pitch_degrees must be within ±80°".into());
    }
    if !number("distance").is_some_and(|distance| (0.3..=20.0).contains(&distance)) {
        return Err("orbit.distance must be from 0.3 to 20 m".into());
    }
    if !number("height").is_none_or(|height| (0.0..=3.0).contains(&height)) {
        return Err("orbit.height must be from 0 to 3 m above the feet".into());
    }
    let centres = ["height", "focus", "target"]
        .iter()
        .filter(|field| orbit.contains_key(**field))
        .count();
    if centres > 1 {
        return Err("an orbit takes one of height, focus or target".into());
    }
    if let Some(focus) = orbit.get("focus") {
        let point = focus.as_array().filter(|point| {
            point.len() == 3
                && point
                    .iter()
                    .all(|value| value.as_f64().is_some_and(f64::is_finite))
        });
        if point.is_none() {
            return Err("orbit.focus must be three finite numbers".into());
        }
    }
    if let Some(target) = orbit.get("target") {
        let Some(target) = target.as_str() else {
            return Err("orbit.target must be a string".into());
        };
        if !interface.orbit_targets.iter().any(|name| name == target) {
            return Err(format!(
                "orbit.target {target:?} is not one of this game's targets: {}",
                listing(&interface.orbit_targets)
            ));
        }
    }
    Ok(())
}

fn check_rig(interface: &CaptureInterface, rig: &Value) -> Result<(), String> {
    let Some(rig) = rig.as_str() else {
        return Err("rig must be the ID of a camera rig".into());
    };
    if interface.rigs.iter().any(|name| name == rig) {
        return Ok(());
    }
    Err(format!(
        "rig {rig:?} is not one of the project's camera rigs: {}",
        if interface.rigs.is_empty() {
            "the project has no camera profile".to_owned()
        } else {
            interface.rigs.join(", ")
        }
    ))
}

fn check_pose(interface: &CaptureInterface, pose: &Value) -> Result<(), String> {
    let Value::Object(pose) = pose else {
        return Err("pose must be an object".into());
    };
    if let Some(field) = pose
        .keys()
        .find(|field| !POSE_FIELDS.contains(&field.as_str()))
    {
        return Err(format!("unknown pose field {field:?}"));
    }
    let Some(motion) = pose.get("motion").and_then(Value::as_str) else {
        return Err(format!(
            "pose.motion must name one of this game's motions: {}",
            listing(&interface.motions)
        ));
    };
    if !interface.motions.iter().any(|name| name == motion) {
        return Err(format!(
            "pose.motion {motion:?} is not one of this game's motions: {}",
            listing(&interface.motions)
        ));
    }
    if let Some(phase) = pose.get("phase")
        && !phase
            .as_f64()
            .is_some_and(|phase| (0.0..1.0).contains(&phase))
    {
        return Err("pose.phase must be from 0 up to 1, a fraction of one cycle".into());
    }
    if let Some(strip) = pose.get("strip")
        && !strip
            .as_u64()
            .is_some_and(|frames| (2..=MAX_STRIP_FRAMES).contains(&frames))
    {
        return Err(format!(
            "pose.strip must be a whole number of frames from 2 to {MAX_STRIP_FRAMES}"
        ));
    }
    Ok(())
}

/// A strip's frame count and starting phase, when the shot asks for one.
fn strip(shot: &Map<String, Value>) -> Result<Option<(u64, f64)>, String> {
    let pose = shot.get("pose");
    let Some(count) = pose.and_then(|pose| pose.get("strip")) else {
        return Ok(None);
    };
    let count = count.as_u64().ok_or("pose.strip must be a whole number")?;
    let start = pose
        .and_then(|pose| pose.get("phase"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    Ok(Some((count, start)))
}

fn listing(names: &[String]) -> String {
    if names.is_empty() {
        "it declares none".to_owned()
    } else {
        names.join(", ")
    }
}

#[cfg(test)]
#[path = "capture_tests.rs"]
mod tests;
