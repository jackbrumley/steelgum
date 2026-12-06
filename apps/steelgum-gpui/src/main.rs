mod agent_activity;
mod asset_import;
mod capabilities;
mod cli;
mod editor;
mod files_cli;
mod game_capture;
mod live_bridge;
mod local_kinds;
mod mcp_supervisor;
mod recipes;
mod references_cli;
mod review_flags;
mod settings;
mod setup;
mod studio;
mod ui;
mod updates;
mod upgrade_cli;
mod user_dirs;
mod viewport;
mod window_capture;
#[cfg(windows)]
mod windows;

use std::cell::RefCell;
use std::env;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;

use anyhow::{Context as _, Result, bail};
use gpui::{App, AppContext, Bounds, BoundsExt, WindowBounds, WindowOptions, px, size};
use steelgum::Scene;
use steelgum::review::SceneReview;
use steelgum_platform::error_chain::ErrorChain;

const DEMO: &str = include_str!("../../../examples/door-game/scenes/room.json");

fn main() -> ExitCode {
    steelgum_platform::log::init("steelgum");
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            steelgum_platform::log::error(ErrorChain(error.as_ref()));
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let mut arguments = env::args_os().skip(1).collect::<Vec<_>>();
    if let Some(result) = cli::dispatch(&arguments) {
        return result;
    }
    let update_failed = arguments.len() == 1 && arguments[0] == "--update-failed";
    if update_failed {
        arguments.clear();
    }
    let (project, notice, last_project_error) = project(&arguments)?;
    let (settings, settings_notice) = settings::Settings::load(&settings::Settings::path()?)?;
    let start_closed = project.source.is_none();
    let startup_error = Rc::new(RefCell::new(None));
    let report = Rc::clone(&startup_error);
    gpui::application().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1100.), px(720.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(780.), px(480.))),
            app_id: Some(steelgum_update::APP_ID.to_owned()),
            ..Default::default()
        };
        #[cfg(windows)]
        let options = windows::with_wgpu(options);
        if let Err(error) = cx.open_window(options, move |window, cx| {
            window.set_window_title("Steelgum");
            updates::startup(window, cx, update_failed);
            cx.new(|cx| {
                let mut workspace = editor::ReviewWindow::new(project, cx);
                workspace.settings = settings;
                workspace.set_startup_notice(settings_notice.or(notice));
                workspace.last_project_error = last_project_error;
                if start_closed {
                    workspace.start_closed();
                }
                workspace.start_agent_bridge(cx);
                workspace.start_setup_check(cx);
                workspace.focus(window, cx);
                workspace
            })
        }) {
            *report.borrow_mut() = Some(error);
            cx.quit();
        } else {
            cx.activate(true);
        }
    });
    match startup_error.take() {
        Some(error) => Err(error).context("Steelgum could not open its review window"),
        None => Ok(()),
    }
}

pub(crate) fn packaged_player() -> Option<PathBuf> {
    let executable = env::current_exe().ok()?;
    let player = executable.with_file_name(format!("steelgum-player{}", env::consts::EXE_SUFFIX));
    player.is_file().then_some(player)
}

/// The project to open, a notice to show, and the last project if it failed to reopen.
type Startup = (
    editor::Project,
    Option<String>,
    Option<editor::recent::ProjectLoadError>,
);

fn project(arguments: &[OsString]) -> Result<Startup> {
    let explicit = match arguments {
        [] => {
            return Ok(match editor::Project::reopen() {
                Ok(reopened) => {
                    let notice = reopened.notice();
                    let project = match reopened.project {
                        Some(project) => project,
                        None => editor::Project::demo(demo()?),
                    };
                    (project, notice, reopened.failure)
                }
                Err(error) => (
                    editor::Project::demo(demo()?),
                    Some(format!(
                        "Could not reopen the last project: {}",
                        ErrorChain(error.as_ref())
                    )),
                    None,
                ),
            });
        }
        [root] => editor::Project::discover(PathBuf::from(root))?,
        [root, path] => editor::Project::open(PathBuf::from(root), PathBuf::from(path))?,
        _ => bail!("Usage: {}", cli::OPEN_USAGE),
    };
    let notice = explicit.remember().err().map(|error| {
        format!(
            "Could not remember this project: {}",
            ErrorChain(error.as_ref())
        )
    });
    Ok((explicit, notice, None))
}

fn demo() -> Result<SceneReview> {
    let before = Scene::from_json(DEMO)?;
    let after = DEMO
        .replace("\"color\": [45, 149, 236]", "\"color\": [224, 69, 81]")
        .replace("\"size\": [1.7, 1.2, 0.32]", "\"size\": [1.7, 1.6, 0.32]");
    Ok(SceneReview::new(before, Scene::from_json(&after)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_contains_the_pressure_plate_change() -> Result<()> {
        let review = demo()?;
        assert_eq!(
            review.before().object("plate").expect("sample plate").color,
            [45, 149, 236]
        );
        assert_eq!(
            review.after().object("plate").expect("sample plate").color,
            [224, 69, 81]
        );
        assert!(review.changes().iter().any(|change| change.id == "plate"));
        Ok(())
    }
}
