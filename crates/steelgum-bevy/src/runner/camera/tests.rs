//! The camera plugin in a bare app: no window or renderer, so it runs
//! without a GPU, as headless playtests do.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use bevy::camera::RenderTarget;
use bevy::camera::visibility::RenderLayers;
use serde_json::{Value, json};
use steelgum::camera::{CameraProfile, FovMode};
use steelgum::capture::{CaptureInterface, ShotList};
use steelgum::declaration::DeclarationBuilder;

use super::eyepiece;
use super::*;
use crate::runner::capture::ShotStage;
use crate::runner::logic::SceneLogic;
use crate::runner::state::{self, GameState};
use steelgum::camera::OrbitView;

fn profile() -> CameraProfile {
    let value = json!({
        "kind": "steelgum.camera-profile",
        "version": 4,
        "default_rig": "overview",
        "rigs": [
            {
                "id": "eyes",
                "view": {
                    "kind": "first_person",
                    "eye": {"kind": "subject"},
                    "offset": [0, 0, 0],
                    "hidden": {"regions": ["head"], "joints": ["head"], "joint_weight": 0.5}
                },
                "fov": {"default_degrees": 70, "aim_degrees": 50, "zoom_degrees": 20, "blend_seconds": 0},
                "near_clip": 0.02
            },
            {
                "id": "head",
                "view": {
                    "kind": "first_person",
                    "eye": {"kind": "joint", "joint": "head", "when_missing": "subject_eye"},
                    "offset": [0, 0, 0],
                    "hidden": {"regions": [], "joints": [], "joint_weight": 0.5}
                },
                "fov": {"default_degrees": 70, "aim_degrees": 50, "zoom_degrees": 20, "blend_seconds": 0},
                "near_clip": 0.02
            },
            {
                "id": "sight",
                "view": {
                    "kind": "first_person",
                    "eye": {"kind": "subject_point", "point": "eye", "when_missing": "subject_eye"},
                    "offset": [0, 0, 0],
                    "hidden": {"regions": [], "joints": [], "joint_weight": 0.5}
                },
                "fov": {"default_degrees": 70, "aim_degrees": 50, "zoom_degrees": 20, "blend_seconds": 0},
                "near_clip": 0.02
            },
            {
                "id": "rover",
                "view": {
                    "kind": "first_person",
                    "eye": {"kind": "mount", "object": "rover", "offset": [0, 0.5, -0.2], "look": "mount"},
                    "offset": [0, 0, 0],
                    "hidden": {"regions": [], "joints": [], "joint_weight": 0.5}
                },
                "fov": {"default_degrees": 70, "aim_degrees": 50, "zoom_degrees": 20, "blend_seconds": 0},
                "near_clip": 0.02
            },
            {
                "id": "close",
                "view": {
                    "kind": "shoulder",
                    "pivot": {"kind": "subject"},
                    "offset": [0.4, 0.35, 1.6],
                    "aim_offset": [0.35, 0.25, 1.0],
                    "aim_blend_seconds": 0,
                    "pitch_limits_degrees": [-60, 60],
                    "probe_radius": 0.12,
                    "ease_out_seconds": 0,
                    "converge_metres": [0.5, 50],
                    "converge_seconds": 0,
                    "hide_subject_metres": 5,
                    "fallback": {"kind": "pull_in"}
                },
                "fov": {"default_degrees": 60, "aim_degrees": 50, "zoom_degrees": 50, "blend_seconds": 0},
                "near_clip": 0.05
            },
            {
                "id": "overview",
                "view": {
                    "kind": "orbit",
                    "center": {"kind": "point", "position": [0, 0, 0]},
                    "distance": 10,
                    "yaw_degrees": 0,
                    "pitch_degrees": 45,
                    "follows_view": false,
                    "pitch_limits_degrees": [-89, 89],
                    "framing_offset": 0.0,
                    "distance_limits_metres": [2, 20],
                    "pull_in": {"kind": "none"}
                },
                "fov": {"default_degrees": 50, "aim_degrees": 50, "zoom_degrees": 50, "blend_seconds": 0},
                "near_clip": 0.1
            }
        ],
        "lenses": [{
            "id": "optic",
            "view": {"kind": "active_camera"},
            "fov_degrees": 70,
            "magnification": 4,
            "near_clip": 0.05,
            "target_size": [256, 128],
            "display": {"kind": "overlay", "screen_fraction": 0.7, "eyepiece": {"kind": "round", "surround_color": [0, 0, 0], "reticle": {"kind": "none"}}},
            "shown": {"kind": "fov_mode", "mode": "zoom"}
        }]
    });
    serde_json::from_value(value).expect("a profile")
}

