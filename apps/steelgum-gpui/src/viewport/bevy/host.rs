//! A windowless Bevy app on GPUI's own GPU device that renders one camera
//! into a texture the canvas samples. The scene viewport and the Asset
//! Studio each build their painter on one host.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{Result, anyhow};
use bevy::app::{App as BevyApp, SubApps, TerminalCtrlCHandlerPlugin};
use bevy::asset::RenderAssetUsages;
use bevy::camera::RenderTarget;
use bevy::ecs as bevy_ecs;
use bevy::input::InputPlugin;
use bevy::log::LogPlugin;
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

/// Bevy's log plugin installs a process-wide logger, so only the first host
/// adds it; later hosts log through the one already installed.
static LOGGER_INSTALLED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Default, Resource)]
struct RenderedFrame(Arc<Mutex<Option<wgpu::TextureView>>>);

#[derive(Clone, Resource)]
struct Target(Handle<Image>);

pub(super) struct Host {
    pub apps: SubApps,
    frame: RenderedFrame,
    /// The one camera, rendering into the shared texture.
    pub camera: Entity,
    pub size: [u32; 2],
}

impl Host {
    /// Build the app. `configure` adds the painter's plugins, systems and
    /// resources before the app finishes building.
    pub fn new(
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
        size: [u32; 2],
        configure: impl FnOnce(&mut BevyApp),
    ) -> Result<Self> {
        let creation = render_resources(&device, &queue)?;
        let plugins = DefaultPlugins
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
            .disable::<InputPlugin>();
        let mut app = BevyApp::new();
        if LOGGER_INSTALLED.swap(true, Ordering::SeqCst) {
            app.add_plugins(plugins.disable::<LogPlugin>());
        } else {
            app.add_plugins(plugins);
        }

        let mut image = Image::new_uninit(
            extent(size),
            wgpu::TextureDimension::D2,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::RENDER_WORLD,
        );
        image.texture_descriptor.usage |=
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        let target = app.world_mut().resource_mut::<Assets<Image>>().add(image);
        let camera = app
            .world_mut()
            .spawn((
                Camera3d::default(),
                RenderTarget::from(target.clone()),
                Transform::default(),
            ))
            .id();
        app.insert_resource(Target(target.clone()));
        let frame = RenderedFrame::default();
        app.sub_app_mut(RenderApp)
            .insert_resource(Target(target))
            .insert_resource(frame.clone())
            .add_systems(Render, publish.in_set(RenderSystems::Render));
        configure(&mut app);

        app.finish();
        app.cleanup();
        let apps = std::mem::take(app.sub_apps_mut());
        Ok(Self {
            apps,
            frame,
            camera,
            size,
        })
    }

    /// Change the texture's size before the next update renders into it.
    pub fn resize(&mut self, size: [u32; 2]) -> Result<()> {
        if size == self.size {
            return Ok(());
        }
        let world = self.apps.main.world_mut();
        let handle = world.resource::<Target>().0.clone();
        world
            .resource_mut::<Assets<Image>>()
            .get_mut(&handle)
            .ok_or_else(|| anyhow!("Bevy lost the viewport texture"))?
            .texture_descriptor
            .size = extent(size);
        self.size = size;
        Ok(())
    }

    /// The texture the last update rendered.
    pub fn texture(&self) -> Result<wgpu::TextureView> {
        self.frame
            .0
            .lock()
            .map_err(|_| anyhow!("Could not read the rendered viewport."))?
            .clone()
            .ok_or_else(|| anyhow!("No image is ready yet."))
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
