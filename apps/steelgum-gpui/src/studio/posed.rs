//! Pose skinned assets on one skeleton for `steelgum_render`.
//!
//! The MCP server samples the pose, skins every asset on the CPU and writes
//! the posed geometry beside the render job. The render process draws it as
//! static meshes, so posing, joint framing and clearance use exactly the
//! geometry in the image.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow, bail};
use glam::{Mat4, Vec3};
use serde_json::{Value, json};
use steelgum::animation::hold::{self, HoldFrames, HoldProfile, HoldRequest};
use steelgum::animation::retarget::{self, RigSolver};
use steelgum::animation::{Clip, ClipFile, Pose, Skeleton, locomotion};
use steelgum::project::resolve_project_path;
use steelgum::rendering::model::{MeshPart, PreviewModel, StaticModel};
use steelgum_model::clearance::{Pairs, Surface, measure};
use steelgum_model::skinning::{PosedPart, skin};
use steelgum_model::static_model;
use steelgum_model::{Aabb, Model};

use super::camera::Bounds;
use super::posed_request::{
    ClipSource, DEFAULT_GAP, LocomotionClip, LocomotionHold, PoseArgs, SkinnedAsset, assets,
    clearance_pairs,
};
use super::request::{Piece, RenderArgs};

/// A joint with no geometry of its own is framed in a box this many metres across.
const BARE_JOINT: f32 = 0.1;

/// What a posed render draws, how each joint-focused view frames it, and what to report.
pub(crate) struct Posed {
    pub(crate) pieces: Vec<Piece>,
    pub(crate) view_bounds: BTreeMap<String, Bounds>,
    pub(crate) report: Value,
}

/// Skinned assets loaded with the skeleton they share.
pub(super) struct Rig {
    pub(super) assets: Vec<(SkinnedAsset, Model)>,
    pub(super) skeleton_path: PathBuf,
    pub(super) skeleton_model: Model,
    pub(super) skeleton: Skeleton,
}

impl Rig {
    /// Load `assets` and the skeleton: `skeleton`, or the first asset with a skin.
    pub(super) fn load(
        root: &Path,
        assets: Vec<SkinnedAsset>,
        skeleton: Option<&Path>,
    ) -> Result<Self> {
        let assets = assets
            .into_iter()
            .map(|asset| {
                let model = load(root, &asset.path)?;
                Ok((asset, model))
            })
            .collect::<Result<Vec<_>>>()?;
        let (skeleton_path, skeleton_model) = match skeleton {
            Some(path) => (path.to_owned(), load(root, path)?),
            None => {
                let (asset, model) = assets
                    .iter()
                    .find(|(_, model)| !model.joint_nodes().is_empty())
                    .context("No asset has a skin, so there is no skeleton to pose")?;
                (asset.path.clone(), model.clone())
            }
        };
        let skeleton = skeleton_model
            .skeleton()
            .with_context(|| format!("Reading the skeleton of {}", skeleton_path.display()))?;
        for (asset, _) in &assets {
            for joint in &asset.hide_joints {
                skeleton.require(joint)?;
            }
        }
        Ok(Self {
            assets,
            skeleton_path,
            skeleton_model,
            skeleton,
        })
    }

    /// Skin one asset with joint world matrices, leaving out its hidden
    /// joints' triangles. Returns the parts and the triangles hidden.
    pub(super) fn skin(&self, index: usize, world: &[Mat4]) -> Result<(Vec<PosedPart>, usize)> {
        let (asset, model) = &self.assets[index];
        let mut parts = skin(model, &self.skeleton, world)
            .with_context(|| format!("Posing {}", asset.path.display()))?;
        let joints: BTreeSet<String> = asset.hide_joints.iter().cloned().collect();
        let dropped = if joints.is_empty() {
            0
        } else {
            parts.iter_mut().map(|part| part.hide_joints(&joints)).sum()
        };
        Ok((parts, dropped))
    }