/// A bare app with the camera plugin, a subject standing at `[1, 0, 2]`
/// with its eye 1.5 m up, looking along -Z, and the state the runner publishes.
fn app(renders: bool) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Mesh>()
        .init_asset::<Image>()
        .init_asset::<StandardMaterial>();
    let declaration = DeclarationBuilder::default()
        .state(steelgum::camera::RIG_STATE)
        .state(steelgum::camera::FOV_MODE_STATE)
        .state(steelgum::camera::EYE_STATE)
        .state(steelgum::camera::INSIDE_SUBJECT_STATE)
        .build()
        .expect("a declaration");
    app.insert_resource(GameState::new(Arc::new(declaration)));
    state::configure(&mut app);
    app.add_plugins(CameraPlugin::new(
        Some((Some(PathBuf::from("camera.json")), profile())),
        renders,
    ));
    app.world_mut().spawn((
        CameraSubject {
            eye_height: 1.5,
            look: SubjectLook::Facing,
            joints: JointSearch::Subject,
            points: BTreeMap::new(),
        },
        Transform::from_xyz(1., 0., 2.),
    ));
    app.update();
    app
}

fn camera(app: &mut App) -> (Transform, RenderLayers, Projection) {
    let mut query = app
        .world_mut()
        .query_filtered::<(&Transform, &RenderLayers, &Projection), With<RigCamera>>();
    let (transform, layers, projection) = query.single(app.world()).expect("one rig camera");
    (*transform, layers.clone(), projection.clone())
}

fn published(app: &App, key: &str) -> Option<Value> {
    app.world().resource::<GameState>().get(key).cloned()
}

#[test]
fn the_runner_starts_on_the_default_rig_and_publishes_it() {
    let mut app = app(false);
    let (transform, _, _) = camera(&mut app);
    // 10 m from the origin, 45° up, looking down at it.
    let side = 10. * 45f32.to_radians().sin();
    assert!(transform.translation.distance(Vec3::new(0., side, side)) < 1e-3);
    assert_eq!(published(&app, "camera.rig"), Some(json!("overview")));
    assert_eq!(published(&app, "camera.fov_mode"), Some(json!("default")));
}

#[test]
fn a_request_switches_rig_and_mode() {
    let mut app = app(false);
    app.world_mut()
        .write_message(CameraRequest::UseRig("eyes".into()));
    app.world_mut()
        .write_message(CameraRequest::UseMode(FovMode::Aim));
    app.update();
    let (transform, _, projection) = camera(&mut app);
    assert!(transform.translation.distance(Vec3::new(1., 1.5, 2.)) < 1e-4);
    let Projection::Perspective(perspective) = projection else {
        panic!("a perspective camera");
    };
    assert!((perspective.fov - 50f32.to_radians()).abs() < 1e-5);
    assert_eq!(perspective.near, 0.02);
    assert_eq!(app.world().resource::<ActiveCamera>().rig(), "eyes");
    assert_eq!(published(&app, "camera.fov_mode"), Some(json!("aim")));
    // An unknown rig is refused and the camera stays.
    app.world_mut()
        .write_message(CameraRequest::UseRig("drone".into()));
    app.update();
    assert_eq!(app.world().resource::<ActiveCamera>().rig(), "eyes");
}

#[test]
fn a_first_person_rig_leaves_out_its_hidden_regions() {
    let plan = LayerPlan::new(&profile());
    let head = plan.region("head").expect("a head layer");
    let full_body = plan.full_body().expect("a full-body layer");
    let [(_, trimmed)] = plan.joint_sets() else {
        panic!("one set of hidden joints");
    };
    let profile = profile();
    let eyes = plan.camera(profile.rig("eyes").expect("eyes"));
    let overview = plan.camera(profile.rig("overview").expect("overview"));
    assert!(eyes.intersects(&RenderLayers::layer(0)));
    assert!(!eyes.intersects(&RenderLayers::layer(head)));
    assert!(!eyes.intersects(&RenderLayers::layer(full_body)));
    assert!(eyes.intersects(&RenderLayers::layer(*trimmed)));
    assert!(overview.intersects(&RenderLayers::layer(head)));
    assert!(overview.intersects(&RenderLayers::layer(full_body)));
    assert!(!overview.intersects(&RenderLayers::layer(*trimmed)));
    assert_eq!(plan.lit(), [head, full_body]);
    assert_eq!(plan.region("tail"), None);
    // A marked mesh moves to its region's layer, and the rig camera follows the rig.
    let mut app = app(false);
    let mesh = app.world_mut().spawn(CameraRegion("head".into())).id();
    app.world_mut()
        .write_message(CameraRequest::UseRig("eyes".into()));
    app.update();
    assert_eq!(
        app.world().get::<RenderLayers>(mesh),
        Some(&RenderLayers::layer(head))
    );
    assert_eq!(camera(&mut app).1, eyes);
}

