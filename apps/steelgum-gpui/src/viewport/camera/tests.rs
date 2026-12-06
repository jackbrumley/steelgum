use std::sync::Arc;

use super::*;
use crate::viewport::navigation::NavigationInput;

pub(super) fn demo_view(top_down: bool) -> View {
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
        selection: None,
        highlighted: Vec::new(),
        focus: false,
        top_down,
        edit_mode: None,
        snap: false,
        preview: None,
        active_handle: None,
        event_position: None,
        covered_right: 0.,
    }
}

#[test]
fn frames_a_long_offset_scene_in_both_view_modes() {
    let mut view = demo_view(false);
    let scene = || {
        steelgum::scene_fixture::load(
            r#"{"version":1,"objects":[{"id":"floor","center":[200,0,-500],
                "size":[160,1,1030],"color":[29,44,56],"solid":false}]}"#,
        )
        .unwrap()
    };
    view.review = Arc::new(steelgum::review::SceneReview::new(scene(), scene()));
    let size = [450, 800];
    let mut orbit = Orbit::default();
    orbit.navigate(false, Vec3::X, 20., 100.);
    orbit.look(&view, size, Vec2::new(350., 300.));
    assert_ne!(orbit.target(&view), Vec3::new(200., 0., -500.));
    orbit = Orbit::framed(&view);
    assert_eq!(orbit.target(&view), Vec3::new(200., 0., -500.));
    for top_down in [false, true] {
        view.top_down = top_down;
        for x in [120., 280.] {
            for z in [-1015., 15.] {
                let point = project(&view, orbit, size, Vec3::new(x, 0., z)).unwrap();
                assert!((0. ..450.).contains(&point.x));
                assert!((0. ..800.).contains(&point.y));
            }
        }
    }
}

#[test]
fn looking_up_and_down_rotates_in_place() {
    let view = demo_view(false);
    let size = [500, 800];
    let mut orbit = Orbit::default();
    orbit.navigate(false, Vec3::Z, 0.25, 18.);
    let original = CameraFrame::from_view(&view, orbit, size);
    orbit.look(&view, size, Vec2::new(40., -60.));
    let up = CameraFrame::from_view(&view, orbit, size);
    assert!(up.position.abs_diff_eq(original.position, 0.0001));
    assert!((up.orientation * Vec3::NEG_Z).y > (original.orientation * Vec3::NEG_Z).y);
    orbit.look(&view, size, Vec2::new(-40., 120.));
    let down = CameraFrame::from_view(&view, orbit, size);
    assert!(down.position.abs_diff_eq(original.position, 0.0001));
    assert!((down.orientation * Vec3::NEG_Z).y < (original.orientation * Vec3::NEG_Z).y);

    let pivot = orbit.target(&view);
    orbit.rotate(30., 20.);
    assert_eq!(orbit.target(&view), pivot);
    assert!(!camera_position(&view, orbit, size).abs_diff_eq(original.position, 0.0001));
}

#[test]
fn look_uses_viewport_fraction_field_of_view_and_configured_direction() {
    use crate::settings::{LookDirection, LookSensitivity, LookSettings};

    let view = demo_view(false);
    let full = LookSettings {
        sensitivity: LookSensitivity::Full,
        direction: LookDirection::GrabScene,
    };
    let default = LookSettings::default();
    let baseline = Orbit::default();
    let mut first = baseline;
    let mut doubled = baseline;
    first.look(&view, [960, 600], Vec2::new(480., 300.) * full.multiplier());
    doubled.look(
        &view,
        [1920, 1200],
        Vec2::new(960., 600.) * full.multiplier(),
    );
    let vertical_fov = DEFAULT_FOV;
    let horizontal_fov = 2. * (perspective_tangent(vertical_fov) * 960. / 600.).atan();
    assert!((baseline.pitch - first.pitch - vertical_fov * 0.5).abs() < 0.0001);
    assert!((first.yaw - baseline.yaw - horizontal_fov * 0.5).abs() < 0.0001);
    assert!(first.direction().abs_diff_eq(doubled.direction(), 0.0001));

    let mut slower = baseline;
    let mut reversed = baseline;
    slower.look(
        &view,
        [960, 600],
        Vec2::new(0., 300.) * default.multiplier(),
    );
    reversed.look(
        &view,
        [960, 600],
        Vec2::new(0., 300.)
            * LookSettings {
                direction: LookDirection::MouseLook,
                ..default
            }
            .multiplier(),
    );
    assert!((baseline.pitch - slower.pitch - vertical_fov * 0.375).abs() < 0.0001);
    assert!((slower.pitch + reversed.pitch - 2. * baseline.pitch).abs() < 0.0001);
}

