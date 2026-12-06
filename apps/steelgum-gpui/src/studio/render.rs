//! An offscreen Bevy app that renders one subject on a plain background.
//!
//! It runs in its own short-lived process (see `studio::run_job`), renders
//! into an image target without any window, and reads each view back with
//! Bevy's screenshot readback.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail, ensure};
use bevy::app::{PluginsState, TerminalCtrlCHandlerPlugin};
use bevy::camera::RenderTarget;
use bevy::camera::primitives::Aabb;
use bevy::ecs as bevy_ecs;
use bevy::input::InputPlugin;
use bevy::light::EnvironmentMapLight;
use bevy::log::{Level, LogPlugin};
use bevy::prelude::*;
use bevy::render::RenderPlugin;
use bevy::render::pipelined_rendering::PipelinedRenderingPlugin;
use bevy::render::render_resource::{TextureFormat, TextureUsages};
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::window::ExitCondition;
use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
use steelgum::rendering::model::StaticModel;
use steelgum_bevy::scene::{
    SceneAssets, SurfaceMaterials, authored_rotation, scene_mesh, static_model_parts,
};
use steelgum_model::static_model;

use super::camera::{Bounds, Pose, Projection};
use super::request::{Job, Piece};
use steelgum_bevy::scene::PreviewMaterials;
use steelgum_platform::error_chain::ErrorChain;

const CAPTURE_FRAMES: usize = 600;
/// Frames after spawning for the subject's meshes to gain transforms and bounds.
const SETTLE_FRAMES: usize = 4;
/// The studio environment's brightness in candela per square metre.
const ENVIRONMENT_NITS: f32 = 900.;

#[derive(Component)]
struct StudioCamera;

/// The bounding box overlay drawn each frame when requested.
#[derive(Resource)]
struct Overlay(Bounds);

/// One rendered view.
pub(super) struct Shot {
    pub(super) name: String,
    pub(super) png: Vec<u8>,
}

pub(super) struct Rendered {
    pub(super) bounds: Bounds,
    pub(super) shots: Vec<Shot>,
}

pub(super) fn render(job: &Job) -> Result<Rendered> {
    let mut app = studio_app(&job.root, job.size, job.background)?;
    app.add_systems(Update, draw_overlay);
    spawn_pieces(&mut app, job)?;
    for _ in 0..SETTLE_FRAMES {
        app.update();
    }
    let bounds = subject_bounds(app.world_mut())?;
    if job.show_bounds {
        app.insert_resource(Overlay(bounds));
    }
    let mut shots = Vec::with_capacity(job.views.len());
    for view in &job.views {
        place_camera(app.world_mut(), job.camera(view, &bounds))?;
        let png = anyhow::Context::with_context(capture(&mut app), || {
            format!("Rendering view {}", view.name)
        })?;
        shots.push(Shot {
            name: view.name.clone(),
            png,
        });
    }
    Ok(Rendered { bounds, shots })
}

/// A windowless app that renders `size` pixels on a `background` colour,
/// with studio lights that follow its one camera. Preview parts read
/// their textures from the project at `root`.
pub(super) fn studio_app(
    root: &std::path::Path,
    size: [u32; 2],
    background: [u8; 3],
) -> Result<App> {
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins
            .set(WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                ..default()
            })
            .set(RenderPlugin {
                synchronous_pipeline_compilation: true,
                ..default()
            })
            .set(LogPlugin {
                level: Level::WARN,
                ..default()
            })
            .disable::<PipelinedRenderingPlugin>()
            .disable::<TerminalCtrlCHandlerPlugin>()
            .disable::<InputPlugin>(),
    );
    // The renderer creates its GPU device on a task; wait for it like `App::run` does.
    while app.plugins_state() == PluginsState::Adding {
        bevy::tasks::tick_global_task_pools_on_main_thread();
        std::thread::sleep(Duration::from_millis(1));
    }
    app.finish();
    app.cleanup();

    let [r, g, b] = background;
    app.insert_resource(ClearColor(Color::srgb_u8(r, g, b)));
    let files = Context::context(
        steelgum::identity::project_files::ProjectFiles::load(root),
        "Reading the project's file UUIDs",
    )?;
    app.insert_resource(PreviewMaterials::new(root, files));
    let [width, height] = size;
    let mut target = Image::new_target_texture(width, height, TextureFormat::Rgba8UnormSrgb, None);
    target.texture_descriptor.usage |= TextureUsages::COPY_SRC;
    let world = app.world_mut();
    let target = world.resource_mut::<Assets<Image>>().add(target);
    let camera = world
        .spawn((
            Camera3d::default(),
            RenderTarget::from(target),
            StudioCamera,
            Transform::default(),
        ))
        .id();
    studio_lighting(world, camera);
    Ok(app)
}

