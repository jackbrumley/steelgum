//! The runner kit: the standard game binary, with the game plugged in.
//!
//! A game's whole `main` is:
//!
//! ```ignore
//! fn main() -> bevy::app::AppExit {
//!     steelgum_bevy::runner::Runner::new(env!("CARGO_MANIFEST_DIR"))
//!         .plugin(GamePlugin)
//!         .run()
//! }
//! ```
//!
//! The runner owns the command line (see `cli`), finding the project and
//! scene, the window or offscreen or headless app, capture of shot lists
//! through the runner capture interface, scripted playtests with state
//! assertions in fixed ticks, delivery of the game's declared commands,
//! telemetry to the editor and live reload. The
//! game supplies a [`GamePlugin`]: its declaration and settings in
//! [`GamePlugin::setup`], and its systems, state publisher, shot staging and
//! scene draw rule (a `DisplayedScene`) in [`GamePlugin::build`]. See
//! "Moving a game onto the Runner" in docs/engine-porting.md.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy::prelude::*;
use serde_json::json;
use steelgum::capture::{CaptureInterface, Shot, ShotList};
use steelgum::check_exit::CheckExit;
use steelgum::declaration::GameDeclaration;
use steelgum::playtest::Report;
use steelgum::playtest::scripted::ScriptedRoute;
use steelgum_platform::error_chain::ErrorChain;

mod app;
mod camera;
mod capture;
#[cfg(feature = "character")]
mod character;
mod cli;
mod commands;
mod cursor;
mod environment;
mod events;
mod input_modes;
mod lockstep;
mod logic;
mod placement;
mod player_bindings;
mod playtest;
mod prompt;
mod rules_only;
mod scene_models;
#[cfg(feature = "audio")]
mod scene_sounds;
mod session;
mod setup;
mod state;
mod surfaces;

pub use camera::{
    ActiveCamera, CameraCollision, CameraPlugin, CameraRegion, CameraRequest, CameraSubject,
    CameraSystems, JointSearch, LayerPlan, LensCamera, RigCamera, SubjectLook, SubjectMesh,
};
pub use capture::ShotStage;
#[cfg(feature = "character")]
pub use character::{
    Character, CharacterEvent, CharacterMotion, CharacterProfiles, CharacterSystems, SceneCollision,
};
pub use commands::GameCommand;
pub use cursor::{CursorCapture, CursorPlugin, CursorState, PointerClick};
pub use environment::{ClockState, EnvironmentClock, EnvironmentSun};
pub use events::{FixedTick, GameEvents, TELEMETRY_VARIABLE};
pub use logic::{Interacted, SceneLogic, Subject};
pub use placement::GamePlaced;
pub use player_bindings::PlayerBindingsFile;
pub use prompt::{PromptWidget, prompt_label};
pub use scene_models::{BoundModelRoot, BoundModels};
pub use session::{Project, RunMode, RunOptions, ScenePath, Session};
pub use setup::{CommandHandler, GameSetup};
pub use state::{GameState, RunnerApp, RunnerSystems};

use app::{Display, Parts};
use cli::{Command, ModeArgs, RunArgs};

/// What a game plugs into the runner.
pub trait GamePlugin: Send + Sync + 'static {
    /// Declare the game and choose its settings. Runs before anything
    /// loads, so `--describe` and `--help` work without a project.
    fn setup(&self, game: &mut GameSetup) -> Result<(), String>;

    /// Load the session's scene and add the game's systems: its rules, a
    /// state publisher ([`RunnerApp::publish_state`]), shot staging
    /// ([`RunnerApp::stage_shots`]) and, for live reload, the
    /// `DisplayedScene` it draws with its draw rule.
    fn build(&self, app: &mut App, session: &Session) -> Result<(), String>;

    /// Rules for the game's own shot fields that the declaration cannot
    /// state, such as an attachment that must fit the chosen item.
    fn check_shot(&self, _shot: &Shot) -> Result<(), String> {
        Ok(())
    }
}

/// The program's file stem, which names it in usage text and its log.
fn program_name(program: Option<&OsString>) -> String {
    program
        .map(Path::new)
        .and_then(Path::file_stem)
        .and_then(|stem| stem.to_str())
        .map_or_else(|| "game".to_owned(), str::to_owned)
}

/// The standard game binary. See the module documentation.
pub struct Runner {
    manifest_dir: PathBuf,
    game: Option<Box<dyn GamePlugin>>,
}

impl Runner {
    /// `manifest_dir` is the game's `CARGO_MANIFEST_DIR`, where the runner
    /// looks for the project when the working folder is not one.
    pub fn new(manifest_dir: impl Into<PathBuf>) -> Self {
        Self {
            manifest_dir: manifest_dir.into(),
            game: None,
        }
    }

