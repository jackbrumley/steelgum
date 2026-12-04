//! Steelgum camera geometry shared by viewport backends.
use glam::{
    Mat4, Quat, Vec2, Vec3,
    camera::rh::{proj::directx, view::look_at_mat4},
};

use super::View;
use crate::settings::InspectionZoom;

mod collision;
mod framing;

const DEFAULT_FOV: f32 = std::f32::consts::FRAC_PI_4;
const DEFAULT_DISTANCE: f32 = 17.;
/// Closest 2D map zoom, as a share of the framed view height.
const MAP_ZOOM_IN: f32 = 0.45;
/// Farthest 2D map zoom. The framed height can be as small as a focused
/// object, so this is large enough to show a map several kilometres across.
const MAP_ZOOM_OUT: f32 = 400.;

#[derive(Clone, Copy, PartialEq)]
pub(in crate::viewport) struct Inspection {
    zoom: InspectionZoom,
    viewport_point: Vec2,
}

impl Inspection {
    pub(in crate::viewport) fn at_cursor(
        zoom: InspectionZoom,
        pixel: Vec2,
        size: [u32; 2],
    ) -> Self {
        let [width, height] = size.map(|dimension| dimension as f32);
        Self {
            zoom,
            viewport_point: Vec2::new(2. * pixel.x / width - 1., 1. - 2. * pixel.y / height)
                .clamp(Vec2::splat(-1.), Vec2::ONE),
        }
    }

