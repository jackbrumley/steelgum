//! The player's own key bindings for a game, from the per-user file
//! [`PlayerBindings::path_for_game`] names, such as
//! `~/.config/groundsector/input.json`.
//!
//! A game opts in with [`super::GameSetup::player_bindings`]. In play, the
//! only mode that takes live input, the runner applies the file over the
//! project's default bindings before the game's plugin builds, so every
//! system and the interaction prompt see the player's keys. Captures and
//! playtests press the authored defaults, so they replay the same on every
//! machine. A rebind screen writes the same file through
//! [`PlayerBindingsFile::path`] and `PlayerBindings::save`.
//!
//! A file that cannot be read, parsed or is of an unknown version stops the
//! game with an error naming it. A change the declared input refuses (an
//! unknown action, a binding that does not parse, a conflict) leaves that
//! action at its default; each one is logged as a warning and kept in
//! [`PlayerBindingsFile::issues`] for the game to show.

use std::path::{Path, PathBuf};

use bevy::prelude::*;
use steelgum::input::{PlayerBindingIssue, PlayerBindings};
use steelgum_platform::error_chain::ErrorChain;

use super::session::RunMode;
use crate::input::InputActions;

/// Where this game keeps its player's bindings, and what of them was refused.
#[derive(Clone, Debug, Resource)]
pub struct PlayerBindingsFile {
    path: PathBuf,
    issues: Vec<PlayerBindingIssue>,
}

impl PlayerBindingsFile {
    /// The file a rebind screen saves to.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Saved changes this run did not apply; each action named keeps its default.
    pub fn issues(&self) -> &[PlayerBindingIssue] {
        &self.issues
    }
}

/// Find the game's bindings file and, in play, apply it. Call after the
/// input actions are added. `project` is the UUID of the project whose
/// input actions the file names, which an older file's upgrade needs.
pub(crate) fn plugin(
    app: &mut App,
    game: Option<&str>,
    project: Option<steelgum::Uuid>,
    mode: RunMode,
) -> Result<(), String> {
    let Some(game) = game else {
        return Ok(());
    };
    let path =
        PlayerBindings::path_for_game(game).map_err(|error| ErrorChain(&error).to_string())?;
    let issues = match mode {
        RunMode::Play => apply(app, &path, project)?,
        RunMode::Headless | RunMode::Playtest(_) | RunMode::Capture => Vec::new(),
    };
    app.insert_resource(PlayerBindingsFile { path, issues });
    Ok(())
}

/// Apply the file at `path`, if the player saved one, to the input actions.
fn apply(
    app: &mut App,
    path: &Path,
    project: Option<steelgum::Uuid>,
) -> Result<Vec<PlayerBindingIssue>, String> {
    let project = project.ok_or_else(|| {
        format!(
            "{} holds player bindings, which name a project's input actions, but the game runs outside a project",
            path.display()
        )
    })?;
    let saved = PlayerBindings::load(path, project).map_err(|error| {
        format!(
            "{}. Fix the file, or delete it to play with the default keys",
            ErrorChain(&error)
        )
    })?;
    let Some(saved) = saved else {
        return Ok(Vec::new());
    };
    let mut input = app
        .world_mut()
        .get_resource_mut::<InputActions>()
        .ok_or_else(|| {
            format!(
                "{} holds player bindings, but the game declares no input actions",
                path.display()
            )
        })?;
    // An upgraded file was written back, and its notice already logged.
    let issues = input.map_mut().apply_player_bindings(&saved.document);
    for issue in &issues {
        steelgum_platform::log::warn(format_args!(
            "{}: {}; that action keeps its default binding",
            path.display(),
            ErrorChain(issue)
        ));
    }
    Ok(issues)
}

#[cfg(test)]
mod tests {
    use steelgum::input::{InputConfig, InputMap};

    use super::*;
    use crate::input::InputActionsPlugin;

    /// The project the test's input actions belong to.
    const PROJECT: &str = "01900000-0000-7000-8000-000000000000";

    fn project() -> steelgum::Uuid {
        steelgum::Uuid::parse(PROJECT).expect("a UUID")
    }

    /// The UUID the project upgrade gives the action labelled `label`.
    fn action(label: &str) -> steelgum::Uuid {
        steelgum::Uuid::derive(project(), "input_action", None, label)
    }

    fn app() -> App {
        app_with_jump("hold")
    }

    /// The test game, with `jump` pressed in the authored `mode`.
    fn app_with_jump(mode: &str) -> App {
        let input = serde_json::json!({
          "contexts": [{"id": "play", "uuid": "01900000-0000-7000-8000-0000000000c1", "label": "Play"}],
          "actions": [
            {"id": "jump", "uuid": action("jump"), "label": "Jump", "context": "01900000-0000-7000-8000-0000000000c1", "bindings": ["Space"], "mode": mode},
            {"id": "use", "uuid": action("use"), "label": "Use", "context": "01900000-0000-7000-8000-0000000000c1", "bindings": ["KeyE"], "mode": "hold"}
          ]
        });
        let config: InputConfig = serde_json::from_value(input).expect("input");
        let map = InputMap::new(config).expect("a valid map");
        let context = map.context("play").expect("the context");
        let mut app = App::new();
        app.add_plugins(InputActionsPlugin::new(map, context));
        app
    }

