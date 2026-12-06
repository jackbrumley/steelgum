//! Builds the Bevy app for a run: plugins for the display, the runner's own
//! systems and resources, then the game's plugin.

use std::sync::Arc;
use std::time::Duration;

use bevy::app::ScheduleRunnerPlugin;
use bevy::log::LogPlugin;
use bevy::prelude::*;
use bevy::render::RenderPlugin;
use bevy::render::settings::WgpuSettings;
use bevy::window::ExitCondition;
use bevy::winit::WinitPlugin;
use steelgum::declaration::GameDeclaration;
use steelgum::input::{ContextId, InputMap};

use super::camera::CameraPlugin;
use super::logic::SceneLogic;
use super::session::{Project, RunMode, RunOptions, Session};
use super::setup::GameSetup;
use super::state::GameState;
use super::{
    GamePlugin, commands, cursor, environment, events, lockstep, logic, player_bindings, prompt,
    rules_only, scene_models, state, surfaces,
};
use crate::capture::OffscreenTargetPlugin;
use crate::input::InputActionsPlugin;
use crate::live_reload::LiveReloadPlugin;
use crate::scene::SceneReloadPlugin;
use steelgum_platform::error_chain::ErrorChain;

/// Where frames go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Display {
    /// A window on the person's desktop.
    Window,
    /// An image, with no window or display connection. Needs a GPU.
    Offscreen,
    /// Nowhere: no window and no renderer, so it runs without a GPU.
    Headless,
}

/// The input map in effect and the context live at the start: the
/// project's `input` section, or the game's default input.
pub(crate) fn input_map(
    setup: &GameSetup,
    project: Option<&Project>,
) -> Result<Option<(InputMap, ContextId)>, String> {
    let config = project
        .and_then(|project| project.manifest.input.clone())
        .or_else(|| setup.default_input.clone());
    let Some(config) = config else {
        return Ok(None);
    };
    let first = config.contexts.first().map(|context| context.id.clone());
    let map =
        InputMap::new(config).map_err(|error| format!("Input actions: {}", ErrorChain(&error)))?;
    let Some(context) = setup.input_context.clone().or(first) else {
        return Err("Input actions: the input section declares no contexts".into());
    };
    let context = map
        .context(&context)
        .map_err(|error| format!("Input context {context:?}: {}", ErrorChain(&error)))?;
    Ok(Some((map, context)))
}

pub(crate) struct Parts<'a> {
    pub setup: &'a GameSetup,
    pub declaration: Arc<GameDeclaration>,
    pub session: Session,
    pub options: RunOptions,
    /// `--time-of-day`: a fixed hour for the scene's clock.
    pub time_of_day: Option<f32>,
    pub display: Display,
    pub game: &'a dyn GamePlugin,
}

/// Appended to Bevy's default log filter, which ends with a comma, in
/// headless runs. A render plugin
/// with no backend, Bevy's own headless setup, has no render world, so
/// Bevy's camera plugin logs that it cannot extract `ClearColor` into one on
/// every headless run. Nothing is wrong: there is nothing to render.
const HEADLESS_LOG_DIRECTIVE: &str = "bevy_extract::extract_resource=off";

pub(crate) fn build(parts: Parts<'_>) -> Result<App, String> {
    let Parts {
        setup,
        declaration,
        session,
        options,
        time_of_day,
        display,
        game,
    } = parts;
    let project = session.project();
    // The sound events the game declares, checked against its banks below.
    #[cfg(feature = "audio")]
    let declared_sounds = declaration.sounds.clone();
    let mut app = App::new();
    add_bevy_plugins(&mut app, setup, &session, display)?;
    app.insert_resource(Time::<Fixed>::from_duration(setup.step))
        .insert_resource(session.clone())
        .insert_resource(options)
        .insert_resource(GameState::new(declaration));
    state::configure(&mut app);
    events::plugin(&mut app, project.map(|project| project.root.clone()));
    commands::plugin(&mut app);
    lockstep::clock_plugin(&mut app);
    let camera = CameraPlugin::new(
        super::camera::chosen_profile(setup, project)?,
        display != Display::Headless && session.loads_assets(),
    );
    // The sun also lights the parts a rig hides, so they keep their shadows.
    let mut sun_layers = setup.sun_layers.clone();
    sun_layers.extend(camera.lit_layers());
    environment::plugin(
        &mut app,
        time_of_day,
        display != Display::Headless,
        &sun_layers,
    );
    if session.scripted() {
        lockstep::plugin(&mut app, setup.step);
    }
    if let Some((map, context)) = input_map(setup, project)? {
        app.add_plugins(InputActionsPlugin::new(map, context));
    }
    super::input_modes::plugin(&mut app);
    app.add_plugins(cursor::CursorPlugin {
        play: session.mode() == RunMode::Play,
    });
    player_bindings::plugin(
        &mut app,
        setup.player_bindings.as_deref(),
        project.map(|project| project.manifest.uuid),
        session.mode(),
    )?;
    let start = session
        .scene()
        .and_then(|scene| scene.project_path.as_deref());
    surfaces::plugin(
        &mut app,
        project.map(|project| project.root.as_path()),
        start,
        session.loads_assets(),
    )?;
    scene_models::plugin(&mut app, project, session.loads_assets())?;
    scene_models::check_lens_screens(
        app.world().resource::<scene_models::BoundModels>(),
        &camera.screen_objects(),
    )?;
    #[cfg(feature = "audio")]
    {
        crate::audio::SoundPlugin::new(
            project.map(|project| project.root.clone()),
            audibility(session.mode()),
            declared_sounds,
        )
        .add_to(&mut app)?;
        super::scene_sounds::plugin(&mut app);
    }
    // Playtests stay deterministic: no file edit lands halfway through a route.
    if let Some(project) = project
        && matches!(session.mode(), RunMode::Play | RunMode::Capture)
    {
        app.add_plugins((
            LiveReloadPlugin::new(project.root.clone()),
            SceneReloadPlugin,
        ));
    }
    logic::plugin(&mut app, scene_logic(&session)?);
    app.add_plugins(camera);
    #[cfg(feature = "character")]
    if let Some(characters) = &setup.characters {
        super::character::plugin(
            &mut app,
            characters,
            project.map(|project| project.root.as_path()),
        )?;
    }
    // A rules-only playtest builds no HUD widgets: nothing draws them.
    if session.loads_assets() {
        prompt::plugin(
            &mut app,
            project.and_then(|project| {
                project
                    .manifest
                    .screens
                    .iter()
                    .find_map(|screen| screen.interaction_prompt.as_ref())
            }),
        );
    }
    game.build(&mut app, &session)?;
    let world = app.world();
    if let Some(logic) = world.get_resource::<SceneLogic>() {
        logic.check(world.get_resource(), world.resource())?;
    }
    Ok(app)
}

