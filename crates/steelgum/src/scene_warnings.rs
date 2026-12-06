use crate::{Scene, SceneObject};

impl Scene {
    /// Pairs of authored objects with outward-facing box faces that share an area
    /// on the same plane, within the precision of the authored coordinates.
    /// These pairs can cause z-fighting. Face-to-face and edge-to-edge joins
    /// are valid and do not appear in the list.
    pub fn coplanar_overlaps(&self) -> impl ExactSizeIterator<Item = [&SceneObject; 2]> {
        self.coplanar_overlaps
            .get_or_init(|| {
                // Faces of a rotated box are off the world axes, so this
                // axis-aligned check leaves rotated boxes out.
                let bounds: Vec<_> = self
                    .objects()
                    .iter()
                    .map(|object| (!object.is_rotated()).then(|| box_bounds(object)))
                    .collect();
                let mut overlaps = Vec::new();
                fn present(
                    (index, bounds): (usize, &Option<[AxisBounds; 3]>),
                ) -> Option<(usize, &[AxisBounds; 3])> {
                    bounds.as_ref().map(|bounds| (index, bounds))
                }
                for (index, left) in bounds.iter().enumerate().filter_map(present) {
                    for (right_index, right) in bounds
                        .iter()
                        .enumerate()
                        .skip(index + 1)
                        .filter_map(present)
                    {
                        let faces = shared_faces(left, right);
                        if faces.is_empty() {
                            continue;
                        }
                        // Any other drawn box can cover the shared face, solid or not.
                        let supports: Vec<_> = bounds
                            .iter()
                            .enumerate()
                            .filter_map(present)
                            .filter(|(other, _)| *other != index && *other != right_index)
                            .map(|(_, bounds)| bounds)
                            .collect();
                        let visible = faces
                            .into_iter()
                            .any(|face| !resting_face_hidden(face, left, right, &supports));
                        if visible {
                            overlaps.push([index, right_index]);
                        }
                    }
                }
                overlaps
            })
            .iter()
            .map(|pair| pair.map(|index| &self.objects()[index]))
    }

    /// Coplanar pairs where both objects are drawn in play. Objects the game
    /// never renders, such as editor-only markers, cannot flicker in play.
    pub fn rendered_coplanar_overlaps<'a>(
        &'a self,
        hidden: impl Fn(crate::identity::Uuid) -> bool + 'a,
    ) -> impl Iterator<Item = [&'a SceneObject; 2]> + 'a {
        self.coplanar_overlaps()
            .filter(move |pair| pair.iter().all(|object| !hidden(object.uuid)))
    }
}

struct AxisBounds {
    low: f64,
    high: f64,
    rounding: f64,
}

fn box_bounds(object: &SceneObject) -> [AxisBounds; 3] {
    std::array::from_fn(|axis| {
        let center = f64::from(object.center[axis]);
        let half = f64::from(object.size[axis]) / 2.;
        AxisBounds {
            low: center - half,
            high: center + half,
            // The two authored inputs were rounded independently to f32.
            rounding: (center.abs() + half) * f64::from(f32::EPSILON) / 2.,
        }
    })
}

/// A face on one axis: `high` is the face whose outward normal points along +axis.
#[derive(Clone, Copy)]
struct Face {
    axis: usize,
    high: bool,
}

/// The faces of two overlapping boxes that lie on the same plane with the same
/// outward normal. Opposing faces can meet at an internal join without
/// competing for the same rendered pixels, so they are not listed.
fn shared_faces(left: &[AxisBounds; 3], right: &[AxisBounds; 3]) -> Vec<Face> {
    let mut faces = Vec::new();
    for (axis, (a, b)) in left.iter().zip(right).enumerate() {
        let tolerance = a.rounding + b.rounding;
        if a.high.min(b.high) - a.low.max(b.low) <= tolerance {
            return Vec::new();
        }
        if (a.low - b.low).abs() <= tolerance {
            faces.push(Face { axis, high: false });
        }
        if (a.high - b.high).abs() <= tolerance {
            faces.push(Face { axis, high: true });
        }
    }
    faces
}

