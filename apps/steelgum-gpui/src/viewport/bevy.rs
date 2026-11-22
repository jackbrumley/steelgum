//! A same-device Bevy render target sampled directly by the GPUI canvas.
use std::sync::{Arc, Mutex};

use steelgum_bevy::scene::{
    EnclosureGuide, SceneLighting, SceneMesh, camera_style, enclosure_grid, scene_mesh,
};

use super::{EditMode, TransformHandle, TransformPreview, View};
use crate::settings::Shadows;
use anyhow::{Result, anyhow};
use bevy::app::{App as BevyApp, SubApps, TerminalCtrlCHandlerPlugin};
use bevy::asset::RenderAssetUsages;
use bevy::camera::RenderTarget;
use bevy::ecs as bevy_ecs;
use bevy::input::InputPlugin;
use bevy::light::{DirectionalLightShadowMap, NotShadowCaster};
use bevy::prelude::*;
use bevy::render::pipelined_rendering::PipelinedRenderingPlugin;
use bevy::render::render_asset::RenderAssets;
use bevy::render::renderer::{
    RenderAdapter, RenderAdapterInfo, RenderDevice, RenderInstance, RenderQueue,
};
use bevy::render::settings::RenderCreation;
use bevy::render::texture::GpuImage;
use bevy::render::{Render, RenderApp, RenderPlugin, RenderSystems};
use bevy::window::ExitCondition;

mod camera;
mod corners;
mod drag;
mod gizmo;
mod grid;
mod models;
mod presentation;
mod screenshot;
mod surface;
mod worker;
use super::{camera::Orbit, frame::FrameInput};
use camera::update_camera;
pub(super) use surface::Surface;

#[derive(Clone, Default, Resource)]
struct RenderedFrame(Arc<Mutex<Option<wgpu::TextureView>>>);

#[derive(Clone, Resource)]
struct Target(Handle<Image>);

#[derive(Component)]
struct SelectionEdge;

#[derive(Component)]
struct ReviewCamera;

#[derive(Resource)]
struct Cube(Handle<Mesh>);

#[derive(Resource)]
struct ArrowHead(Handle<Mesh>);

#[derive(Resource)]
struct OutlineMaterial(Handle<StandardMaterial>);

#[derive(Resource)]
struct GuideMaterials {
    axes: [Handle<StandardMaterial>; 3],
    target: Handle<StandardMaterial>,
    corner: Handle<StandardMaterial>,
}

struct Renderer {
    apps: SubApps,
    frame: RenderedFrame,
    camera: Entity,
    sun: Entity,
    size: [u32; 2],
    displayed: Option<View>,
    orbit: Orbit,
}

