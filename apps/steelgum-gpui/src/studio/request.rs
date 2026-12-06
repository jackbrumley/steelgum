//! The `steelgum_render` arguments and the job they become, without a renderer.

use std::collections::HashSet;
use std::path::PathBuf;

use anyhow::{Result, bail, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use steelgum::identity;
use steelgum::kinds::{
    EngineKind, KindContext, KindId, Location, Problem, Scope, TextLayout, Unheaded,
};

pub(crate) use super::posed_request::{ClearanceArgs, PoseArgs, SkinnedAsset};

pub(crate) const MAX_VIEWS: usize = 8;
pub(crate) const MAX_SWATCHES: usize = 16;
pub(crate) const DEFAULT_SIZE: [u32; 2] = [768, 768];
pub(crate) const SIZE_RANGE: std::ops::RangeInclusive<u32> = 64..=1280;
/// A mid grey that keeps both dark and light parts readable.
pub(crate) const DEFAULT_BACKGROUND: [u8; 3] = [118, 122, 128];
pub(crate) const MAX_PITCH: f32 = 89.;
pub(crate) const DISTANCE_RANGE: std::ops::RangeInclusive<f32> = 0.05..=200.;
pub(crate) const FRAME_RANGE: std::ops::RangeInclusive<f32> = 0.01..=200.;

/// What the agent asked for.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RenderArgs {
    /// A single model file: a .glb, .gltf or preview model .json.
    pub(crate) path: Option<PathBuf>,
    pub(crate) scene: Option<PathBuf>,
    #[serde(default)]
    pub(crate) objects: Vec<String>,
    #[serde(default)]
    pub(crate) groups: Vec<String>,
    /// Surface material IDs to show as a row of swatch cubes.
    #[serde(default)]
    pub(crate) materials: Vec<String>,
    pub(crate) views: Vec<View>,
    pub(crate) focus: Option<[f32; 3]>,
    pub(crate) size: Option<[u32; 2]>,
    pub(crate) background: Option<[u8; 3]>,
    #[serde(default)]
    pub(crate) show_bounds: bool,
    /// Skinned assets on one skeleton, posed together.
    #[serde(default)]
    pub(crate) assets: Vec<SkinnedAsset>,
    /// The GLB whose skin defines the skeleton; defaults to the first skinned asset.
    pub(crate) skeleton: Option<PathBuf>,
    pub(crate) pose: Option<PoseArgs>,
    pub(crate) clearance: Option<ClearanceArgs>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct View {
    pub(crate) name: String,
    pub(crate) orbit: Option<Orbit>,
    pub(crate) ortho: Option<Side>,
    /// Height of an orthographic view in metres.
    pub(crate) frame: Option<f32>,
    /// This view's look-at point, replacing the call's focus.
    pub(crate) focus: Option<[f32; 3]>,
    /// A skeleton joint to frame: the view looks at the joint and the
    /// geometry it and the joints below it move, and fits them when no
    /// distance or frame is given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) focus_joint: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Orbit {
    pub(crate) yaw_degrees: f32,
    #[serde(default)]
    pub(crate) pitch_degrees: f32,
    /// Metres from the focus; omitted, the camera fits the subject.
    pub(crate) distance: Option<f32>,
}

/// A fixed orthographic direction, named for the side of a −Z-facing subject it shows.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Side {
    Front,
    Back,
    Left,
    Right,
    Top,
    Below,
}

/// The subject resolved from the project, ready for the renderer.
#[derive(Debug, Deserialize, JsonSchema, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Piece {
    /// A glTF model drawn in its rest pose, by path relative to the project root.
    Gltf {
        path: PathBuf,
        origin: [f32; 3],
        /// The bound object's authored rotation in degrees, as in the scene format.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rotation: Option<[f32; 3]>,
    },
    /// A Steelgum static preview model, by absolute path.
    Preview {
        path: PathBuf,
        origin: [f32; 3],
        /// The bound object's authored rotation in degrees, as in the scene format.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rotation: Option<[f32; 3]>,
    },
    /// Posed geometry written by the MCP server, by absolute path.
    Posed { path: PathBuf },
    /// A scene object without a preview model, or a material swatch.
    Box {
        center: [f32; 3],
        size: [f32; 3],
        color: [u8; 3],
        /// The object's authored rotation in degrees, as in the scene format.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rotation: Option<[f32; 3]>,
        /// The UUID of a material in the project's `materials.json`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material: Option<steelgum::Uuid>,
    },
}

