//! The registered editor commands.

use anyhow::{Context as _, Result, bail, ensure};
use gpui::{Context, Window};
use serde_json::Value;

use super::super::Tool;
use super::super::app_settings::SettingsPage;
use super::{Argument, Arguments, Command, Shortcut};
use crate::editor::{Job, ReviewWindow, RunState};

pub(super) fn require_window<'a, 'w>(
    window: Option<&'a mut Window<'w>>,
) -> Result<&'a mut Window<'w>> {
    window.context("This command needs the open editor window.")
}

pub(super) fn text<'a>(arguments: &'a Arguments, name: &str) -> Result<Option<&'a str>> {
    match arguments.get(name) {
        None => Ok(None),
        Some(Value::String(text)) if !text.is_empty() => Ok(Some(text)),
        Some(_) => bail!("{name} must be a non-empty string."),
    }
}

/// A true-or-false argument; an absent one is false.
fn flag(arguments: &Arguments, name: &str) -> Result<bool> {
    match arguments.get(name) {
        None => Ok(false),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => bail!("{name} must be true or false."),
    }
}

fn always(_: &ReviewWindow) -> Option<&'static str> {
    None
}

pub(super) fn project_open(view: &ReviewWindow) -> Option<&'static str> {
    if view.projects.closed {
        Some("No project is open")
    } else if view.loading {
        Some("A project is loading")
    } else {
        None
    }
}

fn has_selection(view: &ReviewWindow) -> Option<&'static str> {
    project_open(view).or_else(|| view.selected.is_none().then_some("No object is selected"))
}

fn idle_project(view: &ReviewWindow) -> Option<&'static str> {
    project_open(view).or_else(|| {
        view.run_state
            .busy()
            .then_some("A game build, run or playtest is in progress")
    })
}

fn select_object(
    view: &mut ReviewWindow,
    arguments: &Arguments,
    cx: &mut Context<ReviewWindow>,
) -> Result<()> {
    let Some(id) = text(arguments, "object_id")? else {
        return Ok(());
    };
    let scene = view.scene_revision();
    ensure!(
        scene.object(id).is_some() || scene.group(id).is_some(),
        "No object or group {id} is in the displayed scene."
    );
    view.select_from_viewport(Some(id.to_owned()), false, cx);
    Ok(())
}

const OBJECT_ID: Argument = Argument {
    name: "object_id",
    required: true,
    description: "The stable ID of an object or group in the displayed scene.",
};
const UNDO: &[Shortcut] = &[Shortcut::new("z", true, false, "Ctrl+Z")];
const REDO: &[Shortcut] = &[
    Shortcut::new("z", true, true, "Ctrl+Shift+Z"),
    Shortcut::new("y", true, false, "Ctrl+Y"),
];

