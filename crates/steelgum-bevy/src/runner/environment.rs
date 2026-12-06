//! The scene's environment and object lights in a running game.
//!
//! The runner lights the scene the game displays (its `DisplayedScene`)
//! from `steelgum::environment::resolve`, the same rule the editor viewport
//! uses: the sun, ambient light, sky and fog on every 3D camera, and one
//! Bevy light per object that carries a `light`. Reloading the scene file
//! updates both. A game never spawns these itself.

use std::path::PathBuf;

use bevy::camera::visibility::RenderLayers;
use bevy::prelude::*;
use steelgum::environment::{self, Clock, Lighting, SkyColors};

use super::session::Session;
use crate::capture::id_pass::IdPassCamera;
use crate::scene::{DisplayedScene, SceneLight, SceneLighting, dress_camera, scene_light, sky_box};

/// The clock the scene's environment follows.
///
/// It starts at the scene's authored time when the game enters a scene, and
/// runs with the game's time. `--time-of-day HOUR` fixes it at that hour.
#[derive(Resource, Debug)]
pub struct EnvironmentClock {
    hour: Option<f32>,
    elapsed_seconds: f64,
    state: ClockState,
    scene: Option<PathBuf>,
}

/// Whether the clock runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockState {
    Running,
    /// Held still, such as while the game's pause menu is open.
    Paused,
}

impl EnvironmentClock {
    pub(crate) fn new(hour: Option<f32>) -> Self {
        Self {
            hour,
            elapsed_seconds: 0.,
            state: ClockState::Running,
            scene: None,
        }
    }

    /// Hold the clock still or let it run.
    pub fn set_state(&mut self, state: ClockState) {
        self.state = state;
    }

    pub fn state(&self) -> ClockState {
        self.state
    }

    /// The time the environment is drawn at now.
    pub fn clock(&self) -> Clock {
        Clock {
            hour: self.hour,
            elapsed_seconds: self.elapsed_seconds,
        }
    }
}

/// The directional light the runner draws the sun with.
#[derive(Component)]
pub struct EnvironmentSun;

/// The render layers the sun lights, from `GameSetup::sun_layers`.
#[derive(Resource)]
struct SunLayers(RenderLayers);

/// `renders` is false in a headless run, which has no renderer to light:
/// it keeps only the clock, so nothing renderer-bound changes.
pub(crate) fn plugin(app: &mut App, hour: Option<f32>, renders: bool, sun_layers: &[usize]) {
    app.insert_resource(EnvironmentClock::new(hour))
        .add_systems(
            PostUpdate,
            advance_clock.before(TransformSystems::Propagate),
        );
    if renders {
        app.insert_resource(SunLayers(RenderLayers::from_layers(sun_layers)))
            .add_systems(
                PostUpdate,
                (light_scene, draw_object_lights)
                    .chain()
                    .after(advance_clock)
                    .before(TransformSystems::Propagate),
            );
    }
}

/// Restart the clock in a new scene; otherwise advance it with game time.
fn advance_clock(
    time: Res<Time>,
    displayed: Option<Res<DisplayedScene>>,
    mut clock: ResMut<EnvironmentClock>,
) {
    let path = displayed.map(|displayed| displayed.path().to_owned());
    if clock.scene != path {
        clock.scene = path;
        clock.elapsed_seconds = 0.;
    } else if clock.state == ClockState::Running {
        clock.elapsed_seconds += time.delta_secs_f64();
    }
}

/// What the scene was last lit with, so unchanged frames do no work.
#[derive(Default)]
struct Lit {
    lighting: Option<Lighting>,
    sky: Option<(SkyColors, Option<bevy::light::Skybox>)>,
}

#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy system names each resource and query it touches"
)]
fn light_scene(
    mut commands: Commands,
    session: Res<Session>,
    clock: Res<EnvironmentClock>,
    displayed: Option<Res<DisplayedScene>>,
    mut images: ResMut<Assets<Image>>,
    suns: Query<Entity, With<EnvironmentSun>>,
    sun_layers: Res<SunLayers>,
    // The ID pass draws flat codes: no sky or fog may tint them.
    cameras: Query<Entity, (With<Camera3d>, Without<IdPassCamera>)>,
    new_cameras: Query<(), (Added<Camera3d>, Without<IdPassCamera>)>,
    mut lit: Local<Lit>,
) {
    let rendering = session
        .project()
        .and_then(|project| project.manifest.rendering.as_deref());
    let lighting = environment::resolve(
        displayed
            .as_ref()
            .and_then(|displayed| displayed.scene().environment()),
        rendering,
        displayed.as_ref().map(|displayed| displayed.scene().uuid()),
        clock.clock(),
    );
    if lit.lighting == Some(lighting) && new_cameras.is_empty() {
        return;
    }
    let parts = SceneLighting::from(lighting);
    commands.insert_resource(parts.background);
    commands.insert_resource(parts.ambient);
    match suns.iter().next() {
        Some(sun) => {
            commands.entity(sun).insert(parts.sun);
        }
        None => {
            commands.spawn((EnvironmentSun, parts.sun, sun_layers.0.clone()));
        }
    }
    let sky = match lit.sky.take() {
        Some((colors, sky)) if colors == lighting.sky => sky,
        _ => sky_box(lighting.sky, &mut images),
    };
    for camera in &cameras {
        dress_camera(&mut commands.entity(camera), parts.fog.clone(), sky.clone());
    }
    lit.sky = Some((lighting.sky, sky));
    lit.lighting = Some(lighting);
}

/// Draw one light per lit object of the displayed scene, again whenever
/// the scene changes.
fn draw_object_lights(
    mut commands: Commands,
    displayed: Option<Res<DisplayedScene>>,
    lights: Query<Entity, With<SceneLight>>,
) {
    let Some(displayed) = displayed.filter(|displayed| displayed.is_changed()) else {
        return;
    };
    for light in &lights {
        commands.entity(light).despawn();
    }
    for object in displayed.scene().objects() {
        if displayed.draws_object(object)
            && let Some(parts) = scene_light(object)
        {
            parts.spawn(&mut commands);
        }
    }
}
