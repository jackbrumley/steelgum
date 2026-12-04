//! Motion analysis of a sampled clip, for any skeleton: where chosen joints
//! travel, when they touch the ground and how far they slide while they do.
//!
//! Joints are measured in world space with the clip's root motion applied,
//! because that is where a joint meets the ground. A joint is in contact
//! while its height above the ground is at most a threshold. Its slide is
//! the horizontal (X and Z) distance it travels while in contact, so a
//! planted joint that drifts shows as a number, not only in a picture.

use glam::Vec3;
use serde::Serialize;
use steelgum::animation::{Clip, Skeleton};

use crate::skinning::PosedPart;
use crate::{ModelError, Result};

/// Height above a joint's rest height that still counts as touching the
/// ground, when a contact names no threshold. Joints such as ankles sit
/// above the floor at rest, so the default allows for their rest height.
pub const CONTACT_MARGIN: f32 = 0.03;
/// Samples per second for contact and slide measurement, independent of
/// how many frames a viewer draws.
pub const ANALYSIS_FPS: f32 = 60.;

/// The height of the lowest vertex: where the ground is for these parts.
pub fn ground_height(parts: &[PosedPart]) -> Option<f32> {
    parts
        .iter()
        .flat_map(|part| part.positions.iter().map(|point| point.y))
        .reduce(f32::min)
}

/// Times from `from` to `to` inclusive, `fps` apart. The last step may be shorter.
pub fn steps(from: f32, to: f32, fps: f32) -> Vec<f32> {
    let count = ((to - from) * fps + 1e-3).floor().max(0.) as usize;
    let mut times: Vec<f32> = (0..=count).map(|step| from + step as f32 / fps).collect();
    if times.last().is_some_and(|last| to - last > 1e-4) {
        times.push(to);
    }
    times
}

/// World positions of chosen joints and of the root, sampled over a clip.
#[derive(Clone, Debug)]
pub struct Track {
    pub times: Vec<f32>,
    /// The root's world position: the clip's travel.
    pub roots: Vec<Vec3>,
    /// `joints[joint][frame]`, in the order the joints were asked for.
    pub joints: Vec<Vec<Vec3>>,
}

impl Track {
    /// Sample `clip` with root motion at `times`, recording the joints at `indices`.
    pub fn sample(skeleton: &Skeleton, clip: &Clip, indices: &[usize], times: &[f32]) -> Self {
        let mut roots = Vec::with_capacity(times.len());
        let mut joints = vec![Vec::with_capacity(times.len()); indices.len()];
        for &time in times {
            let pose = clip.sample(skeleton, time);
            roots.push(pose.root.translation);
            let world = skeleton.world(&pose);
            for (track, &index) in joints.iter_mut().zip(indices) {
                track.push(world[index].w_axis.truncate());
            }
        }
        Self {
            times: times.to_vec(),
            roots,
            joints,
        }
    }
}

/// One stretch of frames during which a joint stayed on the ground.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ContactInterval {
    /// Seconds.
    pub start: f64,
    pub end: f64,
    /// Horizontal metres travelled during the stretch.
    pub slide: f64,
}

/// How one joint meets the ground over a track.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ContactReport {
    pub joint: String,
    /// Metres above the ground that still count as contact.
    pub threshold: f64,
    /// Total horizontal metres travelled while in contact.
    pub slide: f64,
    /// Seconds in contact, summed over intervals.
    pub contact_seconds: f64,
    pub intervals: Vec<ContactInterval>,
}

