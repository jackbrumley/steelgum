//! Render every frame of an animation strip in one offscreen Bevy app.
//!
//! Each frame's posed geometry is spawned, captured from every view and
//! despawned before the next, so the renderer starts once per strip.

use std::path::Path;

use anyhow::Result;
use bevy::ecs as bevy_ecs;
use bevy::gizmos::config::{DefaultGizmoConfigGroup, GizmoConfigStore};
use bevy::math::Isometry3d;
use bevy::prelude::*;
use steelgum::rendering::model::StaticModel;

use super::super::render::{capture, place_camera, spawn_static, studio_app};
use super::layout::frame_path;
use super::overlay::{Colour, Overlay};
use super::plan::Plan;
use super::request::StripArgs;

/// The current frame's overlay, drawn every update while it is captured.
#[derive(Resource, Default)]
struct StripOverlay(Overlay);

/// Render `plan` and write one PNG per view and time into `directory`.
pub(super) fn render(root: &Path, directory: &Path, plan: &Plan, args: &StripArgs) -> Result<()> {
    let size = args.size();
    let background = args
        .background
        .unwrap_or(super::super::request::DEFAULT_BACKGROUND);
    let mut app = studio_app(root, size, background)?;
    app.init_resource::<StripOverlay>()
        .add_systems(Update, draw_overlay);
    overlay_style(app.world_mut());
    let aspect = size[0] as f32 / size[1] as f32;
    for (index, draw) in plan.draws(args, aspect)?.enumerate() {
        let draw = draw?;
        let world = app.world_mut();
        let subject = spawn_static(
            world,
            StaticModel { parts: draw.parts },
            Transform::IDENTITY,
        )?;
        world.insert_resource(StripOverlay(draw.overlay));
        // Let the new meshes reach the renderer before the first capture.
        app.update();
        for (view, pose) in draw.cameras {
            place_camera(app.world_mut(), pose)?;
            let png = anyhow::Context::with_context(capture(&mut app), || {
                format!("Rendering view {view} at {} s", draw.time)
            })?;
            let path = frame_path(directory, &view, index);
            anyhow::Context::with_context(std::fs::write(&path, png), || {
                format!("Could not write {}", path.display())
            })?;
        }
        app.world_mut().despawn(subject);
    }
    Ok(())
}

fn colour([r, g, b]: Colour) -> Color {
    Color::srgb(r, g, b)
}

/// Draw overlays as an X-ray through the body, in lines thick enough to read.
pub(crate) fn overlay_style(world: &mut World) {
    let mut store = world.resource_mut::<GizmoConfigStore>();
    let (config, _) = store.config_mut::<DefaultGizmoConfigGroup>();
    config.depth_bias = -1.;
    config.line.width = 3.;
}

fn draw_overlay(overlay: Res<StripOverlay>, mut gizmos: Gizmos) {
    draw_gizmos(&overlay.0, &mut gizmos);
}

/// Draw an overlay's lines, dots and ground rings for one update. Strips
/// and the Asset Studio's live view both draw overlays through this.
pub(crate) fn draw_gizmos(overlay: &Overlay, gizmos: &mut Gizmos) {
    for line in &overlay.lines {
        gizmos.line(line.from, line.to, colour(line.colour));
    }
    for dot in &overlay.dots {
        gizmos.sphere(
            Isometry3d::from_translation(dot.center),
            dot.radius,
            colour(dot.colour),
        );
    }
    // Gizmo circles lie in the XY plane; turn them to lie flat on the ground.
    let flat = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    for ring in &overlay.rings {
        gizmos.circle(
            Isometry3d::new(ring.center, flat),
            ring.radius,
            colour(ring.colour),
        );
    }
}
