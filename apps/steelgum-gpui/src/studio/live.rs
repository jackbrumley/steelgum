//! The Asset Studio's live subject: a look posed on the CPU for every frame
//! the editor's live view draws, with its ground and overlays.
//!
//! The editor loads a [`LiveSubject`] in the background whenever the look,
//! the clip or the followed joints change. The live viewport's render
//! thread then calls [`LiveSubject::frame`] for each frame it draws, so
//! posing, skinning and clearance colouring stay off the UI thread and a
//! newer frame simply replaces a slower one.
//!
//! Posing goes through the same code as `steelgum_render` and
//! `steelgum_animation_strip`: [`Rig`] binds every skinned asset to the
//! base skeleton by joint name, and a clip plays through the strip's
//! [`Plan`], whose decorations draw the ground, skeleton, trails and
//! contacts. Clearance uses `steelgum_model::clearance` with the default
//! pairs, every layer against the base.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, ensure};
use glam::{Mat4, Vec3};
use serde_json::{Value, json};
use steelgum::look::AssetLook;
use steelgum::rendering::model::MeshPart;
use steelgum_model::Aabb;
use steelgum_model::clearance::{Pairs, Surface, sign_radius};
use steelgum_model::motion::{Track, ground_height};
use steelgum_model::skinning::{PosedPart, rest};

use super::animation::overlay::{self, Overlay};
use super::animation::plan::{Frame, Plan, Shown};
use super::animation::request::{StripArgs, Travel, validate};
use super::camera::Bounds;
use super::posed::{Rig, load, transformed};
use super::posed_request::SkinnedAsset;
use steelgum_model::static_model;

mod clip;
pub(crate) mod orbit;
#[cfg(test)]
mod tests;

pub(crate) use clip::ClipChoice;

/// Clip times sampled to find the bounds of the whole motion.
const BOUNDS_SAMPLES: usize = 13;
/// Linear vertex colours for clearance: through the inner surface, and
/// outside it but nearer than the gap.
const THROUGH: [f32; 4] = [0.85, 0.03, 0.03, 1.];
const WITHIN_GAP: [f32; 4] = [0.95, 0.5, 0.02, 1.];

/// How the subject is posed.
enum Posing {
    /// A model without a skin, drawn as it is.
    Still(Vec<PosedPart>),
    /// Skinned assets on the base skeleton in its rest pose.
    Rest(Box<Rig>),
    /// Skinned assets playing a clip, with the trail joints' paths.
    Clip { plan: Box<Plan>, trails: Track },
}

/// A look attachment, ready to place on its joint every frame.
struct JointAttachment {
    joint: usize,
    offset: steelgum::look::LookOffset,
    parts: Vec<MeshPart>,
}

/// The joints a clip's trail and contact overlays follow.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Followed {
    pub(crate) trails: Vec<String>,
    pub(crate) contacts: Vec<String>,
}

/// What one frame shows besides the subject.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Staging {
    /// Seconds into the clip; ignored without one.
    pub(crate) time: f32,
    pub(crate) travel: Travel,
    pub(crate) ground: bool,
    pub(crate) skeleton: bool,
    /// A joint marked in the view, by skeleton index.
    pub(crate) joint: Option<usize>,
    /// Colour layer vertices through or within this many metres of the base.
    pub(crate) clearance: Option<f32>,
}

/// One frame for the renderer.
pub(crate) struct LiveFrame {
    pub(crate) parts: Vec<MeshPart>,
    pub(crate) overlay: Overlay,
}

/// The clip a subject plays, for display.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ClipInfo {
    pub(crate) name: String,
    pub(crate) from: String,
    pub(crate) duration: f32,
}

/// The posed assets and the look's attachments, before anything is measured.
struct Body {
    posing: Posing,
    attachments: Vec<JointAttachment>,
}

