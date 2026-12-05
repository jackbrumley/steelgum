//! What an animation strip draws, worked out on the CPU without a renderer.
//!
//! The MCP server and the render process both build the same [`Plan`] from
//! the request, so posing, framing, overlays and the measurements in the
//! report all use the same geometry. Each frame is skinned when it is drawn
//! rather than kept, so long clips on detailed models stay within memory.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use glam::{Mat4, Vec3};
use serde_json::{Value, json};
use steelgum::animation::{Clip, Pose, Skeleton};
use steelgum::rendering::model::MeshPart;
use steelgum_model::Aabb;
use steelgum_model::motion::{
    ANALYSIS_FPS, CONTACT_MARGIN, Track, below, contacts, ground_height, lowest_on, steps,
};
use steelgum_model::skinning::PosedPart;

use super::super::camera::{self, Bounds};
use super::super::posed::{Rig, joint_region, transformed};
use super::overlay::{self, Overlay};
use super::request::{StripArgs, Travel, check_image_count, sample_times};
use steelgum_model::static_model;

/// One joint followed by an overlay, by name and skeleton index.
#[derive(Clone, Debug)]
pub(crate) struct Followed {
    pub(crate) name: String,
    pub(crate) index: usize,
}

/// A contact joint and the height above the ground that counts as touching it.
#[derive(Clone, Debug)]
pub(crate) struct Contact {
    pub(crate) joint: Followed,
    /// The joint and the joints below it, whose geometry gives its height,
    /// or empty when they move no geometry and the joint's own height is used.
    pub(crate) moves: BTreeSet<String>,
    pub(crate) threshold: f32,
}

pub(crate) struct Plan {
    rig: Rig,
    pub(crate) clip: Clip,
    pub(crate) clip_from: String,
    pub(crate) times: Vec<f32>,
    pub(crate) travel: Travel,
    /// Height of the lowest rest-pose vertex of every asset.
    pub(crate) ground: f32,
    pub(crate) trails: Vec<Followed>,
    pub(crate) contacts: Vec<Contact>,
    attachments: BTreeMap<PathBuf, Vec<MeshPart>>,
}

/// One time, posed for display.
pub(crate) struct Frame {
    /// Joint world matrices of the displayed pose.
    pub(crate) world: Vec<Mat4>,
    pub(crate) assets: Vec<(PathBuf, Vec<PosedPart>)>,
    pub(crate) attachments: Vec<MeshPart>,
    /// The root's position with root motion, whatever the travel.
    pub(crate) root: Vec3,
}

impl Frame {
    fn bounds(&self) -> Aabb {
        let mut bounds = Aabb::EMPTY;
        for (_, parts) in &self.assets {
            for part in parts {
                part.positions
                    .iter()
                    .for_each(|point| bounds.include(*point));
            }
        }
        for part in &self.attachments {
            for point in &part.positions {
                bounds.include(Vec3::from_array(*point));
            }
        }
        bounds
    }

    /// Everything to draw: the assets, then the attachments.
    pub(crate) fn mesh_parts(&self) -> Vec<MeshPart> {
        self.assets
            .iter()
            .flat_map(|(_, parts)| parts.iter().map(PosedPart::to_mesh_part))
            .chain(self.attachments.iter().cloned())
            .collect()
    }
}

/// Which of the optional decorations a frame draws. Trails and contacts
/// are drawn whenever the plan follows joints for them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shown {
    pub(crate) ground: bool,
    pub(crate) skeleton: bool,
}

/// One frame ready for the renderer: geometry, overlay lines and a camera per view.
pub(crate) struct Draw {
    pub(crate) time: f32,
    pub(crate) parts: Vec<MeshPart>,
    pub(crate) overlay: Overlay,
    pub(crate) cameras: Vec<(String, camera::Pose)>,
}