/// The session's scene, loaded for its movers, triggers and interactables.
fn scene_logic(session: &Session) -> Result<Option<SceneLogic>, String> {
    let Some(scene) = session.scene() else {
        return Ok(None);
    };
    let loaded = match (&scene.project_path, session.project()) {
        (Some(path), Some(project)) => {
            steelgum::scene_links::read_scene(&project.root, path)
                .map_err(|error| ErrorChain(&error).to_string())?
                .scene
        }
        _ => {
            let text = std::fs::read_to_string(&scene.file).map_err(|error| {
                format!(
                    "Could not read {}: {}",
                    scene.file.display(),
                    ErrorChain(&error)
                )
            })?;
            steelgum::Scene::from_json(&text)
                .map_err(|error| format!("{}: {}", scene.file.display(), ErrorChain(&error)))?
        }
    };
    SceneLogic::new(Arc::new(loaded), scene.project_path.clone()).map(Some)
}

/// Only a person playing hears the game. Captures run beside the person's
/// own work, so they play every sound at zero volume. Headless runs and
/// playtests have no one listening: they read no clips and open no output
/// device, but still check the banks and the declared sounds.
#[cfg(feature = "audio")]
pub(crate) fn audibility(mode: RunMode) -> crate::audio::Audibility {
    match mode {
        RunMode::Play => crate::audio::Audibility::Audible,
        RunMode::Capture => crate::audio::Audibility::Silent,
        RunMode::Headless | RunMode::Playtest(_) => crate::audio::Audibility::Off,
    }
}

fn add_bevy_plugins(
    app: &mut App,
    setup: &GameSetup,
    session: &Session,
    display: Display,
) -> Result<(), String> {
    let project = session.project();
    let title = match (&setup.title, project) {
        (Some(title), _) => title.clone(),
        (None, Some(project)) => project.manifest.name.clone(),
        (None, None) => "Steelgum".to_owned(),
    };
    let (width, height) = if session.mode() == RunMode::Capture {
        setup.capture_window
    } else {
        setup.window
    };
    if !session.loads_assets() {
        // Before the asset plugin, so the unread source replaces the default.
        rules_only::plugin(app);
    }
    let mut plugins = DefaultPlugins.set(WindowPlugin {
        primary_window: Some(Window {
            title,
            resolution: (width, height).into(),
            ..default()
        }),
        exit_condition: match display {
            Display::Window => ExitCondition::OnPrimaryClosed,
            Display::Offscreen | Display::Headless => ExitCondition::DontExit,
        },
        ..default()
    });
    if let Some(project) = project {
        let assets = project.assets();
        let file_path = assets
            .to_str()
            .ok_or_else(|| format!("The assets path {} must be UTF-8", assets.display()))?;
        plugins = plugins.set(AssetPlugin {
            file_path: file_path.to_owned(),
            ..default()
        });
    }
    match display {
        Display::Window => {
            app.add_plugins(plugins);
        }
        Display::Offscreen => {
            // An unthrottled loop, so a frame's measured time is its own cost.
            app.add_plugins((
                plugins.disable::<WinitPlugin>(),
                OffscreenTargetPlugin,
                ScheduleRunnerPlugin::run_loop(Duration::ZERO),
            ));
        }
        Display::Headless => {
            // No one listens to a headless run, so no audio output device
            // opens; `SoundPlugin` registers the clip store and loader.
            #[cfg(feature = "audio")]
            let plugins = plugins.disable::<bevy::audio::AudioPlugin>();
            app.add_plugins(
                plugins
                    .disable::<WinitPlugin>()
                    .set(RenderPlugin {
                        render_creation: WgpuSettings {
                            backends: None,
                            ..default()
                        }
                        .into(),
                        ..default()
                    })
                    .set(LogPlugin {
                        filter: format!("{}{HEADLESS_LOG_DIRECTIVE}", bevy::log::DEFAULT_FILTER),
                        ..default()
                    }),
            );
        }
    }
    Ok(())
}

#[cfg(all(test, feature = "audio"))]
mod tests {
    use super::*;
    use crate::audio::Audibility;
    use steelgum::playtest::scripted::PlaytestMode;

    #[test]
    fn only_play_is_audible_captures_are_silent_and_headless_runs_are_off() {
        assert_eq!(audibility(RunMode::Play), Audibility::Audible);
        assert_eq!(audibility(RunMode::Capture), Audibility::Silent);
        for mode in [
            RunMode::Headless,
            RunMode::Playtest(PlaytestMode::Rules),
            RunMode::Playtest(PlaytestMode::Full),
        ] {
            assert_eq!(audibility(mode), Audibility::Off, "{mode:?}");
        }
    }
}