/// The studio's lighting, which isolated renders, strips and the Asset
/// Studio's live view share, so a material looks the same in each.
///
/// Three directional lights follow `camera`, so every view is lit from
/// the same angles: a key high on the left, a fill low on the right and a
/// rim behind the subject. A sky-to-ground gradient environment lights
/// what they miss and gives metal and gloss something to reflect: pale
/// sky above, a neutral horizon and a darker ground below.
pub(crate) fn studio_lighting(world: &mut World, camera: Entity) {
    for (illuminance, from) in [
        (6000., Vec3::new(-1.2, 1.6, 1.4)), // key, high on the left
        (2200., Vec3::new(1.5, 0.3, 1.0)),  // fill, low on the right
        (2800., Vec3::new(0.3, 1.0, -1.6)), // rim, behind the subject
    ] {
        world.spawn((
            DirectionalLight {
                illuminance,
                shadow_maps_enabled: false,
                ..default()
            },
            Transform::from_translation(from).looking_at(Vec3::ZERO, Vec3::Y),
            ChildOf(camera),
        ));
    }
    // The environment takes the place of flat ambient light.
    world.insert_resource(GlobalAmbientLight::NONE);
    let environment = EnvironmentMapLight {
        intensity: ENVIRONMENT_NITS,
        ..EnvironmentMapLight::hemispherical_gradient(
            &mut world.resource_mut::<Assets<Image>>(),
            Color::srgb(0.78, 0.84, 0.92),
            Color::srgb(0.62, 0.62, 0.6),
            Color::srgb(0.24, 0.22, 0.2),
        )
    };
    world.entity_mut(camera).insert(environment);
}