    pub fn plugin(mut self, game: impl GamePlugin) -> Self {
        self.game = Some(Box::new(game));
        self
    }

    /// Run with the process's command line, logging to the program's
    /// Steelgum log (see `steelgum_platform::log`).
    pub fn run(self) -> AppExit {
        let arguments: Vec<OsString> = std::env::args_os().collect();
        steelgum_platform::log::init(&program_name(arguments.first()));
        self.run_with(arguments)
    }

    /// Run with a command line whose first item is the program. A run that
    /// could not start or finish exits with [`CheckExit::CouldNotRun`]'s
    /// code; a playtest or headless check that ran exits with whether it
    /// passed.
    pub fn run_with(self, arguments: impl IntoIterator<Item = OsString>) -> AppExit {
        let mut arguments = arguments.into_iter();
        let program = program_name(arguments.next().as_ref());
        match self.dispatch(&program, arguments.collect()) {
            Ok(exit) => exit,
            Err(message) => {
                steelgum_platform::log::error(format_args!("{program}: {message}"));
                check_exit(CheckExit::CouldNotRun)
            }
        }
    }

    fn prepare(&self) -> Result<(&dyn GamePlugin, GameSetup, Arc<GameDeclaration>), String> {
        let game = self
            .game
            .as_deref()
            .ok_or("Runner::plugin was not called, so there is no game to run")?;
        let mut setup = GameSetup::default();
        game.setup(&mut setup)?;
        let problems = setup.flag_problems();
        if !problems.is_empty() {
            return Err(problems.join("; "));
        }
        let declaration = setup
            .declaration()
            .map_err(|error| ErrorChain(&error).to_string())?;
        Ok((game, setup, Arc::new(declaration)))
    }

    fn dispatch(&self, program: &str, arguments: Vec<OsString>) -> Result<AppExit, String> {
        let (game, setup, declaration) = self.prepare()?;
        let command = cli::parse(arguments, &setup.command_specs(), &setup.options)?;
        let print = |value: serde_json::Value| {
            serde_json::to_string_pretty(&value)
                .map(|json| println!("{json}"))
                .map_err(|error| ErrorChain(&error).to_string())
        };
        match command {
            Command::Help => {
                print!(
                    "{}",
                    cli::usage(program, &setup.command_specs(), &setup.options)
                );
            }
            Command::Version => {
                let (name, version) = setup
                    .version
                    .as_ref()
                    .ok_or("This game declares no version in its setup")?;
                println!("{name} {version}");
            }
            Command::Describe => print(json!(&*declaration))?,
            Command::CaptureInterface => {
                let project = Project::find(&self.manifest_dir)?;
                print(json!(capture_interface(
                    &declaration,
                    &setup,
                    project.as_ref()
                )?))?;
            }
            Command::Game { flag, value } => {
                let project = Project::find(&self.manifest_dir)?;
                let (_, handler) = setup
                    .commands
                    .iter()
                    .find(|(spec, _)| spec.flag == flag)
                    .ok_or_else(|| format!("{flag} is not a command of this game"))?;
                handler(value.as_deref(), project.as_ref())?;
            }
            Command::Run(run) => return self.run_game(game, &setup, declaration, run),
        }
        Ok(AppExit::Success)
    }

