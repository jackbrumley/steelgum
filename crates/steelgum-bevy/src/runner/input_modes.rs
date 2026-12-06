//! The runner's `input-set-mode` command: choose for this session whether an
//! input action is held or toggled, as a player's bindings file does.
//!
//! A playtest route step or `steelgum_run_command` sends it, so a route can
//! replay with a player's toggle and an agent can try one in a running
//! game. It changes the live input map only; the player's file is saved by
//! a rebind screen with `PlayerBindings::save`. The runner declares it for
//! every game that declares default input or player bindings.

use bevy::prelude::*;
use steelgum::input::SET_MODE_COMMAND;
use steelgum_platform::error_chain::ErrorChain;

use super::commands::GameCommand;
use crate::input::InputActions;

pub(crate) fn plugin(app: &mut App) {
    app.add_systems(Update, apply);
}

/// Apply each `input-set-mode` command; a refused one is logged with why.
fn apply(mut commands: MessageReader<GameCommand>, mut input: Option<ResMut<InputActions>>) {
    for command in commands.read() {
        let Some(request) = command.read(SET_MODE_COMMAND) else {
            continue;
        };
        let result = request.and_then(|request| {
            let input = input
                .as_deref_mut()
                .ok_or("input-set-mode needs input actions, and this game has none")?;
            let action = input
                .map()
                .action_by_label(&request.action)
                .map_err(|error| ErrorChain(&error).to_string())?;
            input.map_mut().set_binding_mode(action, request.mode);
            Ok(())
        });
        if let Err(message) = result {
            steelgum_platform::log::error(format_args!("{}: {message}", SET_MODE_COMMAND.name()));
        }
    }
}

#[cfg(test)]
mod tests {
    use steelgum::input::{BindingMode, InputConfig, InputMap};

    use super::*;
    use crate::input::InputActionsPlugin;

    const CONTEXT: &str = "01900000-0000-7000-8000-0000000000c1";

    fn app() -> App {
        let input = serde_json::json!({
          "contexts": [{"id": "play", "uuid": CONTEXT, "label": "Play"}],
          "actions": [
            {"id": "aim", "uuid": "01900000-0000-7000-8000-0000000000a1", "label": "Aim", "context": CONTEXT, "bindings": ["MouseRight"], "mode": "hold"}
          ]
        });
        let config: InputConfig = serde_json::from_value(input).expect("input");
        let map = InputMap::new(config).expect("a valid map");
        let context = map.context("play").expect("the context");
        let mut app = App::new();
        app.add_plugins((
            bevy::input::InputPlugin,
            InputActionsPlugin::new(map, context),
        ));
        super::super::commands::plugin(&mut app);
        plugin(&mut app);
        app
    }

    fn send(app: &mut App, arguments: serde_json::Value) {
        app.world_mut().write_message(GameCommand {
            name: SET_MODE_COMMAND.name().to_owned(),
            arguments,
        });
        app.update();
    }

    #[test]
    fn the_command_toggles_an_action_and_a_press_then_latches_it() {
        let mut app = app();
        send(
            &mut app,
            serde_json::json!({"action": "aim", "mode": "toggle"}),
        );
        let aim = {
            let input = app.world().resource::<InputActions>();
            let aim = input.map().action_by_label("aim").expect("declared");
            assert_eq!(input.map().binding_mode(aim), BindingMode::Toggle);
            aim
        };
        let press = |app: &mut App, strength| {
            app.world_mut()
                .resource_mut::<InputActions>()
                .hold(aim, strength)
                .expect("a valid strength");
            app.update();
        };
        press(&mut app, 1.);
        press(&mut app, 0.);
        assert!(app.world().resource::<InputActions>().pressed(aim));
        send(
            &mut app,
            serde_json::json!({"action": "aim", "mode": "hold"}),
        );
        app.update();
        assert!(!app.world().resource::<InputActions>().pressed(aim));
    }

    #[test]
    fn an_unknown_action_leaves_the_map_unchanged() {
        let mut app = app();
        send(
            &mut app,
            serde_json::json!({"action": "fly", "mode": "toggle"}),
        );
        let input = app.world().resource::<InputActions>();
        let aim = input.map().action_by_label("aim").expect("declared");
        assert_eq!(input.map().binding_mode(aim), BindingMode::Hold);
    }
}