#[test]
fn panning_at_near_surface_depth_keeps_the_grabbed_point_under_the_mouse() {
    let view = demo_view(false);
    let size = [960, 600];
    let mut camera = Orbit::default();
    let anchor = camera.eye(&view, size) - camera.direction() * 2.;
    let start = project(&view, camera, size, anchor).unwrap();
    let units = camera.pan_units_per_pixel(&view, size, Some(anchor));
    assert!(units < camera.pan_units_per_pixel(&view, size, None));
    let delta = Vec2::new(45., -29.);
    camera.pan_by(false, delta.x, delta.y, units);
    let moved = project(&view, camera, size, anchor).unwrap();
    assert!(moved.abs_diff_eq(start + delta, 0.01));
}

#[test]
fn keyboard_travel_preserves_view_direction_and_pauses_during_transforms() {
    let view = demo_view(false);
    let size = [960, 600];
    let mut camera = Orbit::default();
    camera.look(&view, size, Vec2::new(60., -45.));
    let before_travel = camera;
    let navigation = NavigationInput::default();
    navigation.move_camera(&mut camera, false, Vec3::X, 0.05, false);
    assert!(
        !before_travel
            .eye(&view, size)
            .abs_diff_eq(camera.eye(&view, size), 0.01)
    );
    assert_eq!(before_travel.direction(), camera.direction());

    let before_transform = camera;
    navigation.set_drag_paused(true);
    navigation.move_camera(&mut camera, false, -Vec3::Y, 0.05, false);
    assert!(before_transform == camera);
    navigation.set_drag_paused(false);
    assert!(before_transform == camera);
    navigation.move_camera(&mut camera, false, -Vec3::Y, 0.05, false);
    assert!(camera.eye(&view, size).y < before_transform.eye(&view, size).y);
    assert_eq!(camera.direction(), before_transform.direction());
}

#[test]
fn inspection_magnifies_the_view_without_moving_the_camera() {
    let view = demo_view(false);
    let size = [960, 600];
    let object = Vec3::new(1., 0., 0.);
    let center = Vec2::new(480., 300.);
    let mut orbit = Orbit::default();
    let eye = camera_position(&view, orbit, size);
    let before = project(&view, orbit, size, object).unwrap();
    for zoom in [
        InspectionZoom::Two,
        InspectionZoom::Four,
        InspectionZoom::Six,
        InspectionZoom::Eight,
    ] {
        orbit.set_inspection_zoom(Some(Inspection::at_cursor(zoom, center, size)));
        let zoomed = project(&view, orbit, size, object).unwrap();
        assert!((zoomed - center).abs_diff_eq((before - center) * zoom.magnification(), 0.001));
        assert_eq!(camera_position(&view, orbit, size), eye);
    }
    orbit.set_inspection_zoom(None);
    assert_eq!(project(&view, orbit, size, object), Some(before));
    assert_eq!(camera_position(&view, orbit, size), eye);
}

#[test]
fn off_center_inspection_centers_the_clicked_ray_until_release() {
    let view = demo_view(false);
    let size = [960, 600];
    let mut orbit = Orbit::default();
    let before = CameraFrame::from_view(&view, orbit, size);
    let point = Vec3::new(4., 0., 3.);
    let center = Vec2::new(480., 300.);
    let cursor = project(&view, orbit, size, point).unwrap();
    assert!(cursor.distance(center) > 40.);

    orbit.set_inspection_zoom(Some(Inspection::at_cursor(
        InspectionZoom::Four,
        cursor,
        size,
    )));
    let zoomed = CameraFrame::from_view(&view, orbit, size);
    assert_eq!(zoomed.position, before.position);
    let projected = project(&view, orbit, size, point).unwrap();
    assert!(
        projected.abs_diff_eq(center, 0.01),
        "projected at {projected}"
    );

    orbit.set_inspection_zoom(None);
    assert_eq!(CameraFrame::from_view(&view, orbit, size), before);
}

#[test]
fn map_zoom_does_not_change_the_perspective_view() {
    let perspective = demo_view(false);
    let map = demo_view(true);
    let size = [960, 600];
    let object = Vec3::new(1., 0., 0.);
    let mut orbit = Orbit::default();
    let perspective_before = project(&perspective, orbit, size, object);
    let map_before = project(&map, orbit, size, object);
    orbit.zoom_map_by(3.);
    assert_ne!(project(&map, orbit, size, object), map_before);
    assert_eq!(
        project(&perspective, orbit, size, object),
        perspective_before
    );
}

#[test]
fn map_zooms_out_far_enough_for_a_large_map() {
    let map = demo_view(true);
    let size = [960, 600];
    let mut orbit = Orbit::default();
    let start = orbit.pan_units_per_pixel(&map, size, None);
    orbit.zoom_map_by(-200.);
    let widest = orbit.pan_units_per_pixel(&map, size, None);
    assert!(
        widest * size[1] as f32 >= 2_000.,
        "widest map view is {} m tall",
        widest * size[1] as f32
    );
    assert!(widest > start * 50.);
}