    /// A clip from a `.clip.json` file, an animation in a GLB or a
    /// locomotion bake, and where it came from.
    pub(super) fn clip(&self, root: &Path, source: &ClipSource) -> Result<(Clip, String)> {
        if let Some(locomotion) = &source.locomotion {
            return self.locomotion_clip(root, locomotion);
        }
        match (&source.file, &source.animation) {
            (Some(file), _) => {
                // Any skeleton with the clip's joints can play it; the file's
                // own skeleton is reported so a mismatch is visible.
                let clip_file = ClipFile::read(&resolve_project_path(root, file)?)?;
                clip_file.validate(&self.skeleton).with_context(|| {
                    format!(
                        "{} was made for {}",
                        file.display(),
                        clip_file.skeleton.display()
                    )
                })?;
                Ok((clip_file.clip, file.display().to_string()))
            }
            (None, Some(name)) => {
                let (model, asset) = match &source.asset {
                    Some(asset) => (load(root, asset)?, asset.as_path()),
                    None => (self.skeleton_model.clone(), self.skeleton_path.as_path()),
                };
                Ok((
                    model.clip(name, &self.skeleton)?,
                    format!("{}#{name}", asset.display()),
                ))
            }
            (None, None) => bail!("A clip needs a file or an animation name"),
        }
    }

    /// A gait or posture baked onto this skeleton through a rig map,
    /// holding an item when the source names one.
    fn locomotion_clip(&self, root: &Path, source: &LocomotionClip) -> Result<(Clip, String)> {
        let profile =
            locomotion::load_profile(root, &source.profile).map_err(|message| anyhow!(message))?;
        let map = retarget::load_map(root, &source.rig_map).map_err(|message| anyhow!(message))?;
        let solver = RigSolver::new(&map, &self.skeleton).with_context(|| {
            format!(
                "{} does not fit {}",
                source.rig_map,
                self.skeleton_path.display()
            )
        })?;
        let held = source
            .hold
            .as_ref()
            .map(|spec| load_hold(root, spec).map(|documents| (spec, documents)))
            .transpose()?;
        let request = held
            .as_ref()
            .map(|(spec, (profile, frames))| hold_request(spec, profile, frames))
            .transpose()?;
        let clip = locomotion::bake(&profile, &solver, &source.bake, request.as_ref())
            .with_context(|| format!("baking from {}", source.profile))?;
        let name = clip.name.clone();
        Ok((clip, format!("{}#{name}", source.profile)))
    }
}

/// A held item's hold profile and frames, loaded and checked together.
fn load_hold(root: &Path, held: &LocomotionHold) -> Result<(HoldProfile, HoldFrames)> {
    let profile = hold::load_profile(root, &held.profile).map_err(|message| anyhow!(message))?;
    let frames = hold::load_frames(root, &held.frames).map_err(|message| anyhow!(message))?;
    if let Some(problem) = hold::check_grasps(&profile, &frames).first() {
        bail!("{} {}: {}", held.frames, problem.pointer, problem.message);
    }
    Ok((profile, frames))
}

fn hold_request<'a>(
    held: &LocomotionHold,
    profile: &'a HoldProfile,
    frames: &'a HoldFrames,
) -> Result<HoldRequest<'a>> {
    Ok(HoldRequest {
        profile,
        style: profile
            .style(&held.style)
            .with_context(|| format!("{} has no hold style {:?}", held.profile, held.style))?,
        item: frames
            .item(&held.item)
            .with_context(|| format!("{} has no item {:?}", held.frames, held.item))?,
        mode: held.mode,
        aim_degrees: held.aim_degrees,
    })
}