/// Everything the render process needs, written as JSON for it to read:
/// the exchange kind `steelgum.render-job`.
#[derive(Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Job {
    pub(crate) kind: String,
    pub(crate) version: u32,
    pub(crate) root: PathBuf,
    pub(crate) directory: PathBuf,
    pub(crate) pieces: Vec<Piece>,
    /// The project's material library when a piece uses a material.
    #[serde(default)]
    pub(crate) materials: Option<steelgum::materials::MaterialLibrary>,
    pub(crate) views: Vec<View>,
    pub(crate) focus: Option<[f32; 3]>,
    pub(crate) size: [u32; 2],
    pub(crate) background: [u8; 3],
    pub(crate) show_bounds: bool,
    /// Bounds a view fits instead of the whole subject's, by view name.
    #[serde(default)]
    pub(crate) view_bounds: std::collections::BTreeMap<String, super::camera::Bounds>,
}

impl EngineKind for Job {
    const ID: KindId = KindId::new("steelgum.render-job");
    const VERSION: u32 = 1;
    const LABEL: &'static str = "Render job";
    const DESCRIPTION: &'static str = "An isolated render the editor hands to its own render process: the resolved pieces, materials, views and image size.";
    const LOCATION: Location = Location::Exchange(
        "render-job.json in the capture folder, written by the editor for steelgum --render-job",
    );
    const SCOPE: Scope = Scope::Exchange;
    const UNHEADED: Unheaded = Unheaded::None;
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
        Vec::new()
    }

    /// An exchange file is not project data and names no project file.
    fn named_files(&self) -> Vec<steelgum::kinds::NamedFile> {
        Vec::new()
    }
}

pub(crate) fn validate(args: &RenderArgs) -> Result<()> {
    let picks_objects = !args.objects.is_empty() || !args.groups.is_empty();
    super::posed_request::validate(args, picks_objects)?;
    if !args.materials.is_empty() {
        ensure!(
            args.path.is_none() && !picks_objects && args.scene.is_none(),
            "Render material swatches on their own, without a path, scene, objects or groups"
        );
        ensure!(
            args.materials.len() <= MAX_SWATCHES,
            "Request at most {MAX_SWATCHES} material swatches"
        );
        ensure!(
            args.materials.iter().all(|id| !id.is_empty()),
            "Material IDs cannot be empty"
        );
    }
    match (&args.path, picks_objects) {
        (Some(_), true) => bail!("Render either a path or scene objects and groups, not both"),
        (None, false) if !args.materials.is_empty() || !args.assets.is_empty() => {}
        (None, false) => bail!("Name a path, scene objects or groups, or materials to render"),
        (Some(path), false) => {
            ensure!(
                args.scene.is_none(),
                "scene applies only to objects and groups"
            );
            let extension = path.extension().and_then(|extension| extension.to_str());
            ensure!(
                matches!(extension, Some("glb" | "gltf" | "json")),
                "{} is not a .glb, .gltf or preview model .json file",
                path.display()
            );
        }
        (None, true) => {
            for id in args.objects.iter().chain(&args.groups) {
                ensure!(!id.is_empty(), "Object and group IDs cannot be empty");
            }
        }
    }
    ensure!(
        (1..=MAX_VIEWS).contains(&args.views.len()),
        "Request between 1 and {MAX_VIEWS} views"
    );
    let mut names = HashSet::new();
    for view in &args.views {
        validate_view(view)?;
        ensure!(
            names.insert(view.name.as_str()),
            "View name {:?} is used twice",
            view.name
        );
    }
    if let Some(focus) = args.focus {
        ensure!(finite(focus), "focus must be three finite numbers");
    }
    if let Some(size) = args.size {
        ensure!(
            size.iter().all(|side| SIZE_RANGE.contains(side)),
            "size must be [width, height], each from {} to {} pixels",
            SIZE_RANGE.start(),
            SIZE_RANGE.end()
        );
    }
    Ok(())
}

pub(crate) fn validate_view(view: &View) -> Result<()> {
    let name = &view.name;
    ensure!(
        name.len() <= 64 && identity::valid_file_stem(name),
        "View name {name:?} must be 1–64 lowercase letters, digits or hyphens"
    );
    match (&view.orbit, &view.ortho) {
        (Some(orbit), None) => {
            ensure!(
                view.frame.is_none(),
                "View {name:?}: frame applies only to ortho views"
            );
            ensure!(
                orbit.yaw_degrees.is_finite()
                    && (-MAX_PITCH..=MAX_PITCH).contains(&orbit.pitch_degrees),
                "View {name:?}: orbit needs a finite yaw and a pitch within ±{MAX_PITCH}°"
            );
            if let Some(distance) = orbit.distance {
                ensure!(
                    DISTANCE_RANGE.contains(&distance),
                    "View {name:?}: orbit distance must be {}–{} m",
                    DISTANCE_RANGE.start(),
                    DISTANCE_RANGE.end()
                );
            }
        }
        (None, Some(_)) => {
            if let Some(frame) = view.frame {
                ensure!(
                    FRAME_RANGE.contains(&frame),
                    "View {name:?}: frame must be {}–{} m",
                    FRAME_RANGE.start(),
                    FRAME_RANGE.end()
                );
            }
        }
        _ => bail!("View {name:?} needs exactly one of orbit or ortho"),
    }
    if let Some(focus) = view.focus {
        ensure!(
            finite(focus),
            "View {name:?}: focus must be three finite numbers"
        );
        ensure!(
            view.focus_joint.is_none(),
            "View {name:?}: give focus or focus_joint, not both"
        );
    }
    ensure!(
        view.focus_joint
            .as_ref()
            .is_none_or(|joint| !joint.is_empty()),
        "View {name:?}: focus_joint cannot be empty"
    );
    Ok(())
}