impl Plan {
    pub(crate) fn resolve(root: &Path, args: &StripArgs) -> Result<Self> {
        let rig = Rig::load(root, args.assets.clone(), args.skeleton.as_deref())?;
        let (clip, clip_from) = rig.clip(root, &args.clip)?;
        let times = sample_times(&args.times, clip.duration)?;
        check_image_count(args, times.len())?;
        let skeleton = &rig.skeleton;
        let rest = skeleton.world(&skeleton.rest_pose());
        let rest_parts = skin_all(&rig, &rest)?;
        let ground = ground_height(&rest_parts).context("The assets have no vertices")?;
        let follow = |name: &String| -> Result<Followed> {
            Ok(Followed {
                name: name.clone(),
                index: skeleton.require(name)?,
            })
        };
        let trails = args
            .overlays
            .trails
            .iter()
            .map(follow)
            .collect::<Result<Vec<_>>>()?;
        let contacts = match &args.overlays.contacts {
            Some(request) => request
                .joints
                .iter()
                .map(|name| {
                    let joint = follow(name)?;
                    let mut moves: BTreeSet<String> = below(skeleton, joint.index)
                        .into_iter()
                        .map(|index| skeleton.joints()[index].name.clone())
                        .collect();
                    if lowest_on(&rest_parts, &moves).is_none() {
                        moves.clear();
                    }
                    // A joint's own position sits above the floor at rest, so allow for that.
                    let rest_height = if moves.is_empty() {
                        (rest[joint.index].w_axis.y - ground).max(0.)
                    } else {
                        0.
                    };
                    let threshold = request.threshold.unwrap_or(rest_height + CONTACT_MARGIN);
                    Ok(Contact {
                        joint,
                        moves,
                        threshold,
                    })
                })
                .collect::<Result<Vec<_>>>()?,
            None => Vec::new(),
        };
        let mut attachments = BTreeMap::new();
        for track in &clip.attachments {
            if !attachments.contains_key(&track.asset) {
                attachments.insert(
                    track.asset.clone(),
                    static_model::read(root, &track.asset)?.parts,
                );
            }
        }
        Ok(Self {
            rig,
            clip,
            clip_from,
            times,
            travel: args.travel,
            ground,
            trails,
            contacts,
            attachments,
        })
    }

    pub(crate) fn skeleton(&self) -> &Skeleton {
        &self.rig.skeleton
    }

    pub(crate) fn skeleton_path(&self) -> &Path {
        &self.rig.skeleton_path
    }

    /// The pose with root motion, as the clip moves through the world.
    fn world_pose(&self, time: f32) -> Pose {
        self.clip.sample(self.skeleton(), time)
    }

    /// The pose as drawn: with root motion, or on the spot.
    fn display_pose(&self, time: f32, travel: Travel) -> Pose {
        let pose = self.world_pose(time);
        match travel {
            Travel::RootMotion => pose,
            Travel::InPlace | Travel::Treadmill => pose.in_place(),
        }
    }

    /// The assets posed at `time`, travelling as `travel` says. Strips use
    /// the request's travel; the Asset Studio switches it live.
    pub(crate) fn frame(&self, time: f32, travel: Travel) -> Result<Frame> {
        let skeleton = self.skeleton();
        let root = self.world_pose(time).root.translation;
        let pose = self.display_pose(time, travel);
        let world = skeleton.world(&pose);
        let assets = (0..self.rig.assets.len())
            .map(|index| {
                let (parts, _) = self.rig.skin(index, &world)?;
                Ok((self.rig.assets[index].0.path.clone(), parts))
            })
            .collect::<Result<Vec<_>>>()?;
        let mut attachments = Vec::new();
        for attachment in &pose.attachments {
            let matrix = Skeleton::attachment_world(&pose, attachment, &world);
            let parts = self
                .attachments
                .get(&attachment.asset)
                .with_context(|| format!("Attachment {} was not loaded", attachment.name))?;
            attachments.extend(parts.iter().cloned().map(|part| transformed(part, matrix)));
        }
        Ok(Frame {
            world,
            assets,
            attachments,
            root,
        })
    }

    /// The bounds of the frames at `times`, so a fixed camera keeps the whole motion in view.
    pub(crate) fn motion_bounds(&self, times: &[f32], travel: Travel) -> Result<Bounds> {
        let mut bounds = Aabb::EMPTY;
        for &time in times {
            bounds = bounds.union(self.frame(time, travel)?.bounds());
        }
        anyhow::ensure!(!bounds.is_empty(), "The posed assets have no vertices");
        Ok(Bounds {
            min: bounds.min.to_array(),
            max: bounds.max.to_array(),
        })
    }

