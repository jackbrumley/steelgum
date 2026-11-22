use bevy::prelude::*;
use bevy::shape::{Aabb3d, RayCast3d};

use super::{
    Orbit, View,
    camera::{camera_position, pick_ray, pointer_ray, project},
    gizmo::handle_position,
};
use crate::viewport::{TransformHandle, TransformPreview};

const CORNER_RADIUS: f32 = 10.;

pub(super) fn marker_width(active: Option<TransformHandle>, handle: TransformHandle) -> f32 {
    if active == Some(handle) { 0.22 } else { 0.16 }
}

pub(super) fn visible_corners(
    view: &View,
    orbit: Orbit,
    size: [u32; 2],
    object: TransformPreview,
) -> impl Iterator<Item = TransformHandle> {
    let top_down = view.top_down;
    let eye = camera_position(view, orbit, size) - Vec3::from_array(object.center);
    [-1, 1]
        .into_iter()
        .flat_map(move |x| {
            [-1, 0, 1]
                .into_iter()
                .filter(move |y| (*y == 0) == top_down)
                .flat_map(move |y| [-1, 1].map(move |z| [x, y, z]))
        })
        .filter(move |signs| {
            if top_down {
                return true;
            }
            let front_faces = (0..3)
                .filter(|&axis| eye[axis] * f32::from(signs[axis]) > object.size[axis] * 0.5)
                .count();
            front_faces > 0
        })
        .map(TransformHandle::Corner)
}

pub(super) fn hovered_corner(
    view: &View,
    orbit: Orbit,
    size: [u32; 2],
    pointer: Vec2,
    scale: f32,
    active: Option<TransformHandle>,
) -> Option<TransformHandle> {
    let object = view.selected_transform()?;
    let ray = pointer_ray(view, orbit, size, pointer)?;
    let depth = scene_depth(view, &ray);
    let projected: Vec<_> = visible_corners(view, orbit, size, object)
        .filter_map(|handle| {
            let center = handle_position(view, object, handle);
            let pixel = project(view, orbit, size, center)?;
            let bounds = Aabb3d::new(center, Vec3::splat(marker_width(active, handle) * 0.5));
            Some((handle, pixel, bounds))
        })
        .collect();

    // Match the drawn squares first, even when the pointer also lies on a face.
    let exact = projected
        .iter()
        .filter_map(|(handle, _, bounds)| Some((visible_hit(&ray, depth, bounds)?, *handle)))
        .min_by(|(a, _), (b, _)| a.total_cmp(b));
    if let Some((_, handle)) = exact {
        return Some(handle);
    }

    // Give small handles additional room without swallowing the middle of an edge.
    projected
        .iter()
        .filter_map(|(handle, pixel, bounds)| {
            let distance = pixel.distance(pointer);
            if distance > CORNER_RADIUS * scale {
                return None;
            }
            let nearest = projected
                .iter()
                .filter(|(other, _, _)| other != handle)
                .map(|(_, other, _)| pixel.distance(*other))
                .fold(f32::INFINITY, f32::min);
            if distance > nearest * 0.35 {
                return None;
            }
            let center_ray = pointer_ray(view, orbit, size, *pixel)?;
            visible_hit(&center_ray, scene_depth(view, &center_ray), bounds)?;
            Some((distance, *handle))
        })
        .min_by(|(a, _), (b, _)| a.total_cmp(b))
        .map(|(_, handle)| handle)
}

fn scene_depth(view: &View, ray: &RayCast3d) -> f32 {
    pick_ray(view, ray).map_or(f32::INFINITY, |(_, distance)| distance)
}

fn visible_hit(ray: &RayCast3d, depth: f32, bounds: &Aabb3d) -> Option<f32> {
    ray.aabb_intersection_at(bounds)
        .filter(|distance| *distance <= depth)
}
