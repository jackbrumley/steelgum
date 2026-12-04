use bevy::camera::ScalingMode;
use bevy::prelude::*;
use bevy::shape::RayCast3d;
use gpui_interop::SurfacePoint;

use super::{ReviewCamera, View};
use crate::viewport::camera::Orbit;
use crate::viewport::camera::{CameraFrame, Lens};
pub(super) use crate::viewport::camera::{camera_position, project, world_pose};

pub(super) fn update_camera(world: &mut World, frame: CameraFrame, size: [u32; 2]) {
    let [width, height] = size;
    let transform = Transform::from_translation(frame.position).with_rotation(frame.orientation);
    let camera_projection = match frame.lens {
        Lens::Perspective { vertical_fov } => Projection::Perspective(PerspectiveProjection {
            fov: vertical_fov,
            near: frame.near,
            far: frame.far,
            ..default()
        }),
        Lens::Orthographic { height } => Projection::Orthographic(OrthographicProjection {
            near: frame.near,
            far: frame.far,
            scaling_mode: ScalingMode::FixedVertical {
                viewport_height: height,
            },
            ..OrthographicProjection::default_3d()
        }),
    };
    let mut cameras =
        world.query_filtered::<(&mut Transform, &mut Projection), With<ReviewCamera>>();
    for (mut camera, mut projection) in cameras.iter_mut(world) {
        *camera = transform;
        *projection = camera_projection.clone();
        projection.update(width as f32, height as f32);
    }
}

pub(super) fn pick_object(
    view: &View,
    orbit: Orbit,
    size: [u32; 2],
    position: SurfacePoint,
) -> Option<&str> {
    pick_surface(view, orbit, size, position).map(|(id, _)| id)
}

pub(super) fn pick_surface(
    view: &View,
    orbit: Orbit,
    size: [u32; 2],
    position: SurfacePoint,
) -> Option<(&str, Vec3)> {
    crate::viewport::camera::pick_surface(view, orbit, size, Vec2::new(position.x, position.y))
}

pub(super) fn pointer_ray(
    view: &View,
    orbit: Orbit,
    size: [u32; 2],
    pixel: Vec2,
) -> Option<RayCast3d> {
    let (near, direction) = CameraFrame::from_view(view, orbit, size).ray(size, pixel)?;
    Some(RayCast3d::new(near, Dir3::new(direction).ok()?, f32::MAX))
}

pub(super) fn pick_ray<'a>(view: &'a View, ray: &RayCast3d) -> Option<(&'a str, f32)> {
    crate::viewport::camera::pick_ray(view, ray.origin.into(), (*ray.direction).into())
}
