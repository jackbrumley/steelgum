//! Offscreen capture for game runners.
//!
//! When a `steelgum_play` shot list asks for `"offscreen": true`, the runner
//! builds its app without its window backend and adds [`OffscreenPlugin`]:
//!
//! ```ignore
//! let plugins = DefaultPlugins.set(window_plugin);
//! app.add_plugins((plugins.build().disable::<WinitPlugin>(), OffscreenPlugin));
//! ```
//!
//! The primary `Window` entity stays, with its resolution, so game systems
//! that read it keep working. Without a backend no OS window, surface or
//! display connection is created, which works the same on Wayland, X11 and
//! Windows. Every camera that targets the primary window renders into one
//! image of the window's size instead, and [`screenshot`] reads that image.

use std::time::Duration;

#[cfg(feature = "scene-rendering")]
pub mod id_pass;

use bevy::app::ScheduleRunnerPlugin;
use bevy::camera::{CameraUpdateSystems, ImageRenderTarget, RenderTarget};
use bevy::prelude::*;
use bevy::render::render_resource::{TextureFormat, TextureUsages};
use bevy::render::view::screenshot::Screenshot;
use bevy::window::{PrimaryWindow, WindowRef};

/// Frames a second the runner loop aims for, like a display at 60 Hz.
const FRAME_RATE: f64 = 60.;

/// Render every window camera into an image, driven by a timed loop instead
/// of a window's event loop. See the module documentation.
pub struct OffscreenPlugin;

/// The image the primary window's cameras render into.
#[derive(Resource)]
pub struct OffscreenTarget(pub Handle<Image>);

impl Plugin for OffscreenPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ScheduleRunnerPlugin::run_loop(Duration::from_secs_f64(1. / FRAME_RATE)),
            OffscreenTargetPlugin,
        ));
    }
}

/// Only the offscreen image and the camera retargeting, for an app that
/// drives its own loop. The game runner uses it with an unthrottled loop,
/// so measured frame times are the frames' own cost.
pub struct OffscreenTargetPlugin;

impl Plugin for OffscreenTargetPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreStartup, create_target)
            .add_systems(PostUpdate, retarget.before(CameraUpdateSystems));
    }
}

/// A screenshot of what the player sees: the offscreen image when there is
/// one, otherwise the primary window.
pub fn screenshot(offscreen: Option<&OffscreenTarget>) -> Screenshot {
    offscreen.map_or_else(Screenshot::primary_window, |target| {
        Screenshot::image(target.0.clone())
    })
}

fn create_target(
    mut commands: Commands,
    window: Single<&Window, With<PrimaryWindow>>,
    mut images: ResMut<Assets<Image>>,
) {
    let size = window.physical_size();
    let mut image = Image::new_target_texture(
        size.x.max(1),
        size.y.max(1),
        TextureFormat::Rgba8UnormSrgb,
        None,
    );
    image.texture_descriptor.usage |= TextureUsages::COPY_SRC;
    commands.insert_resource(OffscreenTarget(images.add(image)));
}

/// Point cameras that target the primary window at the offscreen image.
fn retarget(
    target: Res<OffscreenTarget>,
    primary: Single<Entity, With<PrimaryWindow>>,
    mut cameras: Query<&mut RenderTarget>,
) {
    for mut camera in &mut cameras {
        let primary_window = match *camera {
            RenderTarget::Window(WindowRef::Primary) => true,
            RenderTarget::Window(WindowRef::Entity(window)) => window == *primary,
            _ => false,
        };
        if primary_window {
            *camera = RenderTarget::Image(ImageRenderTarget::from(target.0.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce as _;

    use super::*;

    #[test]
    fn retargets_only_cameras_on_the_primary_window() {
        let mut world = World::new();
        let window = world.spawn(PrimaryWindow).id();
        let other = world.spawn_empty().id();
        let image = Handle::<Image>::default();
        world.insert_resource(OffscreenTarget(image.clone()));
        let primary = world.spawn(RenderTarget::Window(WindowRef::Primary)).id();
        let by_entity = world
            .spawn(RenderTarget::Window(WindowRef::Entity(window)))
            .id();
        let elsewhere = world
            .spawn(RenderTarget::Window(WindowRef::Entity(other)))
            .id();
        world.run_system_once(retarget).unwrap();
        let image_of = |entity| match world.get::<RenderTarget>(entity) {
            Some(RenderTarget::Image(target)) => Some(target.handle.clone()),
            _ => None,
        };
        assert_eq!(image_of(primary), Some(image.clone()));
        assert_eq!(image_of(by_entity), Some(image));
        assert!(matches!(
            world.get::<RenderTarget>(elsewhere),
            Some(RenderTarget::Window(WindowRef::Entity(window))) if *window == other
        ));
    }
}