/// Bottom faces that rest on another box's top face over the whole shared
/// area point into that box, so they cannot be seen or flicker.
fn resting_face_hidden(
    face: Face,
    left: &[AxisBounds; 3],
    right: &[AxisBounds; 3],
    supports: &[&[AxisBounds; 3]],
) -> bool {
    const UP: usize = 1;
    if face.axis != UP || face.high {
        return false;
    }
    let plane = left[UP].low;
    supports.iter().any(|support| {
        let tolerance = support[UP].rounding + left[UP].rounding + right[UP].rounding;
        (support[UP].high - plane).abs() <= tolerance
            && [0, 2].into_iter().all(|axis| {
                let low = left[axis].low.max(right[axis].low);
                let high = left[axis].high.min(right[axis].high);
                support[axis].low <= low + tolerance && support[axis].high >= high - tolerance
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(center: [f32; 3], size: [f32; 3]) -> Scene {
        let source = serde_json::json!({
            "version": 1,
            "objects": [
                {"id": "north", "center": [0, 1.6, -6], "size": [12.3, 3.2, 0.3], "color": [10, 20, 30], "solid": true},
                {"id": "west", "center": center, "size": size, "color": [40, 50, 60], "solid": false}
            ]
        });
        crate::scene_fixture::load(&source.to_string()).unwrap()
    }

    #[test]
    fn flags_overlapping_room_corners_and_identical_boxes_once_per_pair() {
        for scene in [
            pair([-6., 1.6, 0.], [0.3, 3.2, 12.]),
            pair([0., 1.6, -6.], [12.3, 3.2, 0.3]),
        ] {
            let mut overlaps = scene.coplanar_overlaps();
            assert_eq!(overlaps.len(), 1);
            assert_eq!(
                overlaps.next().unwrap().map(|object| object.id.as_str()),
                ["north", "west"]
            );
        }
    }

    #[test]
    fn allows_flush_joins_and_intersections_without_coplanar_faces() {
        for scene in [
            pair([-6., 1.6, 0.], [0.3, 3.2, 11.7]),
            pair([0., 1.6, -5.7], [12.3, 3.2, 0.3]),
            pair([0., 1.5, -6.1], [8., 3.2, 0.3]),
            pair([0., 1.6, 0.], [12.3, 3.2, 0.3]),
        ] {
            assert!(scene.coplanar_overlaps().next().is_none());
        }
    }

    #[test]
    fn bottoms_resting_on_a_solid_floor_cannot_flicker_but_tops_can() {
        let scene = |pad_height: f32| {
            crate::scene_fixture::load(
                &serde_json::json!({
                    "version": 1,
                    "objects": [
                        {"id": "floor", "center": [0, -0.5, 0], "size": [40, 1, 40], "color": [1, 1, 1], "solid": false},
                        {"id": "pad", "center": [0, pad_height / 2., 0], "size": [4, pad_height, 4], "color": [2, 2, 2], "solid": false},
                        {"id": "stripe", "center": [1, 0.01, 0], "size": [4, 0.02, 0.2], "color": [3, 3, 3], "solid": false}
                    ]
                })
                .to_string(),
            )
            .unwrap()
        };
        // The pad and stripe share only the floor plane, facing down into the floor.
        assert_eq!(scene(0.05).coplanar_overlaps().len(), 0);
        // With equal heights their top faces also coincide, which can flicker.
        assert_eq!(scene(0.02).coplanar_overlaps().len(), 1);
    }

    #[test]
    fn hidden_objects_cannot_flicker_in_play() {
        let scene = pair([-6., 1.6, 0.], [0.3, 3.2, 12.]);
        assert_eq!(scene.rendered_coplanar_overlaps(|_| false).count(), 1);
        assert_eq!(
            scene
                .rendered_coplanar_overlaps(|uuid| Some(uuid) == scene.uuid_of("west"))
                .count(),
            0
        );
    }
}