#[test]
fn a_lens_draws_into_an_image_of_its_size_while_shown() {
    let mut app = app(true);
    let mut lenses = app
        .world_mut()
        .query::<(&LensCamera, &Camera, &RenderTarget, &Projection)>();
    let (lens, camera, target, projection) = lenses.single(app.world()).expect("one lens camera");
    assert_eq!(lens.lens, "optic");
    assert!(!camera.is_active, "the optic draws only in zoom");
    let RenderTarget::Image(target) = target else {
        panic!("the lens draws into an image");
    };
    let images = app.world().resource::<Assets<Image>>();
    let image = images.get(&target.handle).expect("the lens image");
    assert_eq!(image.size(), UVec2::new(256, 128));
    let Projection::Perspective(perspective) = projection else {
        panic!("a perspective lens");
    };
    let expected = profile().lenses[0].magnified_fov_degrees().to_radians();
    assert!((perspective.fov - expected).abs() < 1e-6);
    app.world_mut()
        .write_message(CameraRequest::UseMode(FovMode::Zoom));
    app.update();
    let camera = lenses.single(app.world()).expect("one lens camera").1;
    assert!(camera.is_active);
}

#[test]
fn a_capture_shot_shows_its_named_rig_headless() {
    let mut app = app(false);
    let interface = CaptureInterface {
        offscreen: false,
        shot_fields: Vec::new(),
        orbit_targets: Vec::new(),
        motions: Vec::new(),
        rigs: vec!["eyes".into(), "overview".into()],
    };
    let list = ShotList::parse(
        r#"{"kind": "steelgum.capture-shot-list", "version": 2, "offscreen": false, "shots": [
            {"name": "eyes", "position": [1, 2], "rig": "eyes"},
            {"name": "plain", "position": [1, 2]}]}"#,
        &interface,
    )
    .expect("a shot list");
    let stage = |shot: &steelgum::capture::Shot| ShotStage {
        shot: shot.clone(),
        frame: 0,
        first: false,
    };
    app.insert_resource(stage(&list.shots[0]));
    app.update();
    assert_eq!(published(&app, "camera.rig"), Some(json!("eyes")));
    let (transform, _, _) = camera(&mut app);
    assert!(transform.translation.distance(Vec3::new(1., 1.5, 2.)) < 1e-4);
    // A shot without a rig goes back to the default one.
    app.insert_resource(stage(&list.shots[1]));
    app.update();
    assert_eq!(published(&app, "camera.rig"), Some(json!("overview")));
}

