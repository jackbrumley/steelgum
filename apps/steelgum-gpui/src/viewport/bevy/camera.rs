use bevy::camera::{CameraProjection, ScalingMode, SubCameraView};
use bevy::math::Vec3A;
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
    let camera_projection = Projection::custom(ShiftedProjection {
        inner: camera_projection,
        shift: frame.shift,
    });
    let mut cameras =
        world.query_filtered::<(&mut Transform, &mut Projection), With<ReviewCamera>>();
    for (mut camera, mut projection) in cameras.iter_mut(world) {
        *camera = transform;
        *projection = camera_projection.clone();
        projection.update(width as f32, height as f32);
    }
}

/// A projection whose image slides sideways by [`CameraFrame::shift`], so
/// Bevy draws and culls with the same matrix as
/// [`CameraFrame::clip_from_world`], which picking and overlays use.
#[derive(Clone, Debug)]
struct ShiftedProjection {
    inner: Projection,
    shift: f32,
}

impl ShiftedProjection {
    fn slide(&self) -> Mat4 {
        Mat4::from_translation(Vec3::new(self.shift, 0., 0.))
    }
}

impl CameraProjection for ShiftedProjection {
    fn get_clip_from_view(&self) -> Mat4 {
        self.slide() * self.inner.get_clip_from_view()
    }

    fn get_clip_from_view_for_sub(&self, sub_view: &SubCameraView) -> Mat4 {
        self.slide() * self.inner.get_clip_from_view_for_sub(sub_view)
    }

    fn update(&mut self, width: f32, height: f32) {
        self.inner.update(width, height);
    }

    fn far(&self) -> f32 {
        self.inner.far()
    }

    /// The inner frustum's corners moved across by the slide: the image
    /// shows what lay `-shift` of the way further right in device space.
    fn get_frustum_corners(&self, z_near: f32, z_far: f32) -> [Vec3A; 8] {
        let mut corners = self.inner.get_frustum_corners(z_near, z_far);
        // Each plane lists bottom right, top right, top left, bottom left.
        for plane in corners.chunks_mut(4) {
            let half_width = (plane[0].x - plane[3].x) * 0.5;
            for corner in plane {
                corner.x -= self.shift * half_width;
            }
        }
        corners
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