    fn run_game(
        &self,
        game: &dyn GamePlugin,
        setup: &GameSetup,
        declaration: Arc<GameDeclaration>,
        run: RunArgs,
    ) -> Result<AppExit, String> {
        let project = Project::find(&self.manifest_dir)?;
        let route = match &run.mode {
            ModeArgs::Playtest { route, .. } => {
                Some(read_route(route, &declaration, setup, project.as_ref())?)
            }
            _ => None,
        };
        let scene = scene(run.scene.as_deref(), route.as_ref(), project.as_ref())?;
        let shots = match &run.mode {
            ModeArgs::Capture { shots, .. } => {
                let interface = capture_interface(&declaration, setup, project.as_ref())?;
                Some(read_shots(shots, &interface, game)?)
            }
            _ => None,
        };
        let offscreen = shots.as_ref().is_some_and(|list| list.offscreen);
        let (mode, display) = match (&run.mode, &route) {
            (ModeArgs::Headless, _) => (RunMode::Headless, Display::Headless),
            (ModeArgs::Playtest { .. }, Some(route)) => {
                (RunMode::Playtest(route.mode), Display::Headless)
            }
            (ModeArgs::Playtest { .. }, None) => {
                return Err("The playtest route was not read".into());
            }
            (ModeArgs::Capture { .. }, _) if offscreen => (RunMode::Capture, Display::Offscreen),
            (ModeArgs::Capture { .. }, _) => (RunMode::Capture, Display::Window),
            (ModeArgs::Play, _) => (RunMode::Play, Display::Window),
        };
        let session = Session {
            project,
            scene,
            mode,
        };
        if let Some(hour) = run.time_of_day {
            warn_unused_time_of_day(&session, hour)?;
        }
        let mut app = app::build(Parts {
            setup,
            declaration: Arc::clone(&declaration),
            session: session.clone(),
            options: RunOptions(run.options),
            time_of_day: run.time_of_day,
            display,
            game,
        })?;
        match run.mode {
            ModeArgs::Play => Ok(app.run()),
            ModeArgs::Capture { directory, .. } => {
                let list = shots.ok_or("The shot list was not read")?;
                std::fs::create_dir_all(&directory).map_err(|error| {
                    format!(
                        "Could not create {}: {}",
                        directory.display(),
                        ErrorChain(&error)
                    )
                })?;
                let directory = directory.canonicalize().map_err(|error| {
                    format!(
                        "Could not open {}: {}",
                        directory.display(),
                        ErrorChain(&error)
                    )
                })?;
                capture::plugin(&mut app, capture::CaptureRun::new(list, directory));
                Ok(app.run())
            }
            ModeArgs::Headless => headless(&mut app, &session),
            ModeArgs::Playtest { trace_state, .. } => {
                let route = route.ok_or("The playtest route was not read")?;
                let report = play_route(&mut app, &session, &route, trace_state)?;
                let json = serde_json::to_string_pretty(&report)
                    .map_err(|e| ErrorChain(&e).to_string())?;
                println!("{json}");
                eprintln!("{}", playtest::describe(&report));
                Ok(check_exit(CheckExit::ran(report.goal_reached)))
            }
        }
    }
}

/// Tell the person when `--time-of-day` cannot change the starting scene,
/// because its sun neither follows the time of day nor has a day cycle.
fn warn_unused_time_of_day(session: &Session, hour: f32) -> Result<(), String> {
    let Some(scene) = session.scene() else {
        eprintln!("--time-of-day {hour}: there is no scene to light, so it has no effect");
        return Ok(());
    };
    let text = read_text(&scene.file)?;
    let loaded = steelgum::Scene::from_json(&text).map_err(|error| {
        format!(
            "{}: {}",
            scene.file.display(),
            steelgum_platform::error_chain::ErrorChain(&error)
        )
    })?;
    let rendering = session
        .project()
        .and_then(|project| project.manifest.rendering.as_deref());
    if !steelgum::environment::follows_clock(
        loaded.environment(),
        rendering,
        scene.project_path.as_deref(),
    ) {
        eprintln!(
            "--time-of-day {hour}: {} has a fixed sun and no day cycle, so the hour does not change its lighting",
            scene.file.display()
        );
    }
    Ok(())
}

fn read_text(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path)
        .map_err(|error| format!("Could not read {}: {}", path.display(), ErrorChain(&error)))
}

fn read_route(
    path: &Path,
    declaration: &GameDeclaration,
    setup: &GameSetup,
    project: Option<&Project>,
) -> Result<ScriptedRoute, String> {
    let route = ScriptedRoute::read(path, &read_text(path)?)
        .map_err(|message| format!("Invalid route {}: {message}", path.display()))?;
    let map = app::input_map(setup, project)?;
    let problems = route.check(declaration, |action| {
        map.as_ref()
            .is_some_and(|(map, _)| map.action(action).is_ok())
    });
    if !problems.is_empty() {
        let lines: Vec<_> = problems.iter().map(ToString::to_string).collect();
        return Err(format!(
            "Route {} does not fit this game:\n{}",
            path.display(),
            lines.join("\n")
        ));
    }
    Ok(route)
}

/// The capture interface the declaration implies, with the rigs of the
/// camera profile the game runs with, which a shot's `rig` names.
fn capture_interface(
    declaration: &GameDeclaration,
    setup: &GameSetup,
    project: Option<&Project>,
) -> Result<CaptureInterface, String> {
    let mut interface = declaration.capture_interface();
    if let Some((_, profile)) = camera::chosen_profile(setup, project)? {
        interface.rigs = profile.rig_names();
    }
    Ok(interface)
}