#[test]
fn a_game_without_a_project_profile_runs_with_its_default_one() {
    let mut setup = crate::runner::GameSetup::default();
    assert_eq!(chosen_profile(&setup, None), Ok(None));
    setup.default_camera(include_str!(
        "../../../../../schemas/steelgum.camera-profile/example.json"
    ));
    let (path, profile) = chosen_profile(&setup, None)
        .expect("a valid default profile")
        .expect("the default profile");
    assert_eq!(path, None);
    assert_eq!(profile.default_rig, "first_person");
    setup.default_camera(r#"{"kind": "steelgum.camera-profile", "version": 1}"#);
    let problem = chosen_profile(&setup, None).expect_err("an invalid default profile");
    assert!(problem.contains("default camera profile"), "{problem}");
}

/// A project whose range scene draws out to 1,500 m.
fn ranged_session() -> crate::runner::session::Session {
    let older = json!({
        "version": 1,
        "name": "Range",
        "scene": "scenes/range.json",
        "rendering": {
            "environment": {
                "background": [100, 140, 160],
                "ambient_brightness": 300.0,
                "sun_illuminance": 7000.0,
                "sun_from": [3.0, 8.0, 5.0],
                "sun_shadows": false
            },
            "scenes": [{"scene": "scenes/range.json", "far_clip": 1500.0}]
        }
    });
    let manifest: steelgum::project::ProjectManifest =
        serde_json::from_str(&steelgum::scene_fixture::manifest(&older.to_string(), &[]))
            .expect("a manifest");
    crate::runner::session::Session {
        project: Some(crate::runner::session::Project {
            root: PathBuf::from("."),
            manifest: Arc::new(manifest),
        }),
        scene: None,
        mode: crate::runner::session::RunMode::Play,
    }
}

fn displayed(path: &str) -> crate::scene::DisplayedScene {
    let scene = steelgum::Scene::from_json(&steelgum::scene_fixture::upgrade(
        r#"{"version": 6, "objects": []}"#,
        path,
    ))
    .expect("a scene");
    crate::scene::DisplayedScene::new(path, Arc::new(scene))
}

/// The far planes of the rig camera and every lens camera.
fn far_planes(app: &mut App) -> Vec<f32> {
    let mut query = app
        .world_mut()
        .query_filtered::<&Projection, Or<(With<RigCamera>, With<LensCamera>)>>();
    query
        .iter(app.world())
        .map(|projection| match projection {
            Projection::Perspective(perspective) => perspective.far,
            _ => panic!("a perspective camera"),
        })
        .collect()
}

#[test]
fn the_rig_and_lens_cameras_draw_to_the_scene_far_clip() {
    let mut app = app(true);
    app.insert_resource(ranged_session())
        .insert_resource(displayed("scenes/range.json"));
    app.update();
    let planes = far_planes(&mut app);
    assert_eq!(planes.len(), 2, "the rig camera and the optic");
    assert!(planes.iter().all(|far| *far == 1500.), "{planes:?}");
    // A room without its own far clip draws to the default distance.
    app.insert_resource(displayed("scenes/hall.json"));
    app.update();
    let planes = far_planes(&mut app);
    assert!(
        planes
            .iter()
            .all(|far| *far == steelgum::rendering::DEFAULT_FAR_CLIP),
        "{planes:?}"
    );
}

#[test]
fn a_subject_looks_by_its_own_angles_and_finds_joints_on_its_body() {
    let mut app = app(false);
    // A posed body apart from the subject, with its head joint.
    let body = app
        .world_mut()
        .spawn((Transform::default(), GlobalTransform::default()))
        .with_children(|body| {
            body.spawn((
                Name::new("head"),
                Transform::default(),
                GlobalTransform::from_xyz(4., 1.7, 5.),
            ));
        })
        .id();
    let subject = app
        .world_mut()
        .query_filtered::<Entity, With<CameraSubject>>()
        .single(app.world())
        .expect("one subject");
    app.world_mut().entity_mut(subject).insert(CameraSubject {
        eye_height: 1.5,
        look: SubjectLook::Degrees([30., -10.]),
        joints: JointSearch::Under(body),
        points: BTreeMap::new(),
    });
    app.world_mut()
        .write_message(CameraRequest::UseRig("head".into()));
    app.update();
    let active = app.world().resource::<ActiveCamera>();
    assert_eq!(active.input().look_degrees, [30., -10.]);
    let (transform, _, _) = camera(&mut app);
    assert!(
        transform.translation.distance(Vec3::new(4., 1.7, 5.)) < 1e-4,
        "{transform:?}"
    );
    let [yaw, pitch] = steelgum::camera::yaw_pitch(transform.rotation);
    assert!((yaw - 30.).abs() < 1e-3 && (pitch + 10.).abs() < 1e-3);
    assert_eq!(published(&app, "camera.eye"), Some(json!("joint")));
}

#[test]
fn a_missing_joint_falls_back_to_the_eye_height_and_says_so() {
    let mut app = app(false);
    app.world_mut()
        .write_message(CameraRequest::UseRig("head".into()));
    app.update();
    // The subject has no head joint: its eye is 1.5 m above its origin.
    let (transform, _, _) = camera(&mut app);
    assert!(transform.translation.distance(Vec3::new(1., 1.5, 2.)) < 1e-4);
    assert_eq!(published(&app, "camera.eye"), Some(json!("missing")));
}

#[test]
fn a_camera_pulled_inside_the_body_hides_the_subject_and_says_so() {
    let mut app = app(false);
    let plan = app.world().resource::<LayerPlan>().clone();
    let full_body = plan.full_body().expect("a full-body layer");
    let head = plan.region("head").expect("a head layer");
    assert_eq!(published(&app, "camera.inside_subject"), Some(json!(false)));
    // The close rig counts any camera within 5 m of its pivot as inside.
    app.world_mut()
        .write_message(CameraRequest::UseRig("close".into()));
    app.update();
    let (_, layers, _) = camera(&mut app);
    assert_eq!(layers, plan.inside());
    assert!(!layers.intersects(&RenderLayers::layer(full_body)));
    assert!(!layers.intersects(&RenderLayers::layer(head)));
    assert!(
        app.world()
            .resource::<ActiveCamera>()
            .pose()
            .is_some_and(|pose| pose.inside_subject)
    );
    assert_eq!(published(&app, "camera.inside_subject"), Some(json!(true)));
    // Back on the overview the subject shows again.
    app.world_mut()
        .write_message(CameraRequest::UseRig("overview".into()));
    app.update();
    let (_, layers, _) = camera(&mut app);
    assert!(layers.intersects(&RenderLayers::layer(full_body)));
    assert_eq!(published(&app, "camera.inside_subject"), Some(json!(false)));
}

#[test]
fn a_mount_rig_rides_a_scene_object_and_leaves_the_subject_alone() {
    let mut app = app(false);
    // A rover turned to face -X, which a rig request mounts the eye on.
    let scene = steelgum::scene_fixture::load(
        r#"{"version": 6, "objects": [
            {"id": "rover", "center": [10, 1, 0], "size": [2, 1, 3], "rotation": [0, 90, 0], "color": [90, 90, 90], "solid": false}
        ]}"#,
    )
    .expect("a scene");
    let logic = SceneLogic::new(Arc::new(scene), None).expect("scene logic");
    app.insert_resource(logic);
    app.world_mut()
        .write_message(CameraRequest::UseRig("rover".into()));
    app.update();
    let (transform, _, _) = camera(&mut app);
    // 0.5 m up and 0.2 m forward along the rover, looking along its facing.
    assert!(
        transform.translation.distance(Vec3::new(9.8, 1.5, 0.)) < 1e-4,
        "{transform:?}"
    );
    assert!((transform.rotation * Vec3::NEG_Z).distance(Vec3::NEG_X) < 1e-4);
    assert_eq!(published(&app, "camera.eye"), Some(json!("mount")));
    let subject = app
        .world_mut()
        .query_filtered::<&Transform, With<CameraSubject>>()
        .single(app.world())
        .expect("one subject");
    assert_eq!(subject.translation, Vec3::new(1., 0., 2.));
}