pub(super) static COMMANDS: &[Command] = &[
    Command::new(
        "workspace.command_palette",
        "Show Command Palette",
        always,
        |view, _, window, cx| {
            view.toggle_command_palette(require_window(window)?, cx);
            Ok(())
        },
    )
    .keys(&[Shortcut::new("p", true, true, "Ctrl+Shift+P")])
    .global(),
    Command::new(
        "workspace.find_tool",
        "Find a Tool",
        project_open,
        |view, _, window, cx| {
            view.focus_search(require_window(window)?, cx);
            Ok(())
        },
    )
    .keys(&[Shortcut::new("k", true, false, "Ctrl+K")]),
    Command::new(
        "workspace.toggle_menu",
        "Toggle Tool Menu",
        always,
        |view, _, _, cx| {
            view.menu_open = !view.menu_open;
            if !view.menu_open {
                view.hovered_tool = None;
            }
            cx.notify();
            Ok(())
        },
    ),
    Command::new(
        "updates.check",
        "Check for Updates",
        always,
        |_, _, window, cx| {
            crate::updates::check(require_window(window)?, cx);
            Ok(())
        },
    )
    .keys(&[Shortcut::new("f6", false, false, "F6")])
    .global(),
    Command::new(
        "panel.scenes",
        "Open Scenes",
        project_open,
        |view, _, _, cx| {
            view.open_panel(Tool::Scenes, cx);
            Ok(())
        },
    ),
    Command::new(
        "panel.objects",
        "Open Objects",
        project_open,
        |view, _, _, cx| {
            view.open_panel(Tool::Objects, cx);
            Ok(())
        },
    ),
    Command::new(
        "panel.warnings",
        "Open Warnings",
        project_open,
        |view, _, _, cx| {
            view.open_panel(Tool::Warnings, cx);
            Ok(())
        },
    ),
    Command::new(
        "panel.assets",
        "Open Assets",
        project_open,
        |view, _, _, cx| {
            view.open_panel(Tool::Assets, cx);
            Ok(())
        },
    ),
    Command::new(
        "panel.changes",
        "Open Changes",
        project_open,
        |view, _, _, cx| {
            view.open_panel(Tool::Changes, cx);
            Ok(())
        },
    ),
    Command::new("panel.ui", "Open UI", project_open, |view, _, _, cx| {
        view.open_panel(Tool::Ui, cx);
        Ok(())
    }),
    Command::new(
        "panel.build",
        "Open Build Game",
        project_open,
        |view, _, _, cx| {
            view.open_panel(Tool::Build, cx);
            Ok(())
        },
    ),
    Command::new(
        "panel.agents",
        "Open Agents",
        project_open,
        |view, _, _, cx| {
            view.open_panel(Tool::Agents, cx);
            Ok(())
        },
    ),
    Command::new(
        "panel.settings",
        "Open Settings",
        always,
        |view, _, _, cx| {
            view.open_panel(Tool::Settings, cx);
            Ok(())
        },
    ),
    Command::new(
        "panel.close_properties",
        "Close Properties",
        |view| view.tool.is_none().then_some("No properties pane is open"),
        |view, _, _, cx| {
            if view.tool == Some(Tool::Objects) {
                view.deselect_object();
            }
            view.close_properties();
            cx.notify();
            Ok(())
        },
    ),
    Command::new(
        "settings.general",
        "Settings: General",
        always,
        |view, _, _, cx| {
            view.open_app_settings(SettingsPage::General, cx);
            Ok(())
        },
    ),
    Command::new(
        "settings.agent_access",
        "Settings: Agent Access",
        always,
        |view, _, _, cx| {
            view.open_app_settings(SettingsPage::Agents, cx);
            Ok(())
        },
    ),
    Command::new(
        "settings.updates",
        "Settings: Updates",
        always,
        |view, _, _, cx| {
            view.open_app_settings(SettingsPage::Updates, cx);
            Ok(())
        },
    ),
    Command::new(
        "settings.viewport",
        "Settings: Viewport",
        always,
        |view, _, _, cx| {
            view.open_app_settings(SettingsPage::Viewport, cx);
            Ok(())
        },
    ),
    Command::new(
        "settings.environment",
        "Settings: Environment",
        always,
        |view, _, _, cx| {
            view.open_app_settings(SettingsPage::Environment, cx);
            Ok(())
        },
    ),
    Command::new(
        "settings.game",
        "Settings: Game Settings",
        always,
        |view, _, _, cx| {
            view.open_app_settings(SettingsPage::Game, cx);
            Ok(())
        },
    ),
    Command::new(
        "settings.debug",
        "Settings: Debug",
        always,
        |view, _, _, cx| {
            view.open_app_settings(SettingsPage::Debug, cx);
            Ok(())
        },
    ),
    Command::new(
        "history.undo",
        "Undo Scene Edit",
        |view| view.history_step_refusal(false),
        |view, _, _, cx| {
            view.travel_scene_history(false, cx);
            Ok(())
        },
    )
    .keys(UNDO),
    Command::new(
        "history.redo",
        "Redo Scene Edit",
        |view| view.history_step_refusal(true),
        |view, _, _, cx| {
            view.travel_scene_history(true, cx);
            Ok(())
        },
    )
    .keys(REDO),
    Command::new(
        "object.select",
        "Select Object",
        project_open,
        |view, arguments, _, cx| select_object(view, arguments, cx),
    )
    .arguments(&[OBJECT_ID]),
    Command::new(
        "object.deselect",
        "Clear Selection",
        has_selection,
        |view, _, _, cx| {
            view.select_from_viewport(None, false, cx);
            Ok(())
        },
    ),
    Command::new(
        "review.save_flag",
        "Flag for Review: Save Flag and Copy",
        has_selection,
        |view, arguments, _, cx| view.save_flag_from_command(text(arguments, "note")?, cx),
    )
    .arguments(&[Argument {
        name: "note",
        required: false,
        description: "The review note, replacing any note typed in the window.",
    }]),
    Command::new(
        "viewport.focus_object",
        "Focus Object",
        project_open,
        |view, arguments, _, cx| {
            select_object(view, arguments, cx)?;
            ensure!(
                view.selected.is_some(),
                "Select an object or group, or pass object_id, to focus on it."
            );
            // Frame the selection again even when focus was already on.
            view.focus = true;
            view.viewport.reset_pan();
            cx.notify();
            Ok(())
        },
    )
    .arguments(&[Argument {
        name: "object_id",
        required: false,
        description: "The object or group to select, show alone and frame by its bounds. Defaults to the selection.",
    }]),
    Command::new(
        "viewport.frame_scene",
        "Frame Scene",
        project_open,
        |view, _, _, cx| {
            view.focus = false;
            view.viewport.frame_scene(&view.viewport_view());
            cx.notify();
            Ok(())
        },
    ),
    Command::new(
        "viewport.scene_start",
        "Go to Scene Start",
        |view| {
            project_open(view).or_else(|| {
                (!view.has_scene_start()).then_some("This scene has no editor camera start")
            })
        },
        |view, _, _, cx| {
            ensure!(
                view.apply_scene_start_camera(),
                "This scene has no editor camera start."
            );
            cx.notify();
            Ok(())
        },
    ),
    Command::new(
        "viewport.view_3d",
        "Show 3D View",
        project_open,
        |view, _, _, cx| {
            view.top_down = false;
            cx.notify();
            Ok(())
        },
    ),
    Command::new(
        "viewport.view_2d",
        "Show 2D View",
        project_open,
        |view, _, _, cx| {
            view.top_down = true;
            cx.notify();
            Ok(())
        },
    ),
    Command::new(
        "revision.before",
        "Show Before (Git Base)",
        project_open,
        |view, _, _, cx| {
            view.before = true;
            view.reveal_selected_object();
            cx.notify();
            Ok(())
        },
    ),
    Command::new(
        "revision.after",
        "Show After (Working Tree)",
        project_open,
        |view, _, _, cx| {
            view.before = false;
            view.reveal_selected_object();
            cx.notify();
            Ok(())
        },
    ),
    Command::new(
        "game.play",
        "Play from Start",
        idle_project,
        |view, _, _, cx| {
            view.play_scene(true, cx);
            Ok(())
        },
    ),
    Command::new(
        "game.play_scene",
        "Play Scene",
        |view| {
            idle_project(view).or_else(|| {
                (!view.alternate_scene()).then_some("The shown scene is the starting scene")
            })
        },
        |view, _, _, cx| {
            view.play_scene(false, cx);
            Ok(())
        },
    ),
    Command::new(
        "game.stop",
        "Stop",
        |view| (!view.run_state.busy()).then_some("No game build, run or playtest is in progress"),
        |view, _, _, cx| {
            view.cancel_job(cx);
            Ok(())
        },
    ),
    Command::new(
        "game.restart",
        "Restart Game",
        |view| {
            (!matches!(view.run_state, RunState::Running(Job::Play)))
                .then_some("The game is not running")
        },
        |view, _, _, cx| {
            view.restart_game(cx);
            Ok(())
        },
    ),
    Command::new(
        "game.build",
        "Build Game",
        |view| {
            idle_project(view).or_else(|| {
                (!view.project.can_build()).then_some("This project has no game to build")
            })
        },
        |view, _, _, cx| {
            view.run_game(Job::Build, cx);
            Ok(())
        },
    ),
    Command::new(
        "asset.preview",
        "Preview Asset",
        project_open,
        |view, arguments, _, cx| {
            let path = text(arguments, "path")?.context("path is required")?;
            view.preview_listed_asset(path, cx)
        },
    )
    .arguments(&[Argument {
        name: "path",
        required: true,
        description: "An asset as the Assets list shows it, relative to the assets folder, such as textures/brick.png.",
    }]),
    Command::new(
        "scene.open",
        "Open Scene",
        project_open,
        |view, arguments, _, cx| {
            let path = text(arguments, "path")?.context("path is required")?;
            view.open_scene_by_path(path, cx)
        },
    )
    .arguments(&[Argument {
        name: "path",
        required: true,
        description: "A project-relative scene file, as the Scenes panel lists it, such as scenes/ground.json.",
    }]),
    Command::new(
        "playtest.run",
        "Run Playtest",
        |view| {
            idle_project(view).or_else(|| {
                (!view.can_run_playtests()).then_some("This project cannot run playtests now")
            })
        },
        |view, arguments, _, cx| {
            let route = text(arguments, "route")?.context("route is required")?;
            view.run_playtest_route(route, cx)
        },
    )
    .arguments(&[Argument {
        name: "route",
        required: true,
        description: "A route file under playtests/, such as playtests/walk.json.",
    }]),
    Command::new(
        "recipe.run",
        "Run Recipe",
        project_open,
        |view, arguments, _, cx| {
            let recipe = text(arguments, "recipe")?.context("recipe is required")?;
            let args = crate::recipes::RecipeArgs {
                recipe: recipe.into(),
                dry_run: flag(arguments, "dry_run")?,
                overwrite: flag(arguments, "overwrite")?,
            };
            view.run_recipe(args, cx)
        },
    )
    .arguments(&[
        Argument {
            name: "recipe",
            required: true,
            description: "A project-relative steelgum.recipe document, as the Assets panel lists it, such as recipes/crate.json.",
        },
        Argument {
            name: "dry_run",
            required: false,
            description: "true to check the recipe and list its outputs without running Blender.",
        },
        Argument {
            name: "overwrite",
            required: false,
            description: "true to replace outputs that already exist.",
        },
    ]),
    Command::new(
        "recipe.cancel",
        "Stop Recipe",
        |view| (!view.recipes.running()).then_some("No recipe is running"),
        |view, _, _, _| view.cancel_recipe(),
    ),
];