impl Renderer {
    fn new(device: Arc<wgpu::Device>, queue: Arc<wgpu::Queue>, size: [u32; 2]) -> Result<Self> {
        let creation = render_resources(&device, &queue)?;

        let mut app = BevyApp::new();
        app.add_plugins(
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: None,
                    exit_condition: ExitCondition::DontExit,
                    ..default()
                })
                .set(RenderPlugin {
                    render_creation: creation,
                    synchronous_pipeline_compilation: true,
                    ..default()
                })
                .disable::<PipelinedRenderingPlugin>()
                .disable::<TerminalCtrlCHandlerPlugin>()
                .disable::<InputPlugin>(),
        );

        let mut image = Image::new_uninit(
            extent(size),
            wgpu::TextureDimension::D2,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::RENDER_WORLD,
        );
        image.texture_descriptor.usage |=
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        let target = app.world_mut().resource_mut::<Assets<Image>>().add(image);
        let cube = app
            .world_mut()
            .resource_mut::<Assets<Mesh>>()
            .add(Cuboid::new(1., 1., 1.));
        let arrow_head = app
            .world_mut()
            .resource_mut::<Assets<Mesh>>()
            .add(Cone::new(0.1, gizmo::ARROW_HEAD_HEIGHT));
        app.insert_resource(ArrowHead(arrow_head));
        app.insert_resource(Cube(cube));
        let outline = app
            .world_mut()
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial {
                base_color: Color::srgb_u8(186, 181, 255),
                unlit: true,
                ..default()
            });
        app.insert_resource(OutlineMaterial(outline));
        let mut materials = app.world_mut().resource_mut::<Assets<StandardMaterial>>();
        let mut guide = |[r, g, b]: [u8; 3]| {
            materials.add(StandardMaterial {
                base_color: Color::srgb_u8(r, g, b),
                unlit: true,
                ..default()
            })
        };
        let guides = GuideMaterials {
            axes: [
                guide([212, 56, 64]),
                guide([46, 169, 91]),
                guide([47, 119, 224]),
            ],
            target: guide([255, 195, 75]),
            corner: guide([122, 84, 197]),
        };
        app.insert_resource(guides);
        let camera = app
            .world_mut()
            .spawn((
                Camera3d::default(),
                RenderTarget::from(target.clone()),
                ReviewCamera,
                Transform::default(),
            ))
            .id();
        let sun = app.world_mut().spawn_empty().id();
        app.insert_resource(Target(target.clone()));
        let frame = RenderedFrame::default();
        app.sub_app_mut(RenderApp)
            .insert_resource(Target(target))
            .insert_resource(frame.clone())
            .add_systems(Render, publish.in_set(RenderSystems::Render));

        app.finish();
        app.cleanup();
        let apps = std::mem::take(app.sub_apps_mut());
        Ok(Self {
            apps,
            frame,
            camera,
            sun,
            size,
            displayed: None,
            orbit: Orbit::default(),
        })
    }

    fn render_frame(&mut self, view: &View, size: [u32; 2], orbit: Orbit) -> Result<()> {
        let first_frame = self.displayed.is_none();
        let frame = FrameInput::new(view, orbit, size);
        let scene_changed = self.displayed.as_ref().is_none_or(|old| {
            !Arc::ptr_eq(&view.review, &old.review)
                || view.before != old.before
                || view.focus != old.focus
                || (view.focus && view.selection != old.selection)
        });
        let appearance_changed = self
            .displayed
            .as_ref()
            .is_none_or(|old| !view.same_rendering(old));
        let lighting_changed = self
            .displayed
            .as_ref()
            .is_none_or(|old| old.environment != view.environment);
        let flat_changed = self
            .displayed
            .as_ref()
            .is_some_and(|old| old.quality.flat_lighting != view.quality.flat_lighting);
        let overlays_changed = self.displayed.as_ref().is_some_and(|old| {
            old.quality.hide_editor_overlays != view.quality.hide_editor_overlays
        });
        let grid_tile = grid::tile(view, orbit, size);
        let grid_changed = scene_changed
            || appearance_changed
            || grid_tile
                != self
                    .displayed
                    .as_ref()
                    .and_then(|old| grid::tile(old, self.orbit, self.size));
        let selection_changed = self.displayed.as_ref().is_some_and(|old| {
            view.selection != old.selection
                || view.highlighted != old.highlighted
                || view.edit_mode != old.edit_mode
                || view.preview != old.preview
                || view.active_handle != old.active_handle
                || view.top_down != old.top_down
        });
        let projection_changed = self
            .displayed
            .as_ref()
            .is_some_and(|old| old.top_down != view.top_down);
        let shadows_changed = self
            .displayed
            .as_ref()
            .is_none_or(|old| old.quality.shadows != view.quality.shadows);
        let scale_changed = self
            .displayed
            .as_ref()
            .is_some_and(|old| old.quality.render_scale != view.quality.render_scale);
        let camera_changed = size != self.size || self.orbit != orbit;
        let event_changed = self
            .displayed
            .as_ref()
            .is_some_and(|old| old.event_position != view.event_position);
        if scene_changed
            || appearance_changed
            || lighting_changed
            || flat_changed
            || overlays_changed
            || grid_changed
            || selection_changed
            || projection_changed
            || shadows_changed
            || scale_changed
            || camera_changed
            || event_changed
        {
            let world = self.apps.main.world_mut();
            if appearance_changed || lighting_changed || flat_changed || shadows_changed {
                let shadows = view.quality.shadows;
                let mut environment = frame.environment;
                environment.sun_shadows &= shadows != Shadows::Off && !view.quality.flat_lighting;
                let lighting = SceneLighting::from(environment);
                world.insert_resource(lighting.background);
                world.insert_resource(lighting.ambient);
                world
                    .get_entity_mut(self.sun)
                    .map_err(|_| anyhow!("Bevy lost the viewport light"))?
                    .insert(lighting.sun);
                world
                    .get_entity_mut(self.camera)
                    .map_err(|_| anyhow!("Bevy lost the viewport camera"))?
                    .insert(camera_style(
                        view.rendering.is_some() && !view.quality.flat_lighting,
                    ));
                if environment.sun_shadows {
                    match shadows {
                        Shadows::Low => {
                            world.resource_mut::<DirectionalLightShadowMap>().size = 1024
                        }
                        Shadows::High => {
                            *world.resource_mut::<DirectionalLightShadowMap>() = default()
                        }
                        Shadows::Off => {}
                    }
                }
            }
            if size != self.size {
                let handle = world.resource::<Target>().0.clone();
                world
                    .resource_mut::<Assets<Image>>()
                    .get_mut(&handle)
                    .ok_or_else(|| anyhow!("Bevy lost the viewport texture"))?
                    .texture_descriptor
                    .size = extent(size);
            }
            if scene_changed || appearance_changed || flat_changed || overlays_changed {
                rebuild_room(world, view, &frame);
            }
            if scene_changed || appearance_changed {
                rebuild_game_grid(world, view);
            }
            if grid_changed {
                grid::rebuild(world, view, grid_tile);
            }
            if let Some(previous) = self
                .displayed
                .as_ref()
                .filter(|old| !scene_changed && old.preview.is_some())
            {
                update_mesh_transform(world, previous, previous.selected_transform());
            }
            if view.preview.is_some() {
                update_mesh_transform(world, view, view.preview);
            }
            if scene_changed
                || selection_changed
                || overlays_changed
                || event_changed
                || (camera_changed && view.edit_mode == Some(EditMode::Resize) && !view.top_down)
            {
                update_outline(world, view, orbit, size);
            }
            update_camera(world, frame.camera, frame.size);
            self.displayed = Some(view.clone());
            self.orbit = orbit;
            self.size = size;
            self.apps.update();
            if first_frame {
                // Startup introduces render assets. Run the next schedule before
                // the first demand-driven paint so a parked window has a scene.
                self.apps.update();
            }
        }
        Ok(())
    }

    fn texture(&self) -> Result<wgpu::TextureView> {
        self.frame
            .0
            .lock()
            .map_err(|_| anyhow!("Could not read the rendered viewport."))?
            .clone()
            .ok_or_else(|| anyhow!("No scene image is ready yet."))
    }
}

