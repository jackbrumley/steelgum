//! Leaving joints out of a skinned mesh for one camera, such as the head
//! for a camera inside it. A runner draws the kept triangles as a twin of
//! the mesh that only that camera sees, and the full mesh for every other
//! camera and for shadows.

use std::collections::BTreeSet;

/// Joint indices a vertex is bound to and their weights, four per vertex,
/// as glTF skins store them.
pub struct Skin<'a> {
    pub joints: &'a [[u16; 4]],
    pub weights: &'a [[f32; 4]],
}

impl Skin<'_> {
    /// Whether the vertex is bound to `hidden` joints by at least
    /// `joint_weight` in all.
    pub fn hidden_vertex(&self, vertex: usize, hidden: &BTreeSet<u16>, joint_weight: f32) -> bool {
        let (Some(joints), Some(weights)) = (self.joints.get(vertex), self.weights.get(vertex))
        else {
            return false;
        };
        let bound: f32 = joints
            .iter()
            .zip(weights)
            .filter(|(joint, _)| hidden.contains(joint))
            .map(|(_, weight)| weight)
            .sum();
        bound >= joint_weight
    }

    /// The triangle list without every triangle that touches a hidden
    /// vertex. `indices` holds three vertex indices per triangle.
    pub fn kept_triangles(
        &self,
        indices: &[u32],
        hidden: &BTreeSet<u16>,
        joint_weight: f32,
    ) -> Vec<u32> {
        indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|triangle| {
                !triangle
                    .iter()
                    .any(|&vertex| self.hidden_vertex(vertex as usize, hidden, joint_weight))
            })
            .flatten()
            .copied()
            .collect()
    }
}

/// The skin's joint indices for the named joints. `joint_names` lists the
/// skin's joints in skin order. A name the skin lacks is reported, since a
/// typo would otherwise leave the head in view.
pub fn joint_indices(joint_names: &[&str], hidden: &[String]) -> Result<BTreeSet<u16>, String> {
    hidden
        .iter()
        .map(|name| {
            joint_names
                .iter()
                .position(|joint| joint == name)
                .and_then(|index| u16::try_from(index).ok())
                .ok_or_else(|| format!("the skin has no joint named {name:?}"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triangles_bound_to_hidden_joints_are_left_out() {
        // Vertex 0 and 1 belong to the body, 2 is half head, 3 all head.
        let joints = [[0, 0, 0, 0], [0, 0, 0, 0], [0, 1, 0, 0], [1, 0, 0, 0]];
        let weights = [
            [1., 0., 0., 0.],
            [1., 0., 0., 0.],
            [0.6, 0.4, 0., 0.],
            [1., 0., 0., 0.],
        ];
        let skin = Skin {
            joints: &joints,
            weights: &weights,
        };
        let head = joint_indices(&["spine", "head"], &["head".to_owned()]).expect("a head joint");
        let indices = [0, 1, 2, 0, 1, 3, 1, 0, 2];
        assert_eq!(
            skin.kept_triangles(&indices, &head, 0.5),
            [0, 1, 2, 1, 0, 2]
        );
        assert_eq!(skin.kept_triangles(&indices, &head, 0.3), Vec::<u32>::new());
    }

    #[test]
    fn an_unknown_joint_is_named() {
        let problem = joint_indices(&["spine"], &["head".to_owned()]).expect_err("no head");
        assert!(problem.contains("\"head\""), "{problem}");
    }
}