pub(crate) struct LiveSubject {
    body: Body,
    /// The project the look's files are in, where textures are read from.
    pub(crate) root: PathBuf,
    /// The project's file UUIDs, which name preview model textures.
    pub(crate) files: steelgum::identity::project_files::ProjectFiles,
    /// Height of the lowest rest-pose vertex, where the ground is drawn.
    pub(crate) ground: f32,
    /// Bounds of the whole motion with root motion, and on the spot.
    travelling: Bounds,
    in_place: Bounds,
    /// Joint names in skeleton order; empty without a skin.
    pub(crate) joints: Vec<String>,
    pub(crate) clip: Option<ClipInfo>,
}

impl LiveSubject {
    /// Load `look`, playing `clip` when one is given and following the
    /// `followed` joints with trail and contact overlays.
    pub(crate) fn load(
        root: &Path,
        look: &AssetLook,
        clip: Option<&ClipChoice>,
        followed: &Followed,
    ) -> Result<Self> {
        let base = load(root, &look.base)?;
        if base.skins.is_empty() {
            ensure!(
                look.layers.is_empty() && look.attachments.is_empty() && clip.is_none(),
                "{} has no skin, so no layer, attachment or clip can bind to it",
                look.base.display()
            );
            let parts = rest(&base).with_context(|| format!("Reading {}", look.base.display()))?;
            let body = Body {
                posing: Posing::Still(parts),
                attachments: Vec::new(),
            };
            return Self::measure(root, body, &look.base);
        }
        let posing = match clip {
            None => Posing::Rest(Box::new(Rig::load(
                root,
                skinned_assets(look),
                Some(look.base.as_path()),
            )?)),
            Some(clip) => {
                let args = strip_args(look, clip, followed)?;
                let plan = Plan::resolve(root, &args)?;
                let trails = plan.trail_track();
                Posing::Clip {
                    plan: Box::new(plan),
                    trails,
                }
            }
        };
        let skeleton = posing
            .skeleton()
            .context("A skinned base is posed on its skeleton")?;
        let attachments = look
            .attachments
            .iter()
            .map(|attachment| {
                let joint = skeleton
                    .require(&attachment.joint)
                    .with_context(|| format!("Attachment {}", attachment.id))?;
                Ok(JointAttachment {
                    joint,
                    offset: attachment.offset,
                    parts: static_model::read(root, &attachment.asset)
                        .with_context(|| format!("Attachment {}", attachment.id))?
                        .parts,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Self::measure(
            root,
            Body {
                posing,
                attachments,
            },
            &look.base,
        )
    }

    /// Measure the ground and the motion's bounds, which framing and the
    /// ground plane need before any frame is drawn.
    fn measure(root: &Path, body: Body, base: &Path) -> Result<Self> {
        let (ground, clip) = match &body.posing {
            Posing::Clip { plan, .. } => (
                plan.ground,
                Some(ClipInfo {
                    name: plan.clip.name.clone(),
                    from: plan.clip_from.clone(),
                    duration: plan.clip.duration,
                }),
            ),
            Posing::Still(_) | Posing::Rest(_) => {
                let rest = body.geometry(0., Travel::InPlace)?;
                let parts: Vec<PosedPart> = rest
                    .assets
                    .into_iter()
                    .flat_map(|(_, parts)| parts)
                    .collect();
                let ground = ground_height(&parts)
                    .with_context(|| format!("{} has no vertices", base.display()))?;
                (ground, None)
            }
        };
        let joints = match body.posing.skeleton() {
            Some(skeleton) => skeleton
                .joints()
                .iter()
                .map(|joint| joint.name.clone())
                .collect(),
            None => Vec::new(),
        };
        let times = sample_times(clip.as_ref());
        Ok(Self {
            travelling: body.motion_bounds(&times, Travel::RootMotion)?,
            in_place: body.motion_bounds(&times, Travel::InPlace)?,
            body,
            files: steelgum::identity::project_files::ProjectFiles::load(root)
                .context("Reading the project's file UUIDs")?,
            root: root.to_owned(),
            ground,
            joints,
            clip,
        })
    }

    /// The bounds of the whole motion as it travels.
    pub(crate) fn bounds(&self, travel: Travel) -> Bounds {
        match travel {
            Travel::RootMotion => self.travelling,
            Travel::InPlace | Travel::Treadmill => self.in_place,
        }
    }

    /// A joint's skeleton index by name.
    pub(crate) fn joint(&self, name: &str) -> Result<usize> {
        let skeleton = self
            .body
            .posing
            .skeleton()
            .context("The asset has no skin, so it has no joints")?;
        Ok(skeleton.require(name)?)
    }

    /// Pose, colour and decorate one frame.
    pub(crate) fn frame(&self, staging: &Staging) -> Result<LiveFrame> {
        let travel = staging.travel;
        let mut geometry = self.body.geometry(staging.time, travel)?;
        if let Some(gap) = staging.clearance {
            colour_clearance(&mut geometry.assets, gap);
        }
        let bounds = self.bounds(travel);
        let skeleton = self.body.posing.skeleton();
        let shown = Shown {
            ground: staging.ground,
            skeleton: staging.skeleton && skeleton.is_some(),
        };
        let (ground, mut overlay) = match &self.body.posing {
            Posing::Clip { plan, trails } => {
                plan.decorate(&geometry, staging.time, travel, &bounds, trails, shown)?
            }
            Posing::Rest(rig) => {
                let mut overlay = Overlay::default();
                if shown.skeleton {
                    overlay.skeleton(&rig.skeleton, &geometry.world, marker_scale(&bounds));
                }
                let ground = shown
                    .ground
                    .then(|| overlay::ground(&bounds, self.ground, Vec3::ZERO));
                (ground, overlay)
            }
            Posing::Still(_) => (
                shown
                    .ground
                    .then(|| overlay::ground(&bounds, self.ground, Vec3::ZERO)),
                Overlay::default(),
            ),
        };
        if let (Some(joint), Some(skeleton)) = (staging.joint, skeleton) {
            ensure!(
                joint < skeleton.joints().len(),
                "Joint {joint} is not in the skeleton"
            );
            overlay.highlight(skeleton, &geometry.world, joint, marker_scale(&bounds));
        }
        let mut parts = geometry.mesh_parts();
        parts.extend(ground);
        Ok(LiveFrame { parts, overlay })
    }
}

impl Posing {
    fn skeleton(&self) -> Option<&steelgum::animation::Skeleton> {
        match self {
            Self::Still(_) => None,
            Self::Rest(rig) => Some(&rig.skeleton),
            Self::Clip { plan, .. } => Some(plan.skeleton()),
        }
    }
}

impl Body {
    fn motion_bounds(&self, times: &[f32], travel: Travel) -> Result<Bounds> {
        let mut bounds = Aabb::EMPTY;
        for &time in times {
            let geometry = self.geometry(time, travel)?;
            for (_, parts) in &geometry.assets {
                for point in parts.iter().flat_map(|part| &part.positions) {
                    bounds.include(*point);
                }
            }
            for point in geometry.attachments.iter().flat_map(|part| &part.positions) {
                bounds.include(Vec3::from_array(*point));
            }
        }
        ensure!(!bounds.is_empty(), "The look has no vertices");
        Ok(Bounds {
            min: bounds.min.to_array(),
            max: bounds.max.to_array(),
        })
    }

    /// Every asset posed at `time`, and the clip's and look's attachments placed.
    fn geometry(&self, time: f32, travel: Travel) -> Result<Frame> {
        let mut frame = match &self.posing {
            Posing::Still(parts) => Frame {
                world: Vec::new(),
                assets: vec![(PathBuf::new(), parts.clone())],
                attachments: Vec::new(),
                root: Vec3::ZERO,
            },
            Posing::Rest(rig) => {
                let world = rig.skeleton.world(&rig.skeleton.rest_pose());
                let assets = (0..rig.assets.len())
                    .map(|index| Ok((rig.assets[index].0.path.clone(), rig.skin(index, &world)?.0)))
                    .collect::<Result<Vec<_>>>()?;
                Frame {
                    world,
                    assets,
                    attachments: Vec::new(),
                    root: Vec3::ZERO,
                }
            }
            Posing::Clip { plan, .. } => plan.frame(time, travel)?,
        };
        for attachment in &self.attachments {
            let matrix: Mat4 = attachment.offset.world(frame.world[attachment.joint]);
            frame.attachments.extend(
                attachment
                    .parts
                    .iter()
                    .cloned()
                    .map(|part| transformed(part, matrix)),
            );
        }
        Ok(frame)
    }
}

/// Clip times across the whole clip, or the rest pose alone.
fn sample_times(clip: Option<&ClipInfo>) -> Vec<f32> {
    match clip {
        Some(clip) if clip.duration > 0. => (0..BOUNDS_SAMPLES)
            .map(|index| clip.duration * index as f32 / (BOUNDS_SAMPLES - 1) as f32)
            .collect(),
        _ => vec![0.],
    }
}

/// The subject's size, so markers suit any model.
fn marker_scale(bounds: &Bounds) -> f32 {
    Vec3::from_array(bounds.size()).max_element().max(0.01)
}

/// The base and its layers as posed assets: the base first, whose skin is the skeleton.
fn skinned_assets(look: &AssetLook) -> Vec<SkinnedAsset> {
    std::iter::once(SkinnedAsset {
        path: look.base.clone(),
        hide_joints: look.hide_joints.clone(),
    })
    .chain(look.layers.iter().map(|layer| SkinnedAsset {
        path: layer.path.clone(),
        hide_joints: layer.hide_joints.clone(),
    }))
    .collect()
}

/// The strip request whose plan plays `clip` on the look, checked as the MCP tool checks it.
fn strip_args(look: &AssetLook, clip: &ClipChoice, followed: &Followed) -> Result<StripArgs> {
    let assets: Vec<Value> = skinned_assets(look)
        .into_iter()
        .map(|asset| json!({"path": asset.path, "hide_joints": asset.hide_joints}))
        .collect();
    let mut overlays = json!({"trails": followed.trails});
    if !followed.contacts.is_empty() {
        overlays["contacts"] = json!({"joints": followed.contacts});
    }
    let args: StripArgs = serde_json::from_value(json!({
        "assets": assets,
        "skeleton": look.base,
        "clip": clip.request(),
        // The live view samples any time; the plan needs only its bounds' ends.
        "times": {"count": 2},
        "views": [{"name": "live", "orbit": {"yaw_degrees": 0}}],
        "overlays": overlays,
    }))
    .context("The look could not be turned into a clip request")?;
    validate(&args)?;
    Ok(args)
}

/// Colour each layer's vertices that pass through the base, or come within
/// `gap` metres of it, using the default clearance pairs.
fn colour_clearance(assets: &mut [(PathBuf, Vec<PosedPart>)], gap: f32) {
    let radius = sign_radius(gap);
    let mut surfaces: BTreeMap<usize, Surface> = BTreeMap::new();
    let mut marks: Vec<(usize, usize, usize, [f32; 4])> = Vec::new();
    for (outer, inner) in Pairs::First.resolve(assets.len()) {
        let surface = surfaces
            .entry(inner)
            .or_insert_with(|| Surface::new(&assets[inner].1));
        for (part_index, part) in assets[outer].1.iter().enumerate() {
            for (vertex, point) in part.positions.iter().enumerate() {
                let Some(measured) = surface.distance(*point, radius) else {
                    continue;
                };
                let colour = if measured.distance < 0. {
                    THROUGH
                } else if measured.distance < gap {
                    WITHIN_GAP
                } else {
                    continue;
                };
                marks.push((outer, part_index, vertex, colour));
            }
        }
    }
    for (outer, part, vertex, colour) in marks {
        let current = &mut assets[outer].1[part].colors[vertex];
        // A vertex through one surface stays marked through.
        if *current != THROUGH {
            *current = colour;
        }
    }
}
