//! The `steelgum_render` fields for skinned assets on one skeleton, a pose
//! and clearance, and their checks.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail, ensure};
use serde::Deserialize;
use steelgum_model::clearance::Pairs;
use steelgum_model::pose::JointOverride;

use super::request::RenderArgs;

pub(crate) const MAX_ASSETS: usize = 16;
pub(crate) const DEFAULT_GAP: f32 = 0.005;

/// One asset in a posed render.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SkinnedAsset {
    /// Project-relative `.glb` or `.gltf`.
    pub(crate) path: PathBuf,
    /// Leave out triangles that lie wholly on these joints, as a game hides
    /// a surface another asset covers.
    #[serde(default)]
    pub(crate) hide_joints: Vec<String>,
}

/// Where the pose comes from. Without a clip or a fit, the skeleton stands at rest.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PoseArgs {
    pub(crate) clip: Option<ClipSource>,
    /// Seconds into the clip. Defaults to 0.
    pub(crate) time: Option<f32>,
    /// Drop the clip's root motion, so the skeleton stays at the origin.
    #[serde(default)]
    pub(crate) in_place: bool,
    /// A preview model `.json` of the skeleton's first asset posed elsewhere,
    /// whose first parts are that asset's primitives in order. The pose is
    /// fitted to it, and its other parts are drawn as they are.
    pub(crate) fit_preview: Option<PathBuf>,
    /// Local overrides by joint name, applied last.
    #[serde(default)]
    pub(crate) joints: BTreeMap<String, JointOverride>,
}

/// A clip file, an animation stored in a GLB, or a locomotion bake.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ClipSource {
    /// A project-relative `.clip.json`.
    pub(crate) file: Option<PathBuf>,
    /// An animation name in `asset`, or in the skeleton's GLB.
    pub(crate) animation: Option<String>,
    pub(crate) asset: Option<PathBuf>,
    pub(crate) locomotion: Option<LocomotionClip>,
}

/// A gait or posture from a locomotion profile, baked onto the skeleton
/// through a rig map.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LocomotionClip {
    /// The locomotion profile's data document ID or project path.
    pub(crate) profile: String,
    /// The rig map's data document ID or project path.
    pub(crate) rig_map: String,
    pub(crate) bake: steelgum::animation::locomotion::BakeRequest,
    /// An item the body holds throughout.
    pub(crate) hold: Option<LocomotionHold>,
}

/// An item held through a locomotion bake.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LocomotionHold {
    /// The hold profile's data document ID or project path.
    pub(crate) profile: String,
    /// The hold frames' data document ID or project path.
    pub(crate) frames: String,
    pub(crate) item: String,
    pub(crate) style: String,
    pub(crate) mode: steelgum::animation::hold::HoldMode,
    /// The aim's turn left and lift, in degrees.
    pub(crate) aim_degrees: [f32; 2],
}

/// The JSON Schema of a clip source's `locomotion` field.
pub(super) fn locomotion_schema() -> serde_json::Value {
    let mut bake = schemars::schema_for!(steelgum::animation::locomotion::BakeRequest).to_value();
    if let Some(object) = bake.as_object_mut() {
        object.remove("$schema");
        object.remove("title");
    }
    serde_json::json!({
        "type": "object", "additionalProperties": false,
        "required": ["profile", "rig_map", "bake"],
        "description": "Instead of file or animation: a gait or posture from a locomotion profile, baked onto the skeleton through a rig map.",
        "properties": {
            "profile": {"type": "string", "minLength": 1, "description": "The steelgum.locomotion-profile's data document ID or project path."},
            "rig_map": {"type": "string", "minLength": 1, "description": "The steelgum.rig-map's data document ID or project path, mapping the figure onto this skeleton."},
            "bake": bake,
            "hold": {
                "type": "object", "additionalProperties": false,
                "required": ["profile", "frames", "item", "style", "mode", "aim_degrees"],
                "description": "An item the body holds throughout, drawn from its hold frames' model.",
                "properties": {
                    "profile": {"type": "string", "minLength": 1, "description": "The steelgum.hold-profile's data document ID or project path."},
                    "frames": {"type": "string", "minLength": 1, "description": "The steelgum.hold-frames' data document ID or project path."},
                    "item": {"type": "string", "minLength": 1, "description": "The item's ID in the hold frames."},
                    "style": {"type": "string", "minLength": 1, "description": "The hold profile's style ID."},
                    "mode": {"enum": ["aim", "ready"], "description": "aim brings the item up to the eye; ready carries it low."},
                    "aim_degrees": {"type": "array", "items": {"type": "number", "minimum": -90, "maximum": 90}, "minItems": 2, "maxItems": 2, "description": "The aim's turn left and lift, in degrees."}
                }
            }
        }
    })
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ClearanceArgs {
    /// Metres; vertices nearer than this count as too close. Default 5 mm.
    pub(crate) gap: Option<f32>,
    /// Which assets to measure against which. Default `first`.
    pub(crate) pairs: Option<PairsArg>,
}

/// `"first"`, `"all"`, or explicit pairs of asset paths.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum PairsArg {
    Named(PairsName),
    List(Vec<PairArg>),
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PairsName {
    First,
    All,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PairArg {
    pub(crate) outer: PathBuf,
    pub(crate) inner: PathBuf,
}

/// The clearance pairs as asset indices, naming any path that is not one of the assets.
pub(crate) fn clearance_pairs(clearance: &ClearanceArgs, assets: &[SkinnedAsset]) -> Result<Pairs> {
    let index = |path: &Path| {
        assets
            .iter()
            .position(|asset| asset.path == path)
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "clearance pair names {}, which is not one of the assets",
                    path.display()
                )
            })
    };
    Ok(match &clearance.pairs {
        None | Some(PairsArg::Named(PairsName::First)) => Pairs::First,
        Some(PairsArg::Named(PairsName::All)) => Pairs::All,
        Some(PairsArg::List(pairs)) => {
            ensure!(!pairs.is_empty(), "clearance pairs cannot be an empty list");
            let mut indices = Vec::with_capacity(pairs.len());
            for pair in pairs {
                let (outer, inner) = (index(&pair.outer)?, index(&pair.inner)?);
                ensure!(
                    outer != inner,
                    "clearance pair measures {} against itself",
                    pair.outer.display()
                );
                indices.push((outer, inner));
            }
            Pairs::List(indices)
        }
    })
}

