use bevy::prelude::*;
use gpui_interop::SurfacePoint;

use super::{
    Orbit, View,
    camera::{pick_surface, project},
    corners,
};
use crate::viewport::{EditMode, TransformHandle, TransformPreview};

const FACE_RADIUS: f32 = 9.;
const ARROW_RADIUS: f32 = 8.;
pub(super) const ARROW_HEAD_HEIGHT: f32 = 0.26;

pub(super) struct FaceArrow {
    pub base: Vec3,
    pub direction: Vec3,
    pub head: Vec3,
}

impl FaceArrow {
    pub fn new(view: &View, object: TransformPreview, axis: usize, sign: i8) -> Self {
        let base = handle_position(view, object, TransformHandle::Face { axis, sign });
        let direction = Vec3::AXES[axis] * f32::from(sign);
        Self {
            base,
            direction,
            head: base + direction * 0.45,
        }
    }

    fn end(&self) -> Vec3 {
        self.head + self.direction * ARROW_HEAD_HEIGHT * 0.5
    }
}

pub(super) fn handle_position(
    view: &View,
    object: TransformPreview,
    handle: TransformHandle,
) -> Vec3 {
    let mut point = Vec3::from_array(object.center);
    let half = Vec3::from_array(object.size) * 0.5;
    match handle {
        TransformHandle::Face { axis, sign } => point[axis] += half[axis] * f32::from(sign),
        TransformHandle::Corner(signs) => point += half * Vec3::from_array(signs.map(f32::from)),
    }
    if view.top_down {
        point.y += half.y + 0.1;
    }
    point
}

pub(super) fn hovered_handle(
    view: &View,
    orbit: Orbit,
    size: [u32; 2],
    position: SurfacePoint,
    scale: f32,
    previous: Option<TransformHandle>,
) -> Option<TransformHandle> {
    let mode = view.edit_mode?;
    if !(0. ..size[0] as f32).contains(&position.x) || !(0. ..size[1] as f32).contains(&position.y)
    {
        return None;
    }
    let object = view.selected_transform()?;
    let pointer = Vec2::new(position.x, position.y);
    if mode == EditMode::Resize
        && let Some(corner) = corners::hovered_corner(view, orbit, size, pointer, scale, previous)
    {
        return Some(corner);
    }
    if let Some(handle @ TransformHandle::Face { axis, sign }) = previous {
        let arrow = FaceArrow::new(view, object, axis, sign);
        if let (Some(base), Some(end)) = (
            project(view, orbit, size, arrow.base),
            project(view, orbit, size, arrow.end()),
        ) && distance_to_segment(pointer, base, end) <= ARROW_RADIUS * scale
        {
            return Some(handle);
        }
    }
    let face = if view.top_down {
        [0, 2]
            .into_iter()
            .flat_map(|axis| [-1, 1].map(move |sign| (axis, sign)))
            .filter_map(|(axis, sign)| {
                let handle = TransformHandle::Face { axis, sign };
                let center = handle_position(view, object, handle);
                let other = 2 - axis;
                let mut half_edge = Vec3::ZERO;
                half_edge[other] = object.size[other] * 0.5;
                let a = project(view, orbit, size, center - half_edge)?;
                let b = project(view, orbit, size, center + half_edge)?;
                let distance = distance_to_segment(pointer, a, b);
                (distance <= FACE_RADIUS * scale).then_some((distance, handle))
            })
            .min_by(|(a, _), (b, _)| a.total_cmp(b))
            .map(|(_, handle)| handle)?
    } else {
        let (id, hit) = pick_surface(view, orbit, size, position)?;
        if Some(id) != view.selection.as_deref() {
            return None;
        }
        let local = hit - Vec3::from_array(object.center);
        let axis = (0..3).min_by(|a, b| {
            let distance = |axis: usize| (object.size[axis] * 0.5 - local[axis].abs()).abs();
            distance(*a).total_cmp(&distance(*b))
        })?;
        TransformHandle::Face {
            axis,
            sign: if local[axis] < 0. { -1 } else { 1 },
        }
    };
    projected_direction(view, orbit, size, object, face).map(|_| face)
}

fn distance_to_segment(pointer: Vec2, a: Vec2, b: Vec2) -> f32 {
    let edge = b - a;
    let fraction = (pointer - a).dot(edge) / edge.length_squared().max(f32::EPSILON);
    pointer.distance(a + edge * fraction.clamp(0., 1.))
}