fn extent([width, height]: [u32; 2]) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

fn render_resources(device: &wgpu::Device, queue: &wgpu::Queue) -> Result<RenderCreation> {
    let info = device.adapter_info();
    let backends = wgpu::Backends::from(info.backend);
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = backends;
    let instance = wgpu::Instance::new(descriptor);

    // wgpu gives us the existing device but Bevy also needs an adapter for capability queries.
    let adapter = bevy::tasks::block_on(instance.enumerate_adapters(backends))
        .into_iter()
        .find(|candidate| {
            let candidate = candidate.get_info();
            candidate.name == info.name
                && candidate.vendor == info.vendor
                && candidate.device == info.device
                && candidate.backend == info.backend
        })
        .ok_or_else(|| anyhow!("Could not match GPUI's GPU adapter: {}", info.name))?;
    Ok(RenderCreation::manual(
        RenderDevice::from(device.clone()),
        RenderQueue::new(queue.clone()),
        RenderAdapterInfo::new(info),
        RenderAdapter::new(adapter),
        RenderInstance::new(instance),
    ))
}

fn publish(target: Res<Target>, images: Res<RenderAssets<GpuImage>>, frame: Res<RenderedFrame>) {
    if let Some(image) = images.get(&target.0)
        && let Ok(mut slot) = frame.0.lock()
    {
        *slot = Some((*image.texture_view).clone());
    }
}

fn rebuild_room(world: &mut World, view: &View, frame: &FrameInput<'_>) {
    let previous = world
        .query_filtered::<Entity, With<SceneMesh>>()
        .iter(world)
        .collect::<Vec<_>>();
    for entity in previous {
        world.despawn(entity);
    }
    let mesh = world.resource::<Cube>().0.clone();
    let models = models::load(world, view, frame.flat_lighting());
    for object in frame.visible_objects() {
        if models.spawn(world, object) {
            continue;
        }
        let bundle = scene_mesh(
            object,
            mesh.clone(),
            &mut world.resource_mut::<Assets<StandardMaterial>>(),
            frame.flat_lighting(),
        );
        world.spawn(bundle);
    }
}

fn rebuild_game_grid(world: &mut World, view: &View) {
    let previous: Vec<_> = world
        .query_filtered::<Entity, With<EnclosureGuide>>()
        .iter(world)
        .collect();
    for entity in previous {
        world.despawn(entity);
    }
    if view.focus {
        return;
    }
    let Some(profile) = view.scene_rendering() else {
        return;
    };
    let Some(grid) = &profile.enclosure_grid else {
        return;
    };
    match enclosure_grid(
        view.scene(),
        grid,
        &mut world.resource_mut::<Assets<GizmoAsset>>(),
    ) {
        Ok(bundles) => {
            for bundle in bundles {
                world.spawn(bundle);
            }
        }
        Err(error) => eprintln!(
            "Could not draw the enclosure grid in {}: {error}",
            profile.scene.display()
        ),
    }
}