    /// Times across the whole clip at the analysis rate.
    fn analysis_times(&self) -> Vec<f32> {
        steps(0., self.clip.duration, ANALYSIS_FPS)
    }

    /// Each trail joint's path over the whole clip, with root motion.
    pub(crate) fn trail_track(&self) -> Track {
        let indices: Vec<usize> = self.trails.iter().map(|trail| trail.index).collect();
        Track::sample(
            self.skeleton(),
            &self.clip,
            &indices,
            &self.analysis_times(),
        )
    }

    /// Each contact joint at `time` with root motion: its horizontal
    /// position, and as height the lowest point of the geometry it moves.
    fn contact_points(&self, time: f32) -> Result<Vec<Vec3>> {
        if self.contacts.is_empty() {
            return Ok(Vec::new());
        }
        let world = self.skeleton().world(&self.world_pose(time));
        let parts = if self
            .contacts
            .iter()
            .any(|contact| !contact.moves.is_empty())
        {
            skin_all(&self.rig, &world)?
        } else {
            Vec::new()
        };
        self.contacts
            .iter()
            .map(|contact| {
                let joint = world[contact.joint.index].w_axis.truncate();
                let height = if contact.moves.is_empty() {
                    joint.y
                } else {
                    // The rest pose showed geometry on these joints, so posed parts must have it too.
                    lowest_on(&parts, &contact.moves).with_context(|| {
                        format!(
                            "Joint {} moves no vertex at {time} s, though it does at rest",
                            contact.joint.name
                        )
                    })?
                };
                Ok(Vec3::new(joint.x, height, joint.z))
            })
            .collect()
    }

    /// Whether each contact joint touches the ground at `time`.
    pub(crate) fn touching(&self, time: f32) -> Result<Vec<bool>> {
        Ok(self
            .contact_points(time)?
            .iter()
            .zip(&self.contacts)
            .map(|(point, contact)| point.y - self.ground <= contact.threshold)
            .collect())
    }

    /// What `frame` draws besides the assets: the ground, when shown, and the
    /// skeleton, trail and contact overlays. `bounds` sizes the ground and
    /// the markers; `trails` is [`Plan::trail_track`]. Strips and the Asset
    /// Studio's live view both draw through this.
    pub(crate) fn decorate(
        &self,
        frame: &Frame,
        time: f32,
        travel: Travel,
        bounds: &Bounds,
        trails: &Track,
        shown: Shown,
    ) -> Result<(Option<MeshPart>, Overlay)> {
        let mut overlay = Overlay::default();
        let ground = shown.ground.then(|| {
            let scroll = match travel {
                Travel::Treadmill => -frame.root,
                _ => Vec3::ZERO,
            };
            overlay::ground(bounds, self.ground, scroll)
        });
        let scale = Vec3::from_array(bounds.size()).max_element().max(0.01);
        if shown.skeleton {
            overlay.skeleton(self.skeleton(), &frame.world, scale);
        }
        for (number, path) in trails.joints.iter().enumerate() {
            let points: Vec<Vec3> = match travel {
                Travel::RootMotion => path.clone(),
                // The body stays on the spot, so its joints trace their path relative to the root.
                Travel::InPlace => path
                    .iter()
                    .zip(&trails.roots)
                    .map(|(point, root)| *point - *root)
                    .collect(),
                // The ground moves under the body, and the path moves with the ground.
                Travel::Treadmill => path.iter().map(|point| *point - frame.root).collect(),
            };
            let here = frame.world[self.trails[number].index].w_axis.truncate();
            overlay.trail(number, &points, here, scale);
        }
        for (contact, touching) in self.contacts.iter().zip(self.touching(time)?) {
            let joint = frame.world[contact.joint.index].w_axis.truncate();
            overlay.contact(joint, self.ground, touching, scale);
        }
        Ok((ground, overlay))
    }