fn projected_direction(
    view: &View,
    orbit: Orbit,
    size: [u32; 2],
    object: TransformPreview,
    handle: TransformHandle,
) -> Option<Vec2> {
    let anchor = handle_position(view, object, handle);
    let direction = match handle {
        TransformHandle::Face { axis, sign } => Vec3::AXES[axis] * f32::from(sign),
        TransformHandle::Corner(signs) => {
            Vec3::from_array(object.size) * Vec3::from_array(signs.map(f32::from))
        }
    };
    let origin = project(view, orbit, size, anchor)?;
    let project_delta =
        |offset: Vec3| Some((project(view, orbit, size, anchor + offset * 0.25)? - origin) * 4.);
    let mut projected = project_delta(direction)?;
    if matches!(handle, TransformHandle::Corner(_)) && !view.top_down {
        let span = (0..3)
            .filter_map(|axis| project_delta(Vec3::AXES[axis] * direction[axis]))
            .map(|delta| delta.length())
            .fold(0., f32::max);
        if projected.length() < span * 0.25 {
            // A corner pointed at the camera has little outward motion on screen.
            projected = Vec2::NEG_Y * span;
        }
    }
    (projected.length() > 0.1).then_some(projected)
}

#[derive(Clone, Copy)]
pub(super) struct Gesture {
    start: Vec2,
    projected_direction: Vec2,
    handle: TransformHandle,
    object: TransformPreview,
    mode: EditMode,
    top_down: bool,
    snap: bool,
    click_threshold: f32,
}

impl Gesture {
    pub fn begin(
        view: &View,
        orbit: Orbit,
        size: [u32; 2],
        position: SurfacePoint,
        scale: f32,
        previous: Option<TransformHandle>,
    ) -> Option<Self> {
        let object = view.selected_transform()?;
        let handle = hovered_handle(view, orbit, size, position, scale, previous)?;
        Some(Self {
            start: Vec2::new(position.x, position.y),
            projected_direction: projected_direction(view, orbit, size, object, handle)?,
            handle,
            object,
            mode: view.edit_mode?,
            top_down: view.top_down,
            snap: view.snap,
            click_threshold: 4. * scale,
        })
    }

    pub fn handle(self) -> TransformHandle {
        self.handle
    }

    pub fn transform(self, position: SurfacePoint, shift: bool) -> TransformPreview {
        let mut object = self.object;
        let drag = Vec2::new(position.x, position.y) - self.start;
        if drag.length() < self.click_threshold {
            return object;
        }
        let delta = drag.dot(self.projected_direction) / self.projected_direction.length_squared();
        let snap = |value: f32| {
            if self.snap {
                (value * 4.).round() / 4.
            } else {
                value
            }
        };
        match self.handle {
            TransformHandle::Face { axis, sign } if self.mode == EditMode::Move => {
                object.center[axis] = snap(object.center[axis] + f32::from(sign) * delta);
            }
            TransformHandle::Face { axis, sign } => {
                let delta = self.snapped_delta(axis, sign, delta);
                if shift {
                    let mut anchor = [0; 3];
                    anchor[axis] = sign;
                    return self.scale(1. + delta / object.size[axis], anchor);
                }
                let old = object.size[axis];
                object.size[axis] = (old + delta).max(0.1_f32.min(old));
                object.center[axis] += f32::from(sign) * (object.size[axis] - old) * 0.5;
            }
            TransformHandle::Corner(signs) => {
                let largest = (0..3)
                    .filter(|axis| signs[*axis] != 0)
                    .max_by(|a, b| object.size[*a].total_cmp(&object.size[*b]));
                // Every corner handle leans along at least one axis.
                let Some(axis) = largest else {
                    return object;
                };
                return self.scale(
                    1. + self.snapped_delta(axis, signs[axis], delta * object.size[axis])
                        / object.size[axis],
                    signs,
                );
            }
        }
        object
    }

    fn snapped_delta(self, axis: usize, sign: i8, delta: f32) -> f32 {
        if !self.snap {
            return delta;
        }
        let sign = f32::from(sign);
        let face = self.object.center[axis] + sign * self.object.size[axis] * 0.5;
        sign * (((face + sign * delta) * 4.).round() / 4. - face)
    }