/// Whether the call poses skinned assets, as opposed to drawing a model as it is.
pub(crate) fn is_posed(args: &RenderArgs) -> bool {
    !args.assets.is_empty()
        || args.pose.is_some()
        || args.clearance.is_some()
        || args.skeleton.is_some()
        || args.views.iter().any(|view| view.focus_joint.is_some())
}

/// The assets a posed call draws: `assets`, or the single `path`.
pub(crate) fn assets(args: &RenderArgs) -> Vec<SkinnedAsset> {
    match &args.path {
        Some(path) if args.assets.is_empty() => vec![SkinnedAsset {
            path: path.clone(),
            hide_joints: Vec::new(),
        }],
        _ => args.assets.clone(),
    }
}

pub(crate) fn validate(args: &RenderArgs, picks_objects: bool) -> Result<()> {
    if !is_posed(args) {
        return Ok(());
    }
    ensure!(
        !picks_objects && args.materials.is_empty() && args.scene.is_none(),
        "Skinned assets, pose, clearance and focus_joint apply to assets, not to scene objects or materials"
    );
    ensure!(
        args.path.is_none() || args.assets.is_empty(),
        "Give path or assets, not both"
    );
    let assets = assets(args);
    ensure!(
        (1..=MAX_ASSETS).contains(&assets.len()),
        "Name between 1 and {MAX_ASSETS} assets to pose"
    );
    for asset in &assets {
        model_path(&asset.path)?;
        ensure!(
            asset.hide_joints.iter().all(|joint| !joint.is_empty()),
            "{}: hide_joints names cannot be empty",
            asset.path.display()
        );
    }
    if let Some(skeleton) = &args.skeleton {
        model_path(skeleton)?;
    }
    if let Some(pose) = &args.pose {
        validate_pose(pose)?;
    }
    if let Some(clearance) = &args.clearance {
        if let Some(gap) = clearance.gap {
            ensure!(
                gap.is_finite() && (0. ..=0.25).contains(&gap),
                "clearance gap must be 0–0.25 m"
            );
        }
        clearance_pairs(clearance, &assets)?;
    }
    Ok(())
}

fn validate_pose(pose: &PoseArgs) -> Result<()> {
    if let Some(time) = pose.time {
        ensure!(
            time.is_finite() && time >= 0.,
            "pose time must be a finite number of seconds, 0 or more"
        );
        ensure!(pose.clip.is_some(), "pose time applies only with a clip");
    }
    ensure!(
        pose.clip.is_none() || pose.fit_preview.is_none(),
        "Pose from a clip or a fit_preview, not both"
    );
    if let Some(preview) = &pose.fit_preview {
        ensure!(
            preview
                .extension()
                .is_some_and(|extension| extension == "json"),
            "fit_preview must be a preview model .json"
        );
    }
    if let Some(clip) = &pose.clip {
        validate_clip(clip)?;
    }
    Ok(())
}