    /// Turn toward the cursor, given the image's `shift` (see [`CameraFrame::shift`]).
    fn aim(self, orientation: Quat, size: [u32; 2], shift: f32) -> Quat {
        let aspect = size[0] as f32 / size[1] as f32;
        let point = self.viewport_point - Vec2::new(shift, 0.);
        let offset = point * Vec2::new(aspect, 1.) * perspective_tangent(DEFAULT_FOV);
        let direction = offset.extend(-1.).normalize();
        orientation * Quat::from_rotation_arc(Vec3::NEG_Z, direction)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(in crate::viewport) struct Orbit {
    yaw: f32,
    pitch: f32,
    map_zoom: f32,
    inspection_zoom: Option<Inspection>,
    pan: Vec3,
    map_pan: Vec3,
    scene_frame: Option<(Vec3, f32)>,
    start_pivot: Option<Vec3>,
}

impl Default for Orbit {
    fn default() -> Self {
        Self {
            yaw: 0.57,
            pitch: 0.78,
            map_zoom: 1.0,
            inspection_zoom: None,
            pan: Vec3::ZERO,
            map_pan: Vec3::ZERO,
            scene_frame: None,
            start_pivot: None,
        }
    }
}

/// Width over height of the part of the viewport the Properties pane leaves visible.
fn visible_aspect(view: &View, size: [u32; 2]) -> f32 {
    size[0] as f32 / size[1] as f32 * (1. - covered_right(view))
}

fn covered_right(view: &View) -> f32 {
    view.covered_right
        .clamp(0., crate::viewport::MAX_COVERED_RIGHT)
}

fn camera_distance(view: &View, orbit: Orbit, size: [u32; 2]) -> f32 {
    if orbit.start_pivot.is_some() && !view.top_down {
        return DEFAULT_DISTANCE;
    }
    let aspect = visible_aspect(view, size);
    if let Some((_, radius)) = orbit.scene_frame {
        if view.top_down {
            return 2.4 * radius / aspect.min(1.);
        }
        return 1.2 * radius / framing_half_angle(aspect).sin();
    }
    let Some((min, max)) = focus_bounds(view) else {
        return DEFAULT_DISTANCE / aspect.min(1.);
    };
    let radius = (max - min).length() * 0.5;
    if view.top_down {
        return 3.5 * radius / aspect.min(1.);
    }
    // Fit the focused bounds' sphere with a small margin, so a small object
    // such as a mannequin fills most of the view instead of sitting far off.
    FOCUS_MARGIN * radius / framing_half_angle(aspect).sin()
}

/// How much room a focused object keeps around its bounding sphere.
const FOCUS_MARGIN: f32 = 1.1;

/// Half the narrower field of view, which limits how large a sphere fits.
fn framing_half_angle(aspect: f32) -> f32 {
    (perspective_tangent(DEFAULT_FOV) * aspect.min(1.)).atan()
}

fn focus_bounds(view: &View) -> Option<(Vec3, Vec3)> {
    if !view.focus {
        return None;
    }
    view.focused_object_ids()
        .filter_map(|id| {
            // Use the same framing on both sides of a comparison.
            let object = view
                .review
                .after()
                .object(id)
                .or_else(|| view.review.before().object(id))?;
            let center = Vec3::from_array(object.center);
            let half = Vec3::from_array(object.world_extent()) * 0.5;
            Some((center - half, center + half))
        })
        .reduce(|(min, max), (other_min, other_max)| (min.min(other_min), max.max(other_max)))
}

impl Orbit {
    pub(in crate::viewport) fn constrain_movement(
        &mut self,
        previous: Self,
        view: &View,
        size: [u32; 2],
    ) {
        if view.top_down {
            return;
        }
        let start = previous.eye(view, size);
        let end = self.eye(view, size);
        let allowed = collision::resolve(view, start, end);
        self.pan += allowed - end;
    }

    pub(in crate::viewport) fn navigate(
        &mut self,
        top_down: bool,
        direction: Vec3,
        seconds: f32,
        speed: f32,
    ) {
        if top_down {
            self.map_pan +=
                Vec3::new(direction.x, 0., -direction.z).normalize_or_zero() * speed * seconds;
        } else {
            let forward = -self.direction();
            let right = forward.cross(Vec3::Y).normalize_or_zero();
            let movement = right * direction.x + Vec3::Y * direction.y + forward * direction.z;
            self.pan += movement.normalize_or_zero() * speed * seconds;
        }
    }

    pub(in crate::viewport) fn look(&mut self, view: &View, size: [u32; 2], delta: Vec2) {
        let distance = camera_distance(view, *self, size);
        let previous_direction = self.direction();
        let [width, height] = size.map(|dimension| dimension as f32);
        let vertical_fov = self.perspective_fov();
        let horizontal_fov = 2. * (perspective_tangent(vertical_fov) * width / height).atan();
        self.yaw -= delta.x / width * horizontal_fov;
        self.pitch = (self.pitch + delta.y / height * vertical_fov).clamp(-1.55, 1.55);
        // Move the orbit pivot by the opposite amount so the camera eye stays fixed.
        self.pan += (previous_direction - self.direction()) * distance;
    }

    fn eye(self, view: &View, size: [u32; 2]) -> Vec3 {
        self.target(view) + self.direction() * camera_distance(view, self, size)
    }

    pub(in crate::viewport) fn reset_pan(&mut self) {
        self.pan = Vec3::ZERO;
        self.map_pan = Vec3::ZERO;
        self.scene_frame = None;
        self.start_pivot = None;
    }

    pub(in crate::viewport) fn target(self, view: &View) -> Vec3 {
        let center = self.scene_frame.map_or_else(
            || {
                self.start_pivot.unwrap_or_else(|| {
                    focus_bounds(view).map_or(Vec3::ZERO, |(min, max)| (min + max) * 0.5)
                })
            },
            |(center, _)| center,
        );
        center
            + if view.top_down {
                self.map_pan
            } else {
                self.pan
            }
    }

    pub(in crate::viewport) fn rotate(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * 0.007;
        self.pitch = (self.pitch + dy * 0.007).clamp(-1.55, 1.55);
    }

    pub(in crate::viewport) fn zoom_map_by(&mut self, amount: f32) {
        self.map_zoom = (self.map_zoom / 1.12_f32.powf(amount)).clamp(MAP_ZOOM_IN, MAP_ZOOM_OUT);
    }

    pub(in crate::viewport) fn set_inspection_zoom(&mut self, zoom: Option<Inspection>) {
        self.inspection_zoom = zoom;
    }

    pub(in crate::viewport) fn inspection_zoom(self) -> Option<Inspection> {
        self.inspection_zoom
    }

    fn perspective_fov(self) -> f32 {
        let fov = DEFAULT_FOV;
        if let Some(inspection) = self.inspection_zoom {
            2. * (perspective_tangent(fov) / inspection.zoom.magnification()).atan()
        } else {
            fov
        }
    }

    fn direction(self) -> Vec3 {
        Vec3::new(
            self.yaw.sin() * self.pitch.cos(),
            self.pitch.sin(),
            self.yaw.cos() * self.pitch.cos(),
        )
    }

    pub(in crate::viewport) fn pan_units_per_pixel(
        self,
        view: &View,
        size: [u32; 2],
        anchor: Option<Vec3>,
    ) -> f32 {
        let distance = camera_distance(view, self, size);
        if view.top_down {
            distance * self.map_zoom / size[1] as f32
        } else {
            let depth = anchor
                .map(|point| (self.eye(view, size) - point).dot(self.direction()))
                .filter(|depth| *depth > 0.)
                .unwrap_or(distance);
            2. * depth * perspective_tangent(self.perspective_fov()) / size[1] as f32
        }
    }

    pub(in crate::viewport) fn pan_by(
        &mut self,
        top_down: bool,
        dx: f32,
        dy: f32,
        units_per_pixel: f32,
    ) {
        if top_down {
            self.map_pan += (-Vec3::X * dx - Vec3::Z * dy) * units_per_pixel;
        } else {
            let direction = self.direction();
            let right = Vec3::Y.cross(direction).normalize();
            let up = direction.cross(right);
            self.pan += (-right * dx + up * dy) * units_per_pixel;
        }
    }
}

fn perspective_tangent(fov: f32) -> f32 {
    (fov * 0.5).tan()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Lens {
    Perspective { vertical_fov: f32 },
    Orthographic { height: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CameraFrame {
    pub position: Vec3,
    pub orientation: Quat,
    pub lens: Lens,
    pub near: f32,
    pub far: f32,
    /// Where the camera's aim lands across the image, in normalised device
    /// x: 0 is the centre, and a negative shift moves the aim left so it
    /// sits in the middle of the part the Properties pane leaves visible.
    pub shift: f32,
}

impl CameraFrame {
    pub fn from_view(view: &View, orbit: Orbit, size: [u32; 2]) -> Self {
        let target = orbit.target(view);
        let distance = camera_distance(view, orbit, size);
        let (position, up, lens, near, far) = if view.top_down {
            (
                target + Vec3::Y * orbit.scene_frame.map_or(20., |(_, radius)| radius + 20.),
                Vec3::NEG_Z,
                Lens::Orthographic {
                    height: distance * orbit.map_zoom,
                },
                0.,
                orbit
                    .scene_frame
                    .map_or(1_000., |(_, radius)| 1_000. + 2. * radius),
            )
        } else {
            (
                target + orbit.direction() * distance,
                Vec3::Y,
                Lens::Perspective {
                    vertical_fov: orbit.perspective_fov(),
                },
                0.1,
                view.scene_rendering()
                    .and_then(|style| style.far_clip)
                    .unwrap_or(5_000.)
                    .max(
                        orbit
                            .scene_frame
                            .map_or(0., |(_, radius)| distance + radius + 20.),
                    ),
            )
        };
        let shift = -covered_right(view);
        // Both adapters use a right-handed world and a camera pointing along local -Z.
        let view = look_at_mat4(position, target, up);
        let mut orientation = Quat::from_mat4(&view).conjugate().normalize();
        if !matches!(lens, Lens::Orthographic { .. })
            && let Some(inspection) = orbit.inspection_zoom
        {
            orientation = inspection.aim(orientation, size, shift);
        }
        Self {
            position,
            orientation,
            lens,
            near,
            far,
            shift,
        }
    }

    fn view_from_world(self) -> Mat4 {
        Mat4::from_rotation_translation(self.orientation, self.position).inverse()
    }

    pub fn clip_from_world(self, size: [u32; 2]) -> Mat4 {
        let aspect = size[0] as f32 / size[1] as f32;
        // Reverse depth matches the Bevy preview and keeps the ray origin on the near plane.
        let projection = match self.lens {
            Lens::Perspective { vertical_fov } => {
                directx::perspective_infinite_reverse(vertical_fov, aspect, self.near)
            }
            Lens::Orthographic { height } => {
                let half_height = height * 0.5;
                let half_width = half_height * aspect;
                directx::orthographic(
                    -half_width,
                    half_width,
                    -half_height,
                    half_height,
                    self.far,
                    self.near,
                )
            }
        };
        Mat4::from_translation(Vec3::new(self.shift, 0., 0.)) * projection * self.view_from_world()
    }

    pub fn ray(self, size: [u32; 2], pixel: Vec2) -> Option<(Vec3, Vec3)> {
        let [width, height] = size.map(|value| value as f32);
        if !(0. ..width).contains(&pixel.x) || !(0. ..height).contains(&pixel.y) {
            return None;
        }
        let ndc = Vec2::new(2. * pixel.x / width - 1., 1. - 2. * pixel.y / height);
        let unproject = self.clip_from_world(size).inverse();
        let near = unproject.project_point3(ndc.extend(1.));
        let farther = unproject.project_point3(ndc.extend(0.5));
        Some((near, (farther - near).try_normalize()?))
    }
}

/// The world-space pose of a rendered view, for the agent activity log.
///
/// The target is the point straight ahead at the orbit pivot's distance, so
/// an inspection zoom aimed away from the pivot still reports where it looks.
pub(super) fn world_pose(
    view: &View,
    orbit: Orbit,
    size: [u32; 2],
) -> crate::agent_activity::Camera {
    let frame = CameraFrame::from_view(view, orbit, size);
    let distance = (orbit.target(view) - frame.position).length().max(0.01);
    let target = frame.position + frame.orientation * Vec3::NEG_Z * distance;
    let (vertical_fov_degrees, orthographic_height) = match frame.lens {
        Lens::Perspective { vertical_fov } => (Some(vertical_fov.to_degrees()), None),
        Lens::Orthographic { height } => (None, Some(height)),
    };
    crate::agent_activity::Camera {
        eye: frame.position.to_array(),
        target: target.to_array(),
        up: (frame.orientation * Vec3::Y).to_array(),
        vertical_fov_degrees,
        orthographic_height,
    }
}

pub(super) fn camera_position(view: &View, orbit: Orbit, size: [u32; 2]) -> Vec3 {
    CameraFrame::from_view(view, orbit, size).position
}

pub(super) fn project(view: &View, orbit: Orbit, size: [u32; 2], point: Vec3) -> Option<Vec2> {
    let [width, height] = size.map(|value| value as f32);
    let camera = CameraFrame::from_view(view, orbit, size);
    if (camera.orientation.conjugate() * (point - camera.position)).z >= 0. {
        return None;
    }
    let ndc = camera.clip_from_world(size).project_point3(point);
    ndc.is_finite()
        .then(|| Vec2::new((ndc.x + 1.) * width / 2., (1. - ndc.y) * height / 2.))
}

pub(super) use picking::{pick_ray, pick_surface};
mod picking;

#[cfg(test)]
mod tests;