fn spawn_pieces(app: &mut App, job: &Job) -> Result<()> {
    let world = app.world_mut();
    let cube = world
        .resource_mut::<Assets<Mesh>>()
        .add(Cuboid::new(1., 1., 1.));
    let surfaces = match job.materials.clone() {
        Some(library) => SurfaceMaterials::load(
            &job.root,
            std::sync::Arc::new(library),
            &mut world.resource_mut::<Assets<Image>>(),
        )?,
        None => SurfaceMaterials::default(),
    };
    for piece in &job.pieces {
        let reading = |path: &std::path::Path| format!("Reading {}", path.display());
        let drawing = |path: &std::path::Path| format!("Drawing {}", path.display());
        match piece {
            Piece::Gltf {
                path,
                origin,
                rotation,
            } => {
                // Drawn in its rest pose by the one reader of bound models,
                // through the same skinning and materials as posed renders.
                let model = static_model::read(&job.root, path)?;
                let placement = placed(*origin, *rotation);
                Context::with_context(spawn_static(world, model, placement), || drawing(path))?;
            }
            Piece::Preview {
                path,
                origin,
                rotation,
            } => {
                let model = Context::with_context(StaticModel::read(path), || reading(path))?;
                let placement = placed(*origin, *rotation);
                Context::with_context(spawn_static(world, model, placement), || drawing(path))?;
            }
            Piece::Posed { path } => {
                // Written by the MCP server for this job, so the preview size limit does not apply.
                let bytes = Context::with_context(std::fs::read(path), || reading(path))?;
                let model = Context::with_context(StaticModel::parse(&bytes), || reading(path))?;
                Context::with_context(spawn_static(world, model, Transform::IDENTITY), || {
                    drawing(path)
                })?;
            }
            Piece::Box {
                center,
                size,
                color,
                rotation,
                material,
            } => {
                let object = steelgum::SceneObject {
                    id: "studio-box".into(),
                    uuid: steelgum::Uuid::mint(),
                    name: None,
                    center: *center,
                    size: *size,
                    color: *color,
                    blocks: steelgum::CollisionLayers::ALL,
                    behavior: None,
                    properties: Default::default(),
                    material: *material,
                    light: None,
                    rotation: *rotation,
                    mover: None,
                    interactable: None,
                };
                let bundle = world.resource_scope(|world, mut meshes: Mut<Assets<Mesh>>| {
                    scene_mesh(
                        &object,
                        &mut SceneAssets {
                            cube: cube.clone(),
                            meshes: &mut meshes,
                            materials: &mut world.resource_mut::<Assets<StandardMaterial>>(),
                            surfaces: &surfaces,
                        },
                        false,
                    )
                });
                world.spawn(bundle);
            }
        }
    }
    Ok(())
}

/// A bound model's place: its origin, turned with its object's authored
/// rotation, as `steelgum_bevy::scene::bound_model_transform` places it in
/// the viewport and the runner.
fn placed(origin: [f32; 3], rotation: Option<[f32; 3]>) -> Transform {
    Transform::from_translation(Vec3::from_array(origin)).with_rotation(authored_rotation(rotation))
}

/// Spawn a static model's parts under one parent placed at `placement`,
/// and return the parent. The world holds the [`PreviewMaterials`] the
/// parts are drawn with.
pub(crate) fn spawn_static(
    world: &mut World,
    model: StaticModel,
    placement: Transform,
) -> Result<Entity> {
    let parts = static_model_parts(world, model, false)?;
    let parent = world.spawn((placement, Visibility::default())).id();
    for part in parts {
        world.spawn((part, Transform::IDENTITY, ChildOf(parent)));
    }
    Ok(parent)
}

/// The union of every subject mesh's world-space bounding box.
fn subject_bounds(world: &mut World) -> Result<Bounds> {
    let mut min = Vec3::INFINITY;
    let mut max = Vec3::NEG_INFINITY;
    let mut meshes = world.query_filtered::<(&Aabb, &GlobalTransform), With<Mesh3d>>();
    for (aabb, transform) in meshes.iter(world) {
        let (center, half) = (Vec3::from(aabb.center), Vec3::from(aabb.half_extents));
        for corner in 0..8 {
            let sign = Vec3::new(
                if corner & 1 == 0 { -1. } else { 1. },
                if corner & 2 == 0 { -1. } else { 1. },
                if corner & 4 == 0 { -1. } else { 1. },
            );
            let point = transform.transform_point(center + half * sign);
            min = min.min(point);
            max = max.max(point);
        }
    }
    ensure!(
        min.is_finite() && max.is_finite(),
        "The subject has no visible geometry"
    );
    Ok(Bounds {
        min: min.to_array(),
        max: max.to_array(),
    })
}

pub(super) fn place_camera(world: &mut World, pose: Pose) -> Result<()> {
    let mut cameras = world.query_filtered::<Entity, With<StudioCamera>>();
    let camera = cameras
        .single(world)
        .map_err(|_| anyhow!("The studio camera is missing"))?;
    world.entity_mut(camera).insert(camera_components(pose));
    Ok(())
}