pub(crate) fn finite(point: [f32; 3]) -> bool {
    point.iter().all(|value| value.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn args(value: Value) -> Result<RenderArgs> {
        let args: RenderArgs = serde_json::from_value(value)?;
        validate(&args)?;
        Ok(args)
    }

    fn error(value: Value) -> String {
        args(value).unwrap_err().to_string()
    }

    const ORBIT: &str =
        r#"{"name": "hands", "orbit": {"yaw_degrees": 30, "pitch_degrees": 10, "distance": 0.6}}"#;

    #[test]
    fn accepts_an_asset_with_orbit_and_ortho_views() -> Result<()> {
        let orbit: Value = serde_json::from_str(ORBIT)?;
        let parsed = args(json!({
            "path": "assets/m4a1.glb",
            "views": [orbit, {"name": "side", "ortho": "left", "frame": 1.2}],
            "focus": [0, 1.4, -0.3],
            "size": [640, 480],
        }))?;
        assert_eq!(parsed.views[1].ortho, Some(Side::Left));
        assert_eq!(parsed.views[0].orbit.unwrap().distance, Some(0.6));
        Ok(())
    }

    #[test]
    fn accepts_scene_objects_and_groups() -> Result<()> {
        let parsed = args(json!({
            "scene": "scenes/room.json", "objects": ["crate"], "groups": ["armory"],
            "views": [{"name": "front", "ortho": "front"}],
        }))?;
        assert_eq!(parsed.groups, ["armory"]);
        Ok(())
    }

    #[test]
    fn rejects_an_unclear_subject() {
        let views = json!([{"name": "front", "ortho": "front"}]);
        assert!(error(json!({"views": views})).contains("Name a path"));
        assert!(
            error(json!({"materials": ["concrete"], "objects": ["crate"], "views": views}))
                .contains("on their own")
        );
        assert!(args(json!({"materials": ["concrete"], "views": views})).is_ok());
        assert!(
            error(json!({"path": "a.glb", "objects": ["crate"], "views": views}))
                .contains("not both")
        );
        assert!(error(json!({"path": "a.png", "views": views})).contains("not a .glb"));
        assert!(
            error(json!({"path": "a.glb", "scene": "s.json", "views": views}))
                .contains("scene applies only")
        );
        assert!(error(json!({"objects": [""], "views": views})).contains("cannot be empty"));
    }

    #[test]
    fn rejects_invalid_views() {
        let call = |view: Value| error(json!({"path": "a.glb", "views": [view]}));
        assert!(call(json!({"name": "a"})).contains("exactly one of orbit or ortho"));
        assert!(
            call(json!({"name": "a", "ortho": "top", "orbit": {"yaw_degrees": 0}}))
                .contains("exactly one")
        );
        assert!(
            call(json!({"name": "a", "orbit": {"yaw_degrees": 0, "pitch_degrees": 90}}))
                .contains("pitch within")
        );
        assert!(
            call(json!({"name": "a", "orbit": {"yaw_degrees": 0, "distance": 0}}))
                .contains("distance")
        );
        assert!(
            call(json!({"name": "a", "orbit": {"yaw_degrees": 0}, "frame": 2}))
                .contains("frame applies only")
        );
        assert!(call(json!({"name": "a", "ortho": "top", "frame": 0})).contains("frame must"));
        assert!(call(json!({"name": "Bad Name", "ortho": "top"})).contains("lowercase"));
        assert!(call(json!({"name": "a", "ortho": "under"})).contains("unknown variant"));
        let twice = json!({"name": "a", "ortho": "top"});
        assert!(error(json!({"path": "a.glb", "views": [twice, twice]})).contains("used twice"));
        assert!(error(json!({"path": "a.glb", "views": []})).contains("between 1 and"));
    }

    #[test]
    fn rejects_bad_sizes_and_unknown_fields() {
        let views = json!([{"name": "a", "ortho": "top"}]);
        assert!(
            error(json!({"path": "a.glb", "views": views, "size": [32, 600]}))
                .contains("each from 64")
        );
        assert!(
            error(json!({"path": "a.glb", "views": views, "lights": 3})).contains("unknown field")
        );
    }
}