    fn first_binding(app: &App, action: &str) -> String {
        let map = app.world().resource::<InputActions>().map();
        let action = map.action_by_label(action).expect("an action");
        map.bindings(action)[0].to_string()
    }

    #[test]
    fn saved_bindings_apply_and_refused_ones_keep_their_default() {
        let folder = tempfile::tempdir().expect("temporary folder");
        let path = folder.path().join("input.json");
        std::fs::write(
            &path,
            r#"{"version": 1, "actions": {"jump": ["KeyJ"], "fly": ["KeyF"], "use": ["NotAKey"]}}"#,
        )
        .expect("write");
        let mut app = app();
        let issues = apply(&mut app, &path, Some(project())).expect("a readable file");
        assert_eq!(first_binding(&app, "jump"), "KeyJ");
        assert_eq!(first_binding(&app, "use"), "KeyE");
        assert_eq!(issues.len(), 2, "{issues:?}");
    }

    #[test]
    fn a_saved_toggle_presses_its_action_until_the_next_press() {
        let folder = tempfile::tempdir().expect("temporary folder");
        let path = folder.path().join("input.json");
        let jump = action("jump");
        std::fs::write(
            &path,
            format!(
                r#"{{"kind": "steelgum.player-bindings", "version": 2, "actions": {{"{jump}": {{"bindings": ["KeyJ"], "mode": "toggle"}}}}}}"#
            ),
        )
        .expect("write");
        let mut app = app();
        app.add_plugins(bevy::input::InputPlugin);
        let issues = apply(&mut app, &path, Some(project())).expect("a readable file");
        assert!(issues.is_empty(), "{issues:?}");
        let mut input = app.world_mut().resource_mut::<InputActions>();
        let jump = input.map().action_by_label("jump").expect("an action");
        assert_eq!(
            input.map().binding_mode(jump),
            steelgum::input::BindingMode::Toggle
        );
        // A scripted press, as a playtest route's, switches it on.
        input.hold(jump, 1.).expect("a valid strength");
        app.update();
        app.world_mut()
            .resource_mut::<InputActions>()
            .hold(jump, 0.)
            .expect("a valid strength");
        app.update();
        assert!(app.world().resource::<InputActions>().pressed(jump));
        app.world_mut().resource_mut::<InputActions>().end_toggles();
        app.update();
        assert!(!app.world().resource::<InputActions>().pressed(jump));
    }

    /// Whether `jump` stays pressed after a one-frame scripted press.
    fn latches(app: &mut App) -> bool {
        let jump = {
            let input = app.world().resource::<InputActions>();
            input.map().action_by_label("jump").expect("an action")
        };
        for strength in [1., 0.] {
            app.world_mut()
                .resource_mut::<InputActions>()
                .hold(jump, strength)
                .expect("a valid strength");
            app.update();
        }
        app.world().resource::<InputActions>().pressed(jump)
    }

    #[test]
    fn a_project_default_of_toggle_applies_with_no_player_file() {
        let folder = tempfile::tempdir().expect("temporary folder");
        let mut app = app_with_jump("toggle");
        app.add_plugins(bevy::input::InputPlugin);
        let issues = apply(&mut app, &folder.path().join("input.json"), Some(project()))
            .expect("no file is fine");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(latches(&mut app), "the authored toggle latches");
    }

    #[test]
    fn the_player_file_overrides_a_toggle_default_back_to_hold() {
        let folder = tempfile::tempdir().expect("temporary folder");
        let path = folder.path().join("input.json");
        let jump = action("jump");
        std::fs::write(
            &path,
            format!(
                r#"{{"kind": "steelgum.player-bindings", "version": 2, "actions": {{"{jump}": {{"bindings": ["Space"], "mode": "hold"}}}}}}"#
            ),
        )
        .expect("write");
        let mut app = app_with_jump("toggle");
        app.add_plugins(bevy::input::InputPlugin);
        let issues = apply(&mut app, &path, Some(project())).expect("a readable file");
        assert!(issues.is_empty(), "{issues:?}");
        assert!(!latches(&mut app), "the player's hold wins");
    }

    #[test]
    fn a_missing_file_changes_nothing_and_a_broken_one_stops_the_game() {
        let folder = tempfile::tempdir().expect("temporary folder");
        let path = folder.path().join("input.json");
        let mut app = app();
        assert!(
            apply(&mut app, &path, Some(project()))
                .expect("no file is fine")
                .is_empty()
        );
        assert_eq!(first_binding(&app, "jump"), "Space");
        std::fs::write(&path, "{not json").expect("write");
        let error = apply(&mut app, &path, Some(project())).expect_err("a broken file");
        assert!(error.contains("input.json"), "{error}");
        assert!(error.contains("delete it"), "{error}");
    }

    #[test]
    fn only_play_applies_the_file() {
        let mut app = app();
        plugin(&mut app, Some("probe-game"), None, RunMode::Capture).expect("the path resolves");
        let file = app.world().resource::<PlayerBindingsFile>();
        assert!(file.path().ends_with("probe-game/input.json"));
        assert!(plugin(&mut app, Some("Probe Game"), None, RunMode::Capture).is_err());
    }
}
