//! Recover a pose from a mesh that was posed elsewhere.
//!
//! A game may export a posed, skinned mesh as a static preview model. Fitting
//! each joint's rigid motion to the vertices it mostly moves gives a pose on
//! the skeleton, so other assets on the same skeleton can take that pose.
//! Exporting a clip is the better path; fitting serves exports made before one.

use glam::{DMat3, DQuat, DVec3, Mat4, Vec3};
use serde::Serialize;
use steelgum::animation::{Pose, Skeleton, Transform};

use crate::load::Model;
use crate::math::{dominant_eigenvector, round};
use crate::skinning::skin;
use crate::{ModelError, Result};

/// A joint needs this many vertices to fit; tried with ever smaller shares of their weight.
const MIN_VERTICES: usize = 6;
const SHARES: [f32; 3] = [0.6, 0.35, 0.15];
/// A vertex weight above this on an unfitted joint means the fit cannot pose that vertex.
const USED_WEIGHT: f32 = 0.01;

/// A vertex's rest position, posed position and weights by skeleton joint.
type Sample = (Vec3, Vec3, Vec<(usize, f32)>);

#[derive(Clone, Debug)]
pub struct Fit {
    pub pose: Pose,
    /// How many of the posed parts the model's own meshes matched; the rest are extras.
    pub parts_matched: usize,
    pub report: FitReport,
}

#[derive(Clone, Debug, Serialize)]
pub struct FitReport {
    /// Joints with too few vertices to fit, held at rest under their parent.
    pub unfitted_joints: Vec<String>,
    /// Root-mean-square distance in metres between the posed mesh and the
    /// same mesh re-posed with the fitted pose.
    pub residual_rms: f64,
    pub residual_max: f64,
}

/// Fit a pose of `skeleton` to `posed`, whose first parts are `model`'s
/// primitives in node and primitive order with the same vertices.
pub fn fit(model: &Model, skeleton: &Skeleton, posed: &[Vec<Vec3>]) -> Result<Fit> {
    let rest_pose = skeleton.rest_pose();
    let rest_world = skeleton.world(&rest_pose);
    let rest_parts = skin(model, skeleton, &rest_world)?;
    if posed.len() < rest_parts.len() {
        return Err(ModelError::invalid(format!(
            "The posed model has {} parts; the asset has {} primitives",
            posed.len(),
            rest_parts.len()
        )));
    }
    for (number, (rest_part, posed_part)) in rest_parts.iter().zip(posed).enumerate() {
        if rest_part.positions.len() != posed_part.len() {
            return Err(ModelError::invalid(format!(
                "Posed part {number} has {} vertices; the asset's {} has {}. The posed model is not this asset",
                posed_part.len(),
                rest_part.label,
                rest_part.positions.len()
            )));
        }
    }

    let mut samples: Vec<Sample> = Vec::new();
    let mut part = 0;
    for node in &model.nodes {
        let Some(mesh) = node.mesh else { continue };
        for primitive in &model.meshes[mesh].primitives {
            if let (Some(skin), Some(joints), Some(weights)) =
                (node.skin, &primitive.joints, &primitive.weights)
            {
                let skin_joints: Vec<Option<usize>> = model.skins[skin]
                    .joints
                    .iter()
                    .map(|&joint| skeleton.joint(&model.nodes[joint].name))
                    .collect();
                for vertex in 0..primitive.positions.len() {
                    let total: f32 = weights[vertex].iter().sum();
                    let influences = joints[vertex]
                        .iter()
                        .zip(weights[vertex])
                        .filter(|(_, weight)| *weight > 0.)
                        .filter_map(|(&slot, weight)| {
                            skin_joints
                                .get(slot as usize)
                                .copied()
                                .flatten()
                                .map(|joint| (joint, weight / total))
                        })
                        .collect();
                    samples.push((
                        rest_parts[part].positions[vertex],
                        posed[part][vertex],
                        influences,
                    ));
                }
            }
            part += 1;
        }
    }

    let count = skeleton.joints().len();
    let mut motions: Vec<Option<Mat4>> = vec![None; count];
    for (joint, motion) in motions.iter_mut().enumerate() {
        let shares: Vec<f32> = samples
            .iter()
            .map(|(_, _, influences)| {
                influences
                    .iter()
                    .filter(|(index, _)| *index == joint)
                    .map(|(_, weight)| weight)
                    .sum()
            })
            .collect();
        let Some(least) = SHARES
            .into_iter()
            .find(|&least| shares.iter().filter(|&&share| share > least).count() >= MIN_VERTICES)
        else {
            continue;
        };
        let chosen: Vec<(Vec3, Vec3, f32)> = samples
            .iter()
            .zip(&shares)
            .filter(|(_, share)| **share > least)
            .map(|((rest, posed, _), share)| (*rest, *posed, share * share))
            .collect();
        *motion = Some(rigid(&chosen));
    }
    let unfitted: Vec<usize> = (0..count)
        .filter(|&joint| motions[joint].is_none())
        .collect();
    let blocking: Vec<&str> = unfitted
        .iter()
        .filter(|&&joint| {
            samples.iter().any(|(_, _, influences)| {
                influences
                    .iter()
                    .any(|(index, weight)| *index == joint && *weight > USED_WEIGHT)
            })
        })
        .map(|&joint| skeleton.joints()[joint].name.as_str())
        .collect();
    if !blocking.is_empty() {
        return Err(ModelError::invalid(format!(
            "Too few posed vertices to fit joints {}",
            blocking.join(", ")
        )));
    }

    // Fitted joints move rigidly from rest; the others hold their rest pose under their parent.
    let mut world: Vec<Mat4> = Vec::with_capacity(count);
    for (index, joint) in skeleton.joints().iter().enumerate() {
        world.push(match motions[index] {
            Some(motion) => motion * rest_world[index],
            None => {
                joint.parent.map_or(Mat4::IDENTITY, |parent| world[parent]) * joint.rest.matrix()
            }
        });
    }
    let pose = Pose {
        joints: skeleton.local_from_world(&world),
        root: Transform::IDENTITY,
        attachments: Vec::new(),
    };

    let refit = skin(model, skeleton, &skeleton.world(&pose))?;
    let (mut squared, mut worst, mut total) = (0., 0f32, 0);
    for (part, target) in refit.iter().zip(posed) {
        for (point, expected) in part.positions.iter().zip(target) {
            let distance = point.distance(*expected);
            squared += distance * distance;
            worst = worst.max(distance);
            total += 1;
        }
    }
    Ok(Fit {
        pose,
        parts_matched: rest_parts.len(),
        report: FitReport {
            unfitted_joints: unfitted
                .iter()
                .map(|&joint| skeleton.joints()[joint].name.clone())
                .collect(),
            residual_rms: round((squared / total.max(1) as f32).sqrt()),
            residual_max: round(worst),
        },
    })
}