#[test]
fn an_orbit_request_turns_the_orbit_rig_until_the_rig_changes() {
    let mut app = app(false);
    // From the left (yaw 90 looks towards -X), level, 4 m from the origin.
    let left = OrbitView {
        yaw_degrees: 90.,
        pitch_degrees: 0.,
        distance: 4.,
        center_offset: [0., 0., 0.],
    };
    app.world_mut().write_message(CameraRequest::Orbit(left));
    app.update();
    let (transform, _, _) = camera(&mut app);
    assert!(
        transform.translation.distance(Vec3::new(4., 0., 0.)) < 1e-4,
        "{transform:?}"
    );
    // Leaving the rig drops the view; coming back shows the rig as authored.
    for rig in ["eyes", "overview"] {
        app.world_mut()
            .write_message(CameraRequest::UseRig(rig.into()));
        app.update();
    }
    assert_eq!(app.world().resource::<ActiveCamera>().input().orbit, None);
    let side = 10. * 45f32.to_radians().sin();
    let (transform, _, _) = camera(&mut app);
    assert!(transform.translation.distance(Vec3::new(0., side, side)) < 1e-3);
    // A rig that is not an orbit refuses the request.
    app.world_mut()
        .write_message(CameraRequest::UseRig("eyes".into()));
    app.world_mut().write_message(CameraRequest::Orbit(left));
    app.update();
    assert_eq!(app.world().resource::<ActiveCamera>().input().orbit, None);
}