/// Check a clip source names exactly one of a `.clip.json` file, a GLB
/// animation or a locomotion bake.
pub(super) fn validate_clip(clip: &ClipSource) -> Result<()> {
    if let Some(locomotion) = &clip.locomotion {
        ensure!(
            clip.file.is_none() && clip.animation.is_none() && clip.asset.is_none(),
            "A clip needs a file, an animation name or a locomotion bake, only one"
        );
        ensure!(
            !locomotion.profile.is_empty() && !locomotion.rig_map.is_empty(),
            "a locomotion clip needs a profile and a rig_map"
        );
        return Ok(());
    }
    match (&clip.file, &clip.animation) {
        (Some(file), None) => {
            ensure!(
                clip.asset.is_none(),
                "clip asset applies only with an animation name"
            );
            ensure!(
                file.to_string_lossy()
                    .ends_with(steelgum::animation::CLIP_EXTENSION),
                "{} is not a {} clip file",
                file.display(),
                steelgum::animation::CLIP_EXTENSION
            );
        }
        (None, Some(name)) => {
            ensure!(!name.is_empty(), "clip animation cannot be empty");
            if let Some(asset) = &clip.asset {
                model_path(asset)?;
            }
        }
        _ => bail!("A clip needs a file, an animation name or a locomotion bake, only one"),
    }
    Ok(())
}

pub(super) fn model_path(path: &Path) -> Result<()> {
    let extension = path.extension().and_then(|extension| extension.to_str());
    ensure!(
        matches!(extension, Some("glb" | "gltf")),
        "{} is not a .glb or .gltf file; only glTF models can be posed",
        path.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn error(value: Value) -> String {
        let mut value = value;
        value["views"] = json!([{"name": "front", "ortho": "front"}]);
        let args: RenderArgs = serde_json::from_value(value).unwrap();
        super::super::request::validate(&args)
            .unwrap_err()
            .to_string()
    }

    fn accepts(value: Value) -> RenderArgs {
        let args: RenderArgs = serde_json::from_value(value).unwrap();
        super::super::request::validate(&args).unwrap();
        args
    }

    #[test]
    fn accepts_assets_with_a_clip_a_joint_focus_and_clearance() {
        let args = accepts(json!({
            "assets": [{"path": "a/column.glb"}, {"path": "a/sleeve.glb", "hide_joints": ["spine"]}],
            "pose": {"clip": {"file": "a/column.clip.json"}, "time": 0.5, "in_place": true,
                     "joints": {"head": {"euler_degrees": [0, 30, 0]}}},
            "clearance": {"gap": 0.01, "pairs": [{"outer": "a/sleeve.glb", "inner": "a/column.glb"}]},
            "views": [{"name": "head", "orbit": {"yaw_degrees": 30}, "focus_joint": "head"}],
        }));
        assert!(is_posed(&args));
        assert_eq!(assets(&args).len(), 2);
        // A single asset with a pose is posed too.
        let single = accepts(json!({
            "path": "a/column.glb",
            "pose": {"clip": {"animation": "Bend"}, "time": 1},
            "views": [{"name": "front", "ortho": "front"}],
        }));
        assert_eq!(assets(&single)[0].path, PathBuf::from("a/column.glb"));
    }

    #[test]
    fn rejects_unclear_poses_and_mixed_subjects() {
        assert!(
            error(json!({"assets": [{"path": "a.glb"}], "objects": ["crate"]}))
                .contains("not to scene objects")
        );
        assert!(
            error(json!({"path": "a.glb", "assets": [{"path": "b.glb"}]})).contains("not both")
        );
        assert!(error(json!({"assets": [{"path": "a.json"}]})).contains("only glTF models"));
        assert!(
            error(json!({"assets": [{"path": "a.glb"}], "pose": {"time": 1}}))
                .contains("only with a clip")
        );
        assert!(
            error(json!({"assets": [{"path": "a.glb"}],
                "pose": {"clip": {"file": "c.clip.json", "animation": "Walk"}}}))
            .contains("only one")
        );
        let bake = json!({"kind": "gait", "stance": "stand", "speed": 1.4,
            "heading_degrees": 0, "steady": false, "cycles": 1, "fps": 30});
        assert!(
            error(
                json!({"assets": [{"path": "a.glb"}], "pose": {"clip": {"animation": "Walk",
                "locomotion": {"profile": "locomotion", "rig_map": "rig", "bake": bake}}}})
            )
            .contains("only one")
        );
        assert!(
            error(json!({"assets": [{"path": "a.glb"}], "pose": {"clip": {"file": "c.json"}}}))
                .contains("clip file")
        );
        assert!(
            error(json!({"assets": [{"path": "a.glb"}, {"path": "b.glb"}],
                "clearance": {"pairs": [{"outer": "b.glb", "inner": "c.glb"}]}}))
            .contains("c.glb, which is not one of the assets")
        );
        assert!(
            error(json!({"assets": [{"path": "a.glb"}, {"path": "b.glb"}],
                "clearance": {"pairs": [{"outer": "b.glb", "inner": "b.glb"}]}}))
            .contains("against itself")
        );
        let both = json!({"assets": [{"path": "a.glb"}],
            "views": [{"name": "a", "ortho": "top", "focus": [0, 0, 0], "focus_joint": "head"}]});
        let args: RenderArgs = serde_json::from_value(both).unwrap();
        let error = super::super::request::validate(&args)
            .unwrap_err()
            .to_string();
        assert!(error.contains("focus or focus_joint"), "{error}");
    }
}