fn update_mesh_transform(world: &mut World, view: &View, geometry: Option<TransformPreview>) {
    let Some((id, geometry)) = view.selection.as_deref().zip(geometry) else {
        return;
    };
    let mut meshes = world.query::<(&SceneMesh, &mut Transform, Option<&models::Anchor>)>();
    if let Some((_, mut transform, anchor)) =
        meshes.iter_mut(world).find(|(mesh, _, _)| mesh.id == id)
    {
        if let Some(anchor) = anchor {
            transform.translation = anchor.origin(geometry.center, geometry.size);
        } else {
            transform.translation = Vec3::from_array(geometry.center);
            transform.scale = Vec3::from_array(geometry.size);
        }
    }
}

fn update_outline(world: &mut World, view: &View, orbit: Orbit, size: [u32; 2]) {
    let previous = world
        .query_filtered::<Entity, With<SelectionEdge>>()
        .iter(world)
        .collect::<Vec<_>>();
    for entity in previous {
        world.despawn(entity);
    }
    if view.quality.hide_editor_overlays {
        return;
    }
    if let Some(position) = view.event_position {
        let material = world.resource::<GuideMaterials>().target.clone();
        let center = Vec3::from_array(position) + Vec3::Y * 0.22;
        guide_cube(world, center, Vec3::new(0.22, 0.34, 0.22), &material);
    }
    let outline = world.resource::<OutlineMaterial>().0.clone();
    for object in view
        .highlighted
        .iter()
        .filter_map(|id| view.scene().object(id))
    {
        let bounds = TransformPreview {
            center: object.center,
            size: object.size,
        };
        box_outline(world, bounds, outline.clone(), 0.026);
    }
    let Some(object) = view
        .selection
        .as_deref()
        .and_then(|id| view.scene().object(id))
    else {
        return;
    };
    let original = TransformPreview {
        center: object.center,
        size: object.size,
    };
    let displayed = view.preview.unwrap_or(original);
    let material = world.resource::<OutlineMaterial>().0.clone();
    box_outline(world, displayed, material, 0.026);
    let guides = world.resource::<GuideMaterials>();
    let colors = guides.axes.clone();
    let target_material = guides.target.clone();
    let corner = guides.corner.clone();
    if let Some(steelgum::Behavior::OpenDoorOnEnter { target, .. }) = &object.behavior
        && let Some(target) = view.scene().object(target)
    {
        box_outline(world, displayed, target_material.clone(), 0.054);
        box_outline(
            world,
            TransformPreview {
                center: target.center,
                size: target.size,
            },
            target_material,
            0.046,
        );
    }
    if let Some(TransformHandle::Face { axis, sign }) = view.active_handle {
        let arrow = gizmo::FaceArrow::new(view, displayed, axis, sign);
        let mut span = Vec3::splat(0.045);
        span[axis] = 0.36;
        guide_cube(
            world,
            arrow.head - arrow.direction * 0.22,
            span,
            &colors[axis],
        );
        let mesh = world.resource::<ArrowHead>().0.clone();
        let transform = Transform::from_translation(arrow.head)
            .with_rotation(Quat::from_rotation_arc(Vec3::Y, arrow.direction));
        guide_mesh(world, mesh, &colors[axis], transform);
    }
    if view.edit_mode == Some(EditMode::Resize) {
        for handle in corners::visible_corners(view, orbit, size, displayed) {
            let position = gizmo::handle_position(view, displayed, handle);
            let width = corners::marker_width(view.active_handle, handle);
            guide_cube(world, position, Vec3::splat(width), &corner);
        }
    }
}

fn guide_cube(world: &mut World, center: Vec3, size: Vec3, material: &Handle<StandardMaterial>) {
    let mesh = world.resource::<Cube>().0.clone();
    guide_mesh(
        world,
        mesh,
        material,
        Transform::from_translation(center).with_scale(size),
    );
}

fn guide_mesh(
    world: &mut World,
    mesh: Handle<Mesh>,
    material: &Handle<StandardMaterial>,
    transform: Transform,
) {
    world.spawn((
        SelectionEdge,
        NotShadowCaster,
        Mesh3d(mesh),
        MeshMaterial3d(material.clone()),
        transform,
    ));
}

fn box_outline(
    world: &mut World,
    object: TransformPreview,
    material: Handle<StandardMaterial>,
    thickness: f32,
) {
    let center = Vec3::from_array(object.center);
    let half_size = Vec3::from_array(object.size) * 0.5 + Vec3::splat(thickness);
    // Depth-tested edges stay outside the object to preserve its authored color.
    for axis in 0..3 {
        let side = (axis + 1) % 3;
        let end = (axis + 2) % 3;
        let mut scale = Vec3::splat(thickness);
        scale[axis] = 2. * half_size[axis] + thickness;
        for side_sign in [-1., 1.] {
            for end_sign in [-1., 1.] {
                let mut position = center;
                position[side] += side_sign * half_size[side];
                position[end] += end_sign * half_size[end];
                guide_cube(world, position, scale, &material);
            }
        }
    }
}