#[test]
fn a_capture_shot_shows_an_orbit_rig_from_its_rig_orbit() {
    let mut app = app(false);
    let interface = CaptureInterface {
        offscreen: false,
        shot_fields: Vec::new(),
        orbit_targets: Vec::new(),
        motions: Vec::new(),
        rigs: vec!["overview".into()],
    };
    let list = ShotList::parse(
        r#"{"kind": "steelgum.capture-shot-list", "version": 2, "offscreen": false, "shots": [{"name": "side", "position": [1, 2], "rig": "overview",
            "rig_orbit": {"yaw_degrees": 90, "pitch_degrees": 0, "distance": 3, "center_offset": [0, 0, 0]}}]}"#,
        &interface,
    )
    .expect("a shot list");
    app.insert_resource(ShotStage {
        shot: list.shots[0].clone(),
        frame: 0,
        first: false,
    });
    app.update();
    let (transform, _, _) = camera(&mut app);
    assert!(
        transform.translation.distance(Vec3::new(3., 0., 0.)) < 1e-4,
        "{transform:?}"
    );
}

#[test]
fn a_lens_magnification_request_narrows_the_lens_within_its_range() {
    let mut app = app(true);
    let fov = |app: &mut App| {
        let mut lenses = app.world_mut().query::<(&LensCamera, &Projection)>();
        match lenses.single(app.world()).expect("one lens camera").1 {
            Projection::Perspective(perspective) => perspective.fov,
            _ => panic!("a perspective lens"),
        }
    };
    let optic = profile().lenses[0].clone();
    app.world_mut()
        .write_message(CameraRequest::LensMagnification {
            lens: "optic".into(),
            magnification: 8.,
        });
    app.update();
    assert!((fov(&mut app) - optic.fov_degrees_at(8.).to_radians()).abs() < 1e-6);
    assert_eq!(
        app.world().resource::<ActiveCamera>().magnification(&optic),
        8.
    );
    // An unknown lens and a magnification out of range are refused.
    for (lens, magnification) in [("mirror", 2.), ("optic", 0.5), ("optic", f32::NAN)] {
        app.world_mut()
            .write_message(CameraRequest::LensMagnification {
                lens: lens.into(),
                magnification,
            });
        app.update();
        assert_eq!(
            app.world().resource::<ActiveCamera>().magnification(&optic),
            8.
        );
    }
}

#[test]
fn a_round_eyepiece_frames_the_lens_picture_in_a_surround() {
    let mut app = app(true);
    let mut parts: Vec<_> = app
        .world_mut()
        .query::<(&eyepiece::LensOverlay, &Visibility)>()
        .iter(app.world())
        .map(|(overlay, visibility)| (overlay.part, *visibility))
        .collect();
    parts.sort_by_key(|(part, _)| format!("{part:?}"));
    assert_eq!(
        parts,
        [
            (eyepiece::OverlayPart::Mask, Visibility::Hidden),
            (eyepiece::OverlayPart::Picture, Visibility::Hidden),
            (eyepiece::OverlayPart::Surround, Visibility::Hidden),
        ]
    );
    let surround = eyepiece::OverlayPart::Surround.size(Vec2::new(1920., 1080.), 756.);
    assert_eq!(surround, Vec2::new(1920., 1080.));
    let mask = eyepiece::OverlayPart::Mask.size(Vec2::new(1920., 1080.), 756.);
    assert_eq!(mask, Vec2::splat(756.));
}

#[test]
fn a_subject_point_eye_follows_the_point_the_game_supplies_each_frame() {
    let mut app = app(false);
    app.world_mut()
        .write_message(CameraRequest::UseRig("sight".into()));
    app.update();
    // Nothing supplied yet: the eye height stands in, and says so.
    let (transform, _, _) = camera(&mut app);
    assert!(transform.translation.distance(Vec3::new(1., 1.5, 2.)) < 1e-4);
    assert_eq!(published(&app, "camera.eye"), Some(json!("missing")));
    // The game supplies an eye on a held item's sight line, frame by frame.
    let subject = app
        .world_mut()
        .query_filtered::<Entity, With<CameraSubject>>()
        .single(app.world())
        .expect("one subject");
    for sight in [Vec3::new(1.1, 1.45, 1.7), Vec3::new(1.05, 1.4, 1.65)] {
        app.world_mut()
            .get_mut::<CameraSubject>(subject)
            .expect("the subject")
            .points
            .insert("eye".into(), sight);
        app.update();
        let (transform, _, _) = camera(&mut app);
        assert!(
            transform.translation.distance(sight) < 1e-4,
            "{transform:?}"
        );
        assert_eq!(published(&app, "camera.eye"), Some(json!("subject_point")));
    }
}
