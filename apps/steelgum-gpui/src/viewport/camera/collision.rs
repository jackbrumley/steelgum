use glam::Vec3;

use super::View;

const CAMERA_CLEARANCE: f32 = 0.2;
const CONTACT_GAP: f32 = 0.001;

pub(super) fn resolve(view: &View, start: Vec3, end: Vec3) -> Vec3 {
    if start == end {
        return end;
    }
    let obstacles = view
        .scene()
        .objects()
        .iter()
        .filter(|object| view.displays_object(&object.id))
        .map(|object| {
            let center = Vec3::from_array(object.center);
            let half =
                Vec3::from_array(object.world_extent()) * 0.5 + Vec3::splat(CAMERA_CLEARANCE);
            (center - half, center + half)
        });
    slide(start, end, obstacles)
}

fn slide(
    mut position: Vec3,
    mut destination: Vec3,
    obstacles: impl Iterator<Item = (Vec3, Vec3)> + Clone,
) -> Vec3 {
    // Each contact removes one axis from the rest of the motion.
    for _ in 0..3 {
        let motion = destination - position;
        let hit = obstacles
            .clone()
            .filter_map(|(min, max)| enter_box(position, motion, min, max))
            .min_by(|(a, _), (b, _)| a.total_cmp(b));
        let Some((time, axis)) = hit else {
            return destination;
        };
        position += motion * (time - CONTACT_GAP / motion[axis].abs()).max(0.);
        destination[axis] = position[axis];
    }
    position
}

fn enter_box(start: Vec3, motion: Vec3, min: Vec3, max: Vec3) -> Option<(f32, usize)> {
    let mut entry = f32::NEG_INFINITY;
    let mut exit = f32::INFINITY;
    let mut hit_axis = 0;
    for axis in 0..3 {
        if motion[axis] == 0. {
            if start[axis] <= min[axis] || start[axis] >= max[axis] {
                return None;
            }
            continue;
        }
        let a = (min[axis] - start[axis]) / motion[axis];
        let b = (max[axis] - start[axis]) / motion[axis];
        if a.min(b) > entry {
            entry = a.min(b);
            hit_axis = axis;
        }
        exit = exit.min(a.max(b));
    }
    if exit <= entry || entry > 1. || exit <= 0. {
        return None;
    }
    if entry >= 0. {
        return Some((entry, hit_axis));
    }

    // When collision is enabled near a surface, allow the camera to slide
    // or back away. A camera already inside the object can still get out.
    let to_min = start - min;
    let to_max = max - start;
    let clearance = to_min.min(to_max);
    let axis = clearance.min_position();
    let moving_inward = if to_min[axis] <= to_max[axis] {
        motion[axis] > 0.
    } else {
        motion[axis] < 0.
    };
    (clearance[axis] <= CAMERA_CLEARANCE && moving_inward).then_some((0., axis))
}