pub(crate) fn resolve(root: &Path, args: &RenderArgs, directory: &Path) -> Result<Posed> {
    let assets = assets(args);
    let rig = Rig::load(root, assets.clone(), args.skeleton.as_deref())?;
    let skeleton = &rig.skeleton;
    let default_pose = PoseArgs::default();
    let pose_args = args.pose.as_ref().unwrap_or(&default_pose);
    let (pose, mut extras, pose_report) = pose(root, &rig, pose_args)?;
    let world = skeleton.world(&pose);

    let mut pieces = Vec::new();
    let mut posed: Vec<(PathBuf, Vec<PosedPart>)> = Vec::new();
    let mut hidden = Vec::new();
    for (number, (asset, _)) in rig.assets.iter().enumerate() {
        let (parts, dropped) = rig.skin(number, &world)?;
        if !asset.hide_joints.is_empty() {
            hidden.push(json!({"asset": asset.path, "triangles_hidden": dropped}));
        }
        let meshes = parts.iter().map(PosedPart::to_mesh_part).collect();
        pieces.push(write(directory, &format!("posed-{number}"), meshes)?);
        posed.push((asset.path.clone(), parts));
    }
    let mut attachments = Vec::new();
    for attachment in &pose.attachments {
        let matrix = Skeleton::attachment_world(&pose, attachment, &world);
        let parts = static_model::read(root, &attachment.asset)?
            .parts
            .into_iter()
            .map(|part| transformed(part, matrix))
            .collect();
        extras.push(parts);
        attachments.push(json!({
            "name": attachment.name, "asset": attachment.asset,
            "position": matrix.w_axis.truncate().to_array(),
        }));
    }
    for (number, parts) in extras.into_iter().enumerate() {
        pieces.push(write(directory, &format!("extra-{number}"), parts)?);
    }

    let view_bounds = args
        .views
        .iter()
        .filter_map(|view| Some((view, view.focus_joint.as_ref()?)))
        .map(|(view, joint)| {
            Ok((
                view.name.clone(),
                joint_region(skeleton, &world, &posed, joint)?,
            ))
        })
        .collect::<Result<BTreeMap<_, _>>>()?;
    let clearance = match &args.clearance {
        Some(clearance) => Some(clearance_report(
            &posed,
            &clearance_pairs(clearance, &assets)?,
            clearance.gap.unwrap_or(DEFAULT_GAP),
        )),
        None => None,
    };
    let mut report = json!({
        "skeleton": rig.skeleton_path,
        "joints": skeleton.joints().len(),
        "pose": pose_report,
    });
    if !hidden.is_empty() {
        report["hidden"] = json!(hidden);
    }
    if !attachments.is_empty() {
        report["attachments"] = json!(attachments);
    }
    if !view_bounds.is_empty() {
        report["joint_views"] = json!(
            view_bounds
                .iter()
                .map(|(name, bounds)| json!({"view": name, "center": bounds.center(), "size": bounds.size()}))
                .collect::<Vec<_>>()
        );
    }
    if let Some(clearance) = clearance {
        report["clearance"] = clearance;
    }
    Ok(Posed {
        pieces,
        view_bounds,
        report,
    })
}

pub(super) fn load(root: &Path, path: &Path) -> Result<Model> {
    let full = resolve_project_path(root, path)?;
    Ok(Model::load(&full)?)
}