#[test]
fn keyboard_motion_uses_the_configured_speed_and_boost() {
    use crate::settings::MovementSpeed;

    let mut orbit = Orbit::default();
    let navigation = NavigationInput::default();
    navigation.configure(true, MovementSpeed::Slow);
    navigation.move_camera(&mut orbit, true, Vec3::Z, 0.5, false);
    assert_eq!(orbit.map_pan, Vec3::new(0., 0., -6.));
    assert_eq!(orbit.pan, Vec3::ZERO);

    navigation.configure(false, MovementSpeed::Fast);
    let forward = -orbit.direction();
    navigation.move_camera(&mut orbit, false, Vec3::Z, 0.5, true);
    assert!(orbit.pan.abs_diff_eq(forward * 96., 0.001));
    navigation.stop();
    navigation.move_camera(&mut orbit, false, Vec3::Y, 0.5, false);
    assert!(orbit.pan.abs_diff_eq(forward * 96. + Vec3::Y * 12., 0.001));
    assert_eq!(orbit.map_pan, Vec3::new(0., 0., -6.));
}

#[test]
fn camera_collision_stops_fast_descent_and_allows_sliding_and_free_flight() {
    use std::cell::Cell;
    use std::rc::Rc;

    let mut view = demo_view(false);
    let scene = || {
        steelgum::scene_fixture::load(
            r#"{"version":1,"objects":[{"id":"floor","center":[0,-0.05,0],
                "size":[20,0.1,20],"color":[29,44,56],"solid":false}]}"#,
        )
        .unwrap()
    };
    view.review = Arc::new(steelgum::review::SceneReview::new(scene(), scene()));
    let size = Rc::new(Cell::new([960, 600]));
    let navigation = NavigationInput::default();
    let mut orbit = Orbit::at_scene_start([0., 2., 0.], 0., 0.);
    navigation.configure_collision(&view, &size, true);
    navigation.move_camera(&mut orbit, false, Vec3::new(1., -1., 0.), 0.05, true);
    let stopped = camera_position(&view, orbit, size.get());
    assert!((0.2..0.21).contains(&stopped.y));
    assert!(stopped.x > 5., "the camera should slide along the floor");
    navigation.move_camera(&mut orbit, false, Vec3::NEG_Y, 0.05, true);
    assert!(camera_position(&view, orbit, size.get()).abs_diff_eq(stopped, 0.0001));

    let mut close = Orbit::at_scene_start([0., 0.1, 0.], 0., 0.);
    navigation.move_camera(&mut close, false, Vec3::NEG_Y, 0.05, true);
    assert!((camera_position(&view, close, size.get()).y - 0.1).abs() < 0.0001);
    navigation.move_camera(&mut close, false, Vec3::Y, 0.05, false);
    assert!(camera_position(&view, close, size.get()).y > 0.2);

    navigation.configure_collision(&view, &size, false);
    navigation.move_camera(&mut orbit, false, Vec3::NEG_Y, 0.05, true);
    assert!(camera_position(&view, orbit, size.get()).y < -0.1);
}

#[test]
fn top_down_pick_hits_the_plate_above_the_floor() {
    let view = demo_view(true);
    let orbit = Orbit::default();
    let size = [500, 500];
    let plate = Vec2::new(
        250.,
        250. + 1.48 * 500. / camera_distance(&view, orbit, size),
    );
    assert_eq!(
        pick_surface(&view, orbit, size, plate).map(|(id, _)| id),
        Some("plate")
    );
    assert_eq!(pick_surface(&view, orbit, size, Vec2::ZERO), None);
}

#[test]
fn reports_the_world_pose_of_orbit_and_map_views() {
    let view = demo_view(false);
    let size = [800, 600];
    let orbit = Orbit::default();
    let pose = world_pose(&view, orbit, size);
    let pivot = orbit.target(&view);
    assert_eq!(pose.eye, camera_position(&view, orbit, size).to_array());
    assert!(
        (Vec3::from_array(pose.target) - pivot).length() < 1e-3,
        "{:?}",
        pose.target
    );
    assert!(pose.up[1] > 0.);
    assert!((pose.vertical_fov_degrees.unwrap() - 45.).abs() < 1e-3);
    assert_eq!(pose.orthographic_height, None);

    let map = world_pose(&demo_view(true), orbit, size);
    assert_eq!(map.vertical_fov_degrees, None);
    assert!(map.orthographic_height.is_some_and(|height| height > 0.));
    assert!(map.eye[1] > map.target[1]);
}