fn read_shots(
    path: &Path,
    interface: &CaptureInterface,
    game: &dyn GamePlugin,
) -> Result<ShotList, String> {
    let list = ShotList::parse(&read_text(path)?, interface).map_err(|error| {
        format!(
            "Invalid shot list {}: {}",
            path.display(),
            ErrorChain(&error)
        )
    })?;
    for shot in &list.shots {
        game.check_shot(shot)
            .map_err(|message| format!("Shot {:?}: {message}", shot.name))?;
    }
    Ok(list)
}

/// `--scene`, then the route's scene, then the project's starting scene.
fn scene(
    given: Option<&Path>,
    route: Option<&ScriptedRoute>,
    project: Option<&Project>,
) -> Result<Option<ScenePath>, String> {
    if let Some(given) = given {
        return ScenePath::given(given, project).map(Some);
    }
    let named = route.and_then(|route| route.scene);
    match (named, project) {
        (Some(scene), Some(project)) => {
            let scenes = steelgum::scene_links::SceneDirectory::load(&project.root, &[])
                .map_err(|error| ErrorChain(&error).to_string())?;
            let path = scenes
                .resolve(scene)
                .map_err(|error| ErrorChain(&error).to_string())?;
            ScenePath::in_project(path, project).map(Some)
        }
        (Some(scene), None) => Err(format!(
            "The route names scene {scene}, but no steelgum.json project was found"
        )),
        (None, Some(project)) => ScenePath::in_project(&project.manifest.scene, project).map(Some),
        (None, None) => Ok(None),
    }
}

/// Start the game without a window or renderer, run one tick and print its
/// state, so a check needs no GPU.
fn headless(app: &mut App, session: &Session) -> Result<AppExit, String> {
    playtest::start(app)?;
    app.update();
    let (state, problems) = app.world().resource::<GameState>().checked();
    let report = json!({
        "scene": session.scene().map(|scene| &scene.file),
        "state": state,
        "state_problems": problems,
    });
    let json =
        serde_json::to_string_pretty(&report).map_err(|error| ErrorChain(&error).to_string())?;
    println!("{json}");
    Ok(check_exit(CheckExit::ran(problems.is_empty())))
}

fn check_exit(outcome: CheckExit) -> AppExit {
    AppExit::from_code(outcome.code())
}

/// Play the route; `trace_state` adds the state timeline even when the
/// route does not ask for one.
fn play_route(
    app: &mut App,
    session: &Session,
    route: &ScriptedRoute,
    trace_state: bool,
) -> Result<Report, String> {
    let scene = session
        .scene()
        .ok_or("A playtest needs a scene: pass --scene or name one in the route")?;
    let project_path = scene
        .project_path
        .as_deref()
        .ok_or("A playtest's scene must be inside the project, so its report can name it")?;
    let bytes = std::fs::read(&scene.file).map_err(|error| {
        format!(
            "Could not read {}: {}",
            scene.file.display(),
            ErrorChain(&error)
        )
    })?;
    let sha256 = steelgum::playtest::fingerprint(&bytes);
    let project = session
        .project()
        .ok_or("A playtest needs a steelgum.json project, whose scenes its route names")?;
    let names = steelgum::playtest::RouteNames::load(&project.root)
        .map_err(|error| ErrorChain(&error).to_string())?;
    let problems = route.name_problems(&names);
    if !problems.is_empty() {
        let lines: Vec<_> = problems.iter().map(ToString::to_string).collect();
        return Err(format!(
            "The route names scenes or objects the project lacks:\n{}",
            lines.join("\n")
        ));
    }
    playtest::start(app)?;
    let tracing = if trace_state || route.trace_state {
        playtest::Tracing::On
    } else {
        playtest::Tracing::Off
    };
    playtest::play(app, route, &names, project_path, &sha256, tracing)
}

impl Runner {
    /// Play a route headless and return its report, as `--playtest` does,
    /// in the route's mode. `trace_state` adds the state timeline, as
    /// `--trace-state` does, even when the route does not ask for one. For
    /// tests of a game's plugin.
    pub fn playtest(
        self,
        route: &Path,
        scene: Option<&Path>,
        trace_state: bool,
    ) -> Result<Report, String> {
        let (game, setup, declaration) = self.prepare()?;
        let project = Project::find(&self.manifest_dir)?;
        let route = read_route(route, &declaration, &setup, project.as_ref())?;
        let scene = self::scene(scene, Some(&route), project.as_ref())?;
        let session = Session {
            project,
            scene,
            mode: RunMode::Playtest(route.mode),
        };
        let mut app = app::build(Parts {
            setup: &setup,
            declaration,
            session: session.clone(),
            options: RunOptions::default(),
            time_of_day: None,
            display: Display::Headless,
            game,
        })?;
        play_route(&mut app, &session, &route, trace_state)
    }
}