/// The pose, any extra geometry the pose source brings, and a report of where it came from.
fn pose(root: &Path, rig: &Rig, args: &PoseArgs) -> Result<(Pose, Vec<Vec<MeshPart>>, Value)> {
    let skeleton = &rig.skeleton;
    let time = args.time.unwrap_or(0.);
    let mut extras = Vec::new();
    let (mut pose, mut report) = match (&args.clip, &args.fit_preview) {
        (Some(source), _) => {
            let (clip, from) = rig.clip(root, source)?;
            let report = json!({"clip": clip.name, "from": from, "time": time,
                "duration": clip.duration, "in_place": args.in_place});
            (clip.sample(skeleton, time), report)
        }
        (None, Some(preview)) => {
            let path = resolve_project_path(root, preview)?;
            let model =
                StaticModel::read(&path).with_context(|| format!("Reading {}", path.display()))?;
            let posed: Vec<Vec<Vec3>> = model
                .parts
                .iter()
                .map(|part| {
                    part.positions
                        .iter()
                        .map(|p| Vec3::from_array(*p))
                        .collect()
                })
                .collect();
            let fitted = steelgum_model::fit::fit(&rig.skeleton_model, skeleton, &posed)?;
            extras.push(model.parts.into_iter().skip(fitted.parts_matched).collect());
            let report = json!({"fit_preview": preview, "fit": fitted.report});
            (fitted.pose, report)
        }
        (None, None) => (skeleton.rest_pose(), json!({"rest": true})),
    };
    if args.in_place {
        pose = pose.in_place();
    }
    if !args.joints.is_empty() {
        steelgum_model::pose::apply_overrides(skeleton, &mut pose, &args.joints)?;
        report["overrides"] = json!(args.joints.keys().collect::<Vec<_>>());
    }
    extras.retain(|parts: &Vec<MeshPart>| !parts.is_empty());
    Ok((pose, extras, report))
}

pub(super) fn transformed(mut part: MeshPart, matrix: Mat4) -> MeshPart {
    for position in &mut part.positions {
        *position = matrix
            .transform_point3(Vec3::from_array(*position))
            .to_array();
    }
    for normal in &mut part.normals {
        *normal = matrix
            .transform_vector3(Vec3::from_array(*normal))
            .try_normalize()
            .unwrap_or(Vec3::Y)
            .to_array();
    }
    for tangent in part.tangents.iter_mut().flatten() {
        let [x, y, z, _] = *tangent;
        let [x, y, z] = matrix
            .transform_vector3(Vec3::new(x, y, z))
            .try_normalize()
            .unwrap_or(Vec3::X)
            .to_array();
        tangent[..3].copy_from_slice(&[x, y, z]);
    }
    part
}

fn write(directory: &Path, stem: &str, parts: Vec<MeshPart>) -> Result<Piece> {
    let path = directory.join(format!("{stem}.json"));
    std::fs::write(&path, serde_json::to_vec(&PreviewModel::new(parts))?)
        .with_context(|| format!("Could not write {}", path.display()))?;
    Ok(Piece::Posed { path })
}

/// The box around the geometry `joint` and the joints below it move, or around the joints themselves.
pub(super) fn joint_region(
    skeleton: &Skeleton,
    world: &[Mat4],
    posed: &[(PathBuf, Vec<PosedPart>)],
    joint: &str,
) -> Result<Bounds> {
    let inside = steelgum_model::motion::below(skeleton, skeleton.require(joint)?);
    let joints = skeleton.joints();
    let names: BTreeSet<&str> = inside
        .iter()
        .map(|&index| joints[index].name.as_str())
        .collect();
    let mut region = Aabb::EMPTY;
    for (_, parts) in posed {
        for part in parts {
            for (vertex, point) in part.positions.iter().enumerate() {
                if part.joint(vertex).is_some_and(|name| names.contains(name)) {
                    region.include(*point);
                }
            }
        }
    }
    if region.is_empty() {
        for &index in &inside {
            let head = world[index].w_axis.truncate();
            region.include(head - Vec3::splat(BARE_JOINT * 0.5));
            region.include(head + Vec3::splat(BARE_JOINT * 0.5));
        }
    }
    if region.is_empty() {
        return Err(anyhow!("Joint {joint} has no position"));
    }
    Ok(Bounds {
        min: region.min.to_array(),
        max: region.max.to_array(),
    })
}