    fn scale(self, factor: f32, anchored: [i8; 3]) -> TransformPreview {
        let mut object = self.object;
        let axes = (0..3).filter(|axis| !self.top_down || *axis != 1);
        let minimum = axes
            .clone()
            .map(|axis| (0.1 / object.size[axis]).min(1.))
            .fold(0., f32::max);
        for axis in axes {
            let size = object.size[axis] * factor.max(minimum);
            object.center[axis] += f32::from(anchored[axis]) * (size - object.size[axis]) * 0.5;
            object.size[axis] = size;
        }
        object
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn gesture(handle: TransformHandle) -> Gesture {
        Gesture {
            start: Vec2::ZERO,
            projected_direction: Vec2::new(100., 0.),
            handle,
            object: TransformPreview {
                center: [0.; 3],
                size: [2., 4., 2.],
            },
            mode: EditMode::Resize,
            top_down: true,
            snap: true,
            click_threshold: 4.,
        }
    }

    #[test]
    fn resize_snaps_and_keeps_opposite_face_fixed_in_both_directions() {
        for sign in [-1, 1] {
            let drag = gesture(TransformHandle::Face { axis: 0, sign });
            let result = drag.transform(SurfacePoint { x: 38., y: 30. }, false);
            assert_eq!(result.size, [2.5, 4., 2.]);
            assert_eq!(result.center, [0.25 * f32::from(sign), 0., 0.]);
        }
    }

    #[test]
    fn top_down_hover_finds_all_edges_and_prefers_corners() {
        let view = test_view(true);
        let orbit = Orbit::default();
        let size = [1000, 1000];
        let object = view.selected_transform().unwrap();
        let check = |handle| {
            let world = handle_position(&view, object, handle);
            let pixel = project(&view, orbit, size, world).unwrap();
            let hit = hovered_handle(
                &view,
                orbit,
                size,
                SurfacePoint {
                    x: pixel.x,
                    y: pixel.y,
                },
                1.,
                None,
            );
            assert!(hit == Some(handle));
        };
        for axis in [0, 2] {
            for sign in [-1, 1] {
                check(TransformHandle::Face { axis, sign });
            }
        }
        for x in [-1, 1] {
            for z in [-1, 1] {
                check(TransformHandle::Corner([x, 0, z]));
            }
        }
    }

    #[test]
    fn a_face_and_its_arrow_start_the_same_gesture_in_both_tools() {
        let orbit = Orbit::default();
        let size = [1000, 1000];
        let mut view = test_view(true);
        let original = view.selected_transform().unwrap();
        let handle = TransformHandle::Face { axis: 0, sign: -1 };
        let arrow = FaceArrow::new(&view, original, 0, -1);
        let pointer = |position| {
            let pixel = project(&view, orbit, size, position).unwrap();
            SurfacePoint {
                x: pixel.x,
                y: pixel.y,
            }
        };
        let edge = pointer(arrow.base);
        let head = pointer(arrow.end());
        for mode in [EditMode::Move, EditMode::Resize] {
            view.edit_mode = Some(mode);
            assert!(hovered_handle(&view, orbit, size, edge, 1., None) == Some(handle));
            assert!(hovered_handle(&view, orbit, size, head, 1., None).is_none());
            assert!(hovered_handle(&view, orbit, size, head, 1., Some(handle)) == Some(handle));
            let drag = Gesture::begin(&view, orbit, size, head, 1., Some(handle)).unwrap();
            let position = drag.start + drag.projected_direction * 0.5;
            let result = drag.transform(
                SurfacePoint {
                    x: position.x,
                    y: position.y,
                },
                false,
            );
            if mode == EditMode::Move {
                assert_eq!(result.size, original.size);
                assert!((result.center[0] - (original.center[0] - 0.5)).abs() < 0.001);
            } else {
                assert!((result.size[0] - (original.size[0] + 0.5)).abs() < 0.001);
                let opposite = |shape: TransformPreview| shape.center[0] + shape.size[0] / 2.;
                assert!((opposite(result) - opposite(original)).abs() < 0.001);
            }
        }
    }

    #[test]
    fn corner_hit_targets_leave_room_to_drag_a_small_edge() {
        let mut view = test_view(true);
        view.focus = false;
        view.selection = Some("player".into());
        let orbit = Orbit::default();
        let size = [662, 564];
        let object = view.selected_transform().unwrap();
        let edge = TransformHandle::Face { axis: 0, sign: 1 };
        let point = handle_position(&view, object, edge) + Vec3::Z * object.size[2] / 8.;
        let pixel = project(&view, orbit, size, point).unwrap();
        let pointer = SurfacePoint {
            x: pixel.x,
            y: pixel.y,
        };
        assert!(hovered_handle(&view, orbit, size, pointer, 1., None) == Some(edge));
    }

    #[test]
    fn perspective_shows_the_near_corner_and_both_tools_find_the_top_face() {
        let mut view = test_view(false);
        let orbit = Orbit::default();
        let size = [1000, 1000];
        let object = view.selected_transform().unwrap();
        let corners: Vec<_> = corners::visible_corners(&view, orbit, size, object).collect();
        assert_eq!(corners.len(), 7);
        assert!(corners.contains(&TransformHandle::Corner([1, 1, 1])));
        assert!(!corners.contains(&TransformHandle::Corner([-1, -1, -1])));
        let handle = TransformHandle::Face { axis: 1, sign: 1 };
        let pixel = project(&view, orbit, size, handle_position(&view, object, handle)).unwrap();
        for mode in [EditMode::Move, EditMode::Resize] {
            view.edit_mode = Some(mode);
            let pointer = SurfacePoint {
                x: pixel.x,
                y: pixel.y,
            };
            assert!(hovered_handle(&view, orbit, size, pointer, 1., None) == Some(handle));
        }
    }

    #[test]
    fn a_far_corner_can_be_grabbed_at_the_edge_of_its_square() {
        let mut view = test_view(false);
        view.selection = Some("player".into());
        let orbit = Orbit::default();
        let size = [1000, 1000];
        let shape = view.selected_transform().unwrap();
        let handle = TransformHandle::Corner([1, 1, -1]);
        let center = handle_position(&view, shape, handle);
        let point = center + Vec3::new(0.075, 0.07, -0.05);
        let pixel = project(&view, orbit, size, point).unwrap();
        assert!(pixel.distance(project(&view, orbit, size, center).unwrap()) > 10.);
        let pointer = SurfacePoint {
            x: pixel.x,
            y: pixel.y,
        };
        let drag = Gesture::begin(&view, orbit, size, pointer, 1., None).unwrap();
        assert!(drag.handle() == handle);
    }

    #[test]
    fn a_corner_pointed_at_the_camera_can_still_resize() {
        let mut view = test_view(false);
        view.selection = Some("player".into());
        let mut orbit = Orbit::default();
        let size = [1000, 1000];
        let eye = (super::super::camera::camera_position(&view, orbit, size) - orbit.target(&view))
            .normalize();
        orbit.rotate(
            (eye.x.atan2(eye.z) - std::f32::consts::FRAC_PI_4) / 0.007,
            ((1. / 3.0_f32.sqrt()).asin() - eye.y.asin()) / 0.007,
        );
        let shape = view.selected_transform().unwrap();
        let handle = TransformHandle::Corner([1, 1, 1]);
        let pixel = project(&view, orbit, size, handle_position(&view, shape, handle)).unwrap();
        let pointer = SurfacePoint {
            x: pixel.x,
            y: pixel.y,
        };
        let drag = Gesture::begin(&view, orbit, size, pointer, 1., None).unwrap();
        assert!(drag.handle() == handle);
        let larger = drag.transform(
            SurfacePoint {
                x: pixel.x,
                y: pixel.y - 20.,
            },
            false,
        );
        assert!(larger.size[0] > shape.size[0]);
        assert_eq!(larger.size, [larger.size[0]; 3]);
    }

    fn test_view(top_down: bool) -> View {
        View {
            quality: Default::default(),
            review: Arc::new(crate::demo().unwrap()),
            rendering: None,
            render_scene: None,
            materials: None,
            files: Default::default(),
            project_root: None,
            clock: steelgum::environment::Clock::START,
            before: false,
            selection: Some("plate".into()),
            highlighted: Vec::new(),
            focus: true,
            top_down,
            edit_mode: Some(EditMode::Resize),
            snap: false,
            preview: None,
            active_handle: None,
            event_position: None,
            covered_right: 0.,
        }
    }

    #[test]
    fn corner_and_shift_resize_preserve_proportions() {
        let point = SurfacePoint { x: 50., y: 0. };
        let drag = gesture(TransformHandle::Corner([-1, 0, 1]));
        let result = drag.transform(point, false);
        assert_eq!(result.size, [3., 4., 3.]);
        assert_eq!(result.center, [-0.5, 0., 0.5]);

        let mut drag = gesture(TransformHandle::Face { axis: 0, sign: -1 });
        drag.top_down = false;
        let result = drag.transform(point, true);
        assert_eq!(result.size, [2.5, 5., 2.5]);
        assert_eq!(result.center, [-0.25, 0., 0.]);
    }
}