/// The Bevy projection and transform that place a camera at `pose`.
pub(crate) fn camera_components(pose: Pose) -> (bevy::camera::Projection, Transform) {
    let projection = match pose.projection {
        Projection::Perspective { fov_y_radians } => {
            bevy::camera::Projection::Perspective(PerspectiveProjection {
                fov: fov_y_radians,
                near: pose.near,
                far: pose.far,
                ..default()
            })
        }
        Projection::Orthographic { height } => {
            bevy::camera::Projection::Orthographic(OrthographicProjection {
                scaling_mode: bevy::camera::ScalingMode::FixedVertical {
                    viewport_height: height,
                },
                near: pose.near,
                far: pose.far,
                ..OrthographicProjection::default_3d()
            })
        }
    };
    let transform = Transform::from_translation(Vec3::from_array(pose.eye))
        .looking_at(Vec3::from_array(pose.target), Vec3::from_array(pose.up));
    (projection, transform)
}

/// Render one frame of the studio camera and return it as a PNG.
pub(super) fn capture(app: &mut App) -> Result<Vec<u8>> {
    let target = {
        let world = app.world_mut();
        let mut cameras = world.query_filtered::<&RenderTarget, With<StudioCamera>>();
        let target = cameras
            .single(world)
            .map_err(|_| anyhow!("The studio camera is missing"))?;
        match target {
            RenderTarget::Image(image) => image.handle.clone(),
            _ => bail!("The studio camera does not render to an image"),
        }
    };
    let slot: Arc<Mutex<Option<Image>>> = Arc::default();
    let filled = Arc::clone(&slot);
    app.world_mut().spawn(Screenshot::image(target)).observe(
        move |captured: On<ScreenshotCaptured>| {
            if let Ok(mut slot) = filled.lock() {
                *slot = Some(captured.image.clone());
            }
        },
    );
    for _ in 0..CAPTURE_FRAMES {
        app.update();
        let image = slot
            .lock()
            .map_err(|_| anyhow!("The screenshot readback failed"))?
            .take();
        if let Some(image) = image {
            return encode(&image);
        }
    }
    bail!("No frame arrived after {CAPTURE_FRAMES} updates")
}

fn encode(image: &Image) -> Result<Vec<u8>> {
    let (width, height) = (image.width(), image.height());
    let mut pixels = image
        .data
        .clone()
        .ok_or_else(|| anyhow!("The screenshot has no pixel data"))?;
    match image.texture_descriptor.format {
        TextureFormat::Rgba8UnormSrgb | TextureFormat::Rgba8Unorm => {}
        TextureFormat::Bgra8UnormSrgb | TextureFormat::Bgra8Unorm => {
            for pixel in pixels.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
        }
        format => bail!("Unsupported screenshot format {format:?}"),
    }
    // The background is opaque; drop alpha the renderer may leave below 1.
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(&pixels, width, height, ExtendedColorType::Rgba8)
        .map_err(|error| anyhow!("Could not encode the render: {}", ErrorChain(&error)))?;
    Ok(png)
}

/// Draw the subject's bounding box and world axes from its minimum corner.
fn draw_overlay(overlay: Option<Res<Overlay>>, mut gizmos: Gizmos) {
    let Some(overlay) = overlay else {
        return;
    };
    let (min, max) = (
        Vec3::from_array(overlay.0.min),
        Vec3::from_array(overlay.0.max),
    );
    let size = max - min;
    gizmos.cube(
        Transform::from_translation((min + max) * 0.5).with_scale(size),
        Color::srgb(1., 0.8, 0.3),
    );
    let reach = size.max_element() * 0.25;
    for (axis, color) in [
        (Vec3::X, Color::srgb(0.9, 0.2, 0.25)),
        (Vec3::Y, Color::srgb(0.2, 0.75, 0.35)),
        (Vec3::Z, Color::srgb(0.2, 0.45, 0.95)),
    ] {
        gizmos.line(min, min + axis * reach, color);
    }
}