/// Each outer asset's vertices measured against an inner asset's surface.
fn clearance_report(posed: &[(PathBuf, Vec<PosedPart>)], pairs: &Pairs, gap: f32) -> Value {
    let mut surfaces: BTreeMap<usize, Surface> = BTreeMap::new();
    let mut reports = Vec::new();
    for (outer, inner) in pairs.resolve(posed.len()) {
        let surface = surfaces
            .entry(inner)
            .or_insert_with(|| Surface::new(&posed[inner].1));
        let report = measure(&posed[outer].1, surface, gap);
        reports.push(json!({"outer": posed[outer].0, "inner": posed[inner].0, "report": report}));
    }
    json!({"gap": gap, "pairs": reports})
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const FIXTURES: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../crates/steelgum-model/fixtures"
    );

    fn project() -> Result<tempfile::TempDir> {
        let folder = tempfile::tempdir()?;
        for name in ["column.glb", "sleeve.glb", "column.clip.json"] {
            std::fs::copy(Path::new(FIXTURES).join(name), folder.path().join(name))?;
        }
        Ok(folder)
    }

    fn render(root: &Path, value: Value) -> Result<Posed> {
        let args: RenderArgs = serde_json::from_value(value)?;
        super::super::request::validate(&args)?;
        resolve(root, &args, root)
    }

    fn positions(piece: &Piece) -> Vec<[f32; 3]> {
        let Piece::Posed { path } = piece else {
            panic!("posed pieces only")
        };
        let model = StaticModel::read(path).unwrap();
        model
            .parts
            .into_iter()
            .flat_map(|part| part.positions)
            .collect()
    }

    #[test]
    fn a_clip_poses_every_asset_and_its_attachment() -> Result<()> {
        let folder = project()?;
        let root = folder.path();
        let posed = render(
            root,
            json!({
                "assets": [{"path": "column.glb"}, {"path": "sleeve.glb"}],
                "pose": {"clip": {"file": "column.clip.json"}, "time": 1, "in_place": true},
                "views": [{"name": "head", "orbit": {"yaw_degrees": 0}, "focus_joint": "head"}],
                "clearance": {},
            }),
        )?;
        // Two assets and the clip's cap attachment.
        assert_eq!(posed.pieces.len(), 3);
        let column = positions(&posed.pieces[0]);
        let top = Vec3::from_array(column[24 + 1]);
        assert!((top - Vec3::new(-2., 1.1, -0.1)).length() < 1e-4, "{top}");
        let sleeve = positions(&posed.pieces[1]);
        assert!((Vec3::from_array(sleeve[5]) - Vec3::new(-0.5, 1.15, -0.15)).length() < 1e-4);

        // The head view frames the head's rings: x from −2 to −1, y around 1.
        let head = posed.view_bounds["head"];
        assert!(
            (head.min[0] + 2.).abs() < 1e-4 && (head.max[0] + 1.).abs() < 1e-4,
            "{head:?}"
        );
        assert!((head.center()[1] - 1.).abs() < 1e-4);
        let pairs = &posed.report["clearance"]["pairs"];
        assert_eq!(pairs[0]["outer"], "sleeve.glb");
        assert_eq!(posed.report["pose"]["clip"], "Bend");
        Ok(())
    }

    #[test]
    fn the_glb_animation_and_overrides_pose_a_single_asset() -> Result<()> {
        let folder = project()?;
        let root = folder.path();
        let posed = render(
            root,
            json!({
                "path": "column.glb",
                "pose": {"clip": {"animation": "Bend"}, "time": 1,
                         "joints": {"spine": {"euler_degrees": [0, 0, 0]}}},
                "views": [{"name": "front", "ortho": "front"}],
            }),
        )?;
        // The override straightens the spine again, so the top ring stands at y = 3.
        let top = positions(&posed.pieces[0])[25];
        assert!((Vec3::from_array(top) - Vec3::new(0.1, 3., -0.1)).length() < 1e-4);
        let unknown = render(
            root,
            json!({
                "path": "column.glb",
                "views": [{"name": "hand", "ortho": "front", "focus_joint": "hand_r"}],
            }),
        );
        assert!(unknown.err().unwrap().to_string().contains("\"hand_r\""));
        Ok(())
    }
}
