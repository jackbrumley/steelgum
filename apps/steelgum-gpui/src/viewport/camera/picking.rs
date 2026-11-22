use glam::{Vec2, Vec3};

use super::{CameraFrame, Orbit, View};

pub(in crate::viewport) fn pick_surface(
    view: &View,
    orbit: Orbit,
    size: [u32; 2],
    pixel: Vec2,
) -> Option<(&str, Vec3)> {
    let ray = CameraFrame::from_view(view, orbit, size);
    let (origin, direction) = ray.ray(size, pixel)?;
    let (id, distance) = pick_ray(view, origin, direction)?;
    Some((id, origin + direction * distance))
}

pub(in crate::viewport) fn pick_ray(
    view: &View,
    origin: Vec3,
    direction: Vec3,
) -> Option<(&str, f32)> {
    view.scene()
        .objects()
        .iter()
        .filter(|object| view.displays_object(&object.id))
        .filter_map(|object| {
            // Test the ray in the box's own frame, where a rotated box is axis-aligned.
            // The rotation keeps lengths, so the distance is the same in both frames.
            let local_origin = Vec3::from_array(object.to_local(origin.to_array()));
            let local_direction = Vec3::from_array(object.direction_to_local(direction.to_array()));
            let half = Vec3::from_array(object.size) * 0.5;
            let distance = intersection(local_origin, local_direction, -half, half)?;
            Some((object.id.as_str(), distance))
        })
        .min_by(|(_, left), (_, right)| left.total_cmp(right))
}

fn intersection(origin: Vec3, direction: Vec3, min: Vec3, max: Vec3) -> Option<f32> {
    let mut entry = 0_f32;
    let mut exit = f32::MAX;
    for axis in 0..3 {
        if direction[axis] == 0. {
            if !(min[axis]..=max[axis]).contains(&origin[axis]) {
                return None;
            }
            continue;
        }
        let a = (min[axis] - origin[axis]) / direction[axis];
        let b = (max[axis] - origin[axis]) / direction[axis];
        entry = entry.max(a.min(b));
        exit = exit.min(a.max(b));
        if entry > exit {
            return None;
        }
    }
    Some(entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_rays_parallel_to_box_faces() {
        let min = Vec3::splat(-1.);
        let max = Vec3::splat(1.);
        assert_eq!(
            intersection(Vec3::new(1., 3., 0.), Vec3::NEG_Y, min, max),
            Some(2.)
        );
        assert_eq!(
            intersection(Vec3::new(2., 3., 0.), Vec3::NEG_Y, min, max),
            None
        );
        assert_eq!(intersection(Vec3::ZERO, Vec3::X, min, max), Some(0.));
    }
}
