//! The Asset Studio's painter: one posed subject, its ground and overlays,
//! lit by the studio lights isolated renders use, from an orbit camera.
//!
//! Each request carries the loaded [`crate::studio::live::LiveSubject`] and
//! what to show. The painter poses it on the render thread, so playing a
//! clip never blocks the editor, and respawns the geometry only when the
//! subject or the staging changed; camera moves just render again.

use std::sync::Arc;

use anyhow::Result;
use bevy::ecs as bevy_ecs;
use bevy::prelude::*;
use steelgum::rendering::model::StaticModel;

use super::host::Host;
use super::worker::{Frame, Painter, Request, Worker};
use crate::studio::animation::overlay::Overlay;
use crate::studio::animation::render::{draw_gizmos, overlay_style};
use crate::studio::live::orbit::OrbitCamera;
use crate::studio::render::{camera_components, spawn_static, studio_lighting};
use crate::viewport::StudioView;
use steelgum_bevy::scene::PreviewMaterials;

pub(super) type StudioWorker = Worker<StudioPainter>;
pub(super) type StudioFrame = Frame<StudioRequest>;

/// The background behind a subject, as isolated renders use.
const BACKGROUND: [u8; 3] = crate::studio::request::DEFAULT_BACKGROUND;

#[derive(Clone)]
pub(super) struct StudioRequest {
    pub view: StudioView,
    pub camera: OrbitCamera,
    pub viewport_size: [u32; 2],
}

impl Request for StudioRequest {
    fn render_size(&self) -> [u32; 2] {
        self.view
            .quality
            .render_scale
            .target_size(self.viewport_size)
    }

    fn same_frame(&self, other: &Self) -> bool {
        self.viewport_size == other.viewport_size
            && self.camera == other.camera
            && self.view.same_pose(&other.view)
            && self.view.quality == other.view.quality
    }
}

/// The current frame's overlay, drawn every update.
#[derive(Resource, Default)]
struct LiveOverlay(Overlay);

pub(super) struct StudioPainter {
    host: Host,
    /// The spawned geometry, and the view it shows.
    shown: Option<(Entity, StudioView)>,
    first_frame: bool,
}

impl Painter for StudioPainter {
    type Request = StudioRequest;

    fn new(device: Arc<wgpu::Device>, queue: Arc<wgpu::Queue>, size: [u32; 2]) -> Result<Self> {
        let mut host = Host::new(device, queue, size, |app| {
            app.init_resource::<LiveOverlay>()
                .add_systems(Update, draw_overlay);
        })?;
        let camera = host.camera;
        let world = host.apps.main.world_mut();
        let [r, g, b] = BACKGROUND;
        world.insert_resource(ClearColor(Color::srgb_u8(r, g, b)));
        studio_lighting(world, camera);
        overlay_style(world);
        Ok(Self {
            host,
            shown: None,
            first_frame: true,
        })
    }

    fn paint(&mut self, request: &StudioRequest, size: [u32; 2]) -> Result<wgpu::TextureView> {
        self.host.resize(size)?;
        let changed = self
            .shown
            .as_ref()
            .is_none_or(|(_, shown)| !shown.same_pose(&request.view));
        if changed {
            let subject = &request.view.subject;
            let frame = subject.frame(&request.view.staging)?;
            let world = self.host.apps.main.world_mut();
            let new_subject = self
                .shown
                .as_ref()
                .is_none_or(|(_, shown)| !Arc::ptr_eq(&shown.subject, subject));
            if let Some((entity, _)) = self.shown.take() {
                world.despawn(entity);
            }
            if new_subject {
                // Frames of one subject share its materials and textures;
                // a new subject starts afresh so the last one's are freed.
                world.insert_resource(PreviewMaterials::new(&subject.root, subject.files.clone()));
            }
            let entity = spawn_static(
                world,
                StaticModel { parts: frame.parts },
                Transform::IDENTITY,
            )?;
            world.insert_resource(LiveOverlay(frame.overlay));
            self.shown = Some((entity, request.view.clone()));
        }
        let camera = self.host.camera;
        self.host
            .apps
            .main
            .world_mut()
            .entity_mut(camera)
            .insert(camera_components(request.camera.pose()));
        self.host.apps.update();
        if self.first_frame {
            // Startup introduces render assets; run once more so the first
            // frame already shows the subject.
            self.host.apps.update();
            self.first_frame = false;
        }
        self.host.texture()
    }

    fn notices(&self) -> Vec<String> {
        // A subject that cannot be drawn fails its frame instead.
        Vec::new()
    }
}

fn draw_overlay(overlay: Res<LiveOverlay>, mut gizmos: Gizmos) {
    draw_gizmos(&overlay.0, &mut gizmos);
}