/// Contact states per frame and the report for one joint's positions.
pub fn contacts(
    joint: &str,
    times: &[f32],
    positions: &[Vec3],
    ground: f32,
    threshold: f32,
) -> Result<(Vec<bool>, ContactReport)> {
    if times.len() != positions.len() {
        return Err(ModelError::invalid(format!(
            "{joint}: {} times but {} positions",
            times.len(),
            positions.len()
        )));
    }
    if !(threshold.is_finite() && threshold >= 0.) {
        return Err(ModelError::invalid(format!(
            "{joint}: the contact threshold must be a finite height, 0 or more"
        )));
    }
    let touching: Vec<bool> = positions
        .iter()
        .map(|point| point.y - ground <= threshold)
        .collect();
    let mut intervals = Vec::new();
    let mut frame = 0;
    while frame < times.len() {
        if !touching[frame] {
            frame += 1;
            continue;
        }
        let start = frame;
        let mut slide = 0.;
        while frame + 1 < times.len() && touching[frame + 1] {
            let step = positions[frame + 1] - positions[frame];
            slide += step.x.hypot(step.z);
            frame += 1;
        }
        intervals.push((times[start], times[frame], slide));
        frame += 1;
    }
    let report = ContactReport {
        joint: joint.to_owned(),
        threshold: round(threshold),
        slide: round(intervals.iter().map(|(_, _, slide)| slide).sum()),
        contact_seconds: round(intervals.iter().map(|(start, end, _)| end - start).sum()),
        intervals: intervals
            .into_iter()
            .map(|(start, end, slide)| ContactInterval {
                start: round(start),
                end: round(end),
                slide: round(slide),
            })
            .collect(),
    };
    Ok((touching, report))
}

/// Round to a tenth of a millimetre or millisecond, so reports stay short and stable.
pub fn round(value: f32) -> f64 {
    crate::math::round(value)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use steelgum::animation::ClipFile;

    use super::*;
    use crate::Model;
    use crate::skinning::rest;

    fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join(name)
    }

    #[test]
    fn steps_cover_both_ends() {
        assert_eq!(steps(0., 1., 4.), [0., 0.25, 0.5, 0.75, 1.]);
        assert_eq!(steps(0., 0.3, 4.), [0., 0.25, 0.3]);
        assert_eq!(steps(0.5, 0.5, 30.), [0.5]);
        assert_eq!(steps(0., 1., 60.).len(), 61);
    }

    #[test]
    fn a_planted_point_that_drifts_reports_its_slide() {
        let times = [0., 0.1, 0.2, 0.3, 0.4];
        let positions = [
            Vec3::new(0., 0.01, 0.),
            Vec3::new(0.03, 0.0, 0.04),
            Vec3::new(0.03, 0.2, 0.04),
            Vec3::new(1., 0.02, 0.),
            Vec3::new(1., 0.02, 0.),
        ];
        let (touching, report) = contacts("toe", &times, &positions, 0., 0.05).unwrap();
        assert_eq!(touching, [true, true, false, true, true]);
        assert_eq!(report.intervals.len(), 2);
        assert_eq!(report.intervals[0].slide, 0.05);
        assert_eq!(report.intervals[1].slide, 0.);
        assert_eq!(report.slide, 0.05);
        assert_eq!(report.contact_seconds, 0.2);
        assert!(contacts("toe", &times, &positions[..2], 0., 0.05).is_err());
        assert!(contacts("toe", &times, &positions, 0., -1.).is_err());
    }

    /// The fixture clip holds the column's hips on the floor for the first
    /// half second while the root travels 0.3 m, then lifts them.
    #[test]
    fn the_plant_fixture_slides_the_hips_a_known_distance() {
        let file = ClipFile::read(&fixture("plant.clip.json")).unwrap();
        let model = Model::load(&fixture("column.glb")).unwrap();
        let skeleton = model.skeleton().unwrap();
        file.validate(&skeleton).unwrap();
        let ground = ground_height(&rest(&model).unwrap()).unwrap();
        assert_eq!(ground, 0.);
        let hips = skeleton.require("hips").unwrap();
        let head = skeleton.require("head").unwrap();
        let times = steps(0., file.clip.duration, ANALYSIS_FPS);
        let track = Track::sample(&skeleton, &file.clip, &[hips, head], &times);
        assert!((track.roots.last().unwrap().z - 0.6).abs() < 1e-5);

        let (touching, report) =
            contacts("hips", &times, &track.joints[0], ground, CONTACT_MARGIN).unwrap();
        assert_eq!(report.intervals.len(), 1, "{report:?}");
        assert_eq!(report.intervals[0].start, 0.);
        assert_eq!(report.intervals[0].end, 0.5);
        assert_eq!(report.slide, 0.3);
        assert_eq!(touching.iter().filter(|touch| **touch).count(), 31);

        let (_, head) = contacts("head", &times, &track.joints[1], ground, CONTACT_MARGIN).unwrap();
        assert!(head.intervals.is_empty() && head.slide == 0.);
    }
}