/// The weighted rigid motion taking each rest point to its posed point (Horn's quaternion method).
pub(crate) fn rigid(points: &[(Vec3, Vec3, f32)]) -> Mat4 {
    let total: f64 = points.iter().map(|(_, _, weight)| f64::from(*weight)).sum();
    let centroid = |pick: fn(&(Vec3, Vec3, f32)) -> Vec3| {
        points
            .iter()
            .map(|point| pick(point).as_dvec3() * f64::from(point.2))
            .sum::<DVec3>()
            / total
    };
    let (from, to) = (centroid(|point| point.0), centroid(|point| point.1));
    let mut s = DMat3::ZERO;
    for (rest, posed, weight) in points {
        let (a, b) = (rest.as_dvec3() - from, posed.as_dvec3() - to);
        s += DMat3::from_cols(a * b.x, a * b.y, a * b.z) * f64::from(*weight);
    }
    // s.col(j)[i] is the sum of a_i * b_j.
    let m = |i: usize, j: usize| s.col(j)[i];
    let (xx, xy, xz) = (m(0, 0), m(0, 1), m(0, 2));
    let (yx, yy, yz) = (m(1, 0), m(1, 1), m(1, 2));
    let (zx, zy, zz) = (m(2, 0), m(2, 1), m(2, 2));
    let n = [
        [xx + yy + zz, yz - zy, zx - xz, xy - yx],
        [yz - zy, xx - yy - zz, xy + yx, zx + xz],
        [zx - xz, xy + yx, -xx + yy - zz, yz + zy],
        [xy - yx, zx + xz, yz + zy, -xx - yy + zz],
    ];
    let [w, x, y, z] = dominant_eigenvector(n);
    let rotation = DQuat::from_xyzw(x, y, z, w).normalize();
    let translation = to - rotation * from;
    Mat4::from_rotation_translation(rotation.as_quat(), translation.as_vec3())
}