#[test]
fn focus_frames_a_small_object_or_a_group_by_its_bounds() {
    let scene = || {
        steelgum::scene_fixture::load(
            r#"{"version":2,
            "groups":[{"id":"shack","name":"Shack","members":["wall-a","wall-b"]}],
            "objects":[
              {"id":"mannequin","center":[10,0.9,0],"size":[0.5,1.8,0.3],"color":[200,200,200],"solid":true},
              {"id":"wall-a","center":[-5,1.5,0],"size":[0.2,3,4],"color":[90,90,90],"solid":true},
              {"id":"wall-b","center":[-1,1.5,0],"size":[0.2,3,4],"color":[90,90,90],"solid":true}]}"#,
        )
        .unwrap()
    };
    let mut view = demo_view(false);
    view.review = Arc::new(steelgum::review::SceneReview::new(scene(), scene()));
    view.focus = true;
    let size = [800, 600];
    let orbit = Orbit::default();

    view.selection = Some("mannequin".into());
    let target = orbit.target(&view);
    assert!(
        (target - Vec3::new(10., 0.9, 0.)).length() < 1e-4,
        "{target}"
    );
    let eye = camera_position(&view, orbit, size);
    // The 1.8 m figure fills most of the 45 degree view height.
    let share = 1.8 / (2. * (eye - target).length() * perspective_tangent(DEFAULT_FOV));
    assert!(
        (0.6..0.9).contains(&share),
        "the figure fills {share} of the view"
    );

    view.selection = Some("shack".into());
    assert!(view.focused_object_ids().any(|id| id == "wall-b"));
    assert!(!view.focused_object_ids().any(|id| id == "mannequin"));
    let target = orbit.target(&view);
    assert!(
        (target - Vec3::new(-3., 1.5, 0.)).length() < 1e-4,
        "{target}"
    );
}

#[test]
fn focus_frames_within_the_part_the_properties_pane_leaves_visible() {
    let scene = || {
        steelgum::scene_fixture::load(
            r#"{"version":2,
            "groups":[{"id":"yard","name":"Yard","members":["fence-a","fence-b"]}],
            "objects":[
              {"id":"fence-a","center":[-12,1,0],"size":[0.2,2,6],"color":[90,90,90],"solid":true},
              {"id":"fence-b","center":[12,1,0],"size":[0.2,2,6],"color":[90,90,90],"solid":true}]}"#,
        )
        .unwrap()
    };
    let mut view = demo_view(false);
    view.review = Arc::new(steelgum::review::SceneReview::new(scene(), scene()));
    view.focus = true;
    view.selection = Some("yard".into());
    view.covered_right = 0.35;
    let size = [1200, 700];
    let orbit = Orbit::default();
    let visible_width = 1200. * (1. - 0.35);

    // The group's centre sits in the middle of the visible part.
    let center = project(&view, orbit, size, Vec3::new(0., 1., 0.)).unwrap();
    assert!(
        center.abs_diff_eq(Vec2::new(visible_width / 2., 350.), 0.5),
        "centre drawn at {center}"
    );
    // Every corner of the wide group stays left of the pane.
    for x in [-12.1, 12.1] {
        for y in [0., 2.] {
            for z in [-3., 3.] {
                let corner = project(&view, orbit, size, Vec3::new(x, y, z)).unwrap();
                assert!(
                    (0. ..visible_width).contains(&corner.x),
                    "corner ({x}, {y}, {z}) drawn at {corner}"
                );
            }
        }
    }
    // Picking agrees with the drawn image.
    let frame = CameraFrame::from_view(&view, orbit, size);
    let (origin, direction) = frame.ray(size, center).unwrap();
    let toward = (Vec3::new(0., 1., 0.) - origin).normalize();
    assert!(
        direction.abs_diff_eq(toward, 1e-3),
        "{direction} vs {toward}"
    );

    // A right-click zoom centres the clicked point in the visible part too.
    let point = Vec3::new(8., 0., 2.);
    let cursor = project(&view, orbit, size, point).unwrap();
    let mut zoomed = orbit;
    zoomed.set_inspection_zoom(Some(Inspection::at_cursor(
        InspectionZoom::Four,
        cursor,
        size,
    )));
    let projected = project(&view, zoomed, size, point).unwrap();
    assert!(
        projected.abs_diff_eq(Vec2::new(visible_width / 2., 350.), 0.5),
        "zoomed point drawn at {projected}"
    );

    // Without the pane the same group centres in the whole view.
    view.covered_right = 0.;
    let center = project(&view, orbit, size, Vec3::new(0., 1., 0.)).unwrap();
    assert!(center.abs_diff_eq(Vec2::new(600., 350.), 0.5), "{center}");
}