    /// Everything to render, frame by frame, with views of `aspect` width over height.
    pub(crate) fn draws<'a>(
        &'a self,
        args: &'a StripArgs,
        aspect: f32,
    ) -> Result<impl Iterator<Item = Result<Draw>> + 'a> {
        let bounds = self.motion_bounds(&self.times, self.travel)?;
        let trails = self.trail_track();
        let start = self.times.iter().copied().fold(f32::INFINITY, f32::min);
        let shown = Shown {
            ground: args.overlays.ground,
            skeleton: args.overlays.skeleton,
        };
        Ok(self.times.iter().map(move |&time| {
            let frame = self.frame(time, self.travel)?;
            let mut parts = frame.mesh_parts();
            let (ground, overlay) =
                self.decorate(&frame, time, self.travel, &bounds, &trails, shown)?;
            parts.extend(ground);
            let cameras = args
                .views
                .iter()
                .map(|view| {
                    let mut view = view.clone();
                    if let (Some(orbit), Some(rate)) =
                        (view.orbit.as_mut(), args.turntable_degrees_per_second)
                    {
                        orbit.yaw_degrees += rate * (time - start);
                    }
                    let (focus, fit) = match &view.focus_joint {
                        Some(joint) => {
                            let region =
                                joint_region(self.skeleton(), &frame.world, &frame.assets, joint)?;
                            (region.center(), region)
                        }
                        None => (view.focus.unwrap_or_else(|| bounds.center()), bounds),
                    };
                    Ok((view.name.clone(), camera::pose(&view, focus, &fit, aspect)))
                })
                .collect::<Result<Vec<_>>>()?;
            Ok(Draw {
                time,
                parts,
                overlay,
                cameras,
            })
        }))
    }

    /// The measurements an agent judges the motion by: per frame the root
    /// and contact states, and per contact joint its slide and intervals.
    pub(crate) fn report(&self) -> Result<Value> {
        let frames: Vec<Value> = self
            .times
            .iter()
            .map(|&time| {
                let root = self.world_pose(time).root.translation;
                let touching = self.touching(time)?;
                let states: serde_json::Map<String, Value> = self
                    .contacts
                    .iter()
                    .zip(touching)
                    .map(|(contact, touching)| (contact.joint.name.clone(), json!(touching)))
                    .collect();
                Ok(json!({
                    "time": round(time),
                    "root": root.to_array().map(round),
                    "contacts": states,
                }))
            })
            .collect::<Result<_>>()?;
        let times = self.analysis_times();
        let mut paths = vec![Vec::with_capacity(times.len()); self.contacts.len()];
        for &time in &times {
            for (path, point) in paths.iter_mut().zip(self.contact_points(time)?) {
                path.push(point);
            }
        }
        let contacts = self
            .contacts
            .iter()
            .zip(&paths)
            .map(|(contact, path)| {
                let (_, report) = contacts(
                    &contact.joint.name,
                    &times,
                    path,
                    self.ground,
                    contact.threshold,
                )?;
                let mut report = serde_json::to_value(report)?;
                report["height_from"] = json!(if contact.moves.is_empty() {
                    "joint"
                } else {
                    "geometry"
                });
                Ok(report)
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(json!({
            "clip": {"name": self.clip.name, "from": self.clip_from, "duration": self.clip.duration},
            "skeleton": self.skeleton_path(),
            "travel": self.travel_name(),
            "ground_height": round(self.ground),
            "frames": frames,
            "contacts": contacts,
            "analysis_fps": ANALYSIS_FPS,
        }))
    }

    fn travel_name(&self) -> &'static str {
        match self.travel {
            Travel::RootMotion => "root_motion",
            Travel::InPlace => "in_place",
            Travel::Treadmill => "treadmill",
        }
    }
}

/// Every asset skinned with `world`, as one list of parts.
fn skin_all(rig: &Rig, world: &[Mat4]) -> Result<Vec<PosedPart>> {
    let mut parts = Vec::new();
    for index in 0..rig.assets.len() {
        parts.extend(rig.skin(index, world)?.0);
    }
    Ok(parts)
}

fn round(value: f32) -> f64 {
    steelgum_model::motion::round(value)
}
