//! Commands that open or switch the window's project. An agent may run them
//! only when Settings → Agent Access allows it, so a window left with no
//! project can be recovered without a person at the folder picker.

use std::path::PathBuf;

use anyhow::{Context as _, Result, bail, ensure};
use serde_json::Value;

use super::table::text;
use super::{Argument, Arguments, Command};
use crate::editor::ReviewWindow;
use crate::editor::projects::ProjectAction;

pub(super) static COMMANDS: &[Command] = &[
    Command::new(
        super::OPEN_PROJECT_COMMAND,
        "Open Project Folder",
        ReviewWindow::project_switch_blocked,
        |view, arguments, _, cx| {
            let path = folder(text(arguments, "path")?.context("path is required")?)?;
            view.open_project_for_command(ProjectAction::Path(path), cx)
        },
    )
    .arguments(&[Argument {
        name: "path",
        required: true,
        description: "The absolute path of a project folder, with a steelgum.json or a supported scene.",
    }])
    .switches_project(),
    Command::new(
        "project.open_recent",
        "Open Recent Project",
        ReviewWindow::project_switch_blocked,
        |view, arguments, _, cx| {
            view.projects.read_recent();
            let index = index(arguments)?;
            let recent = &view.projects.recent;
            let Some(entry) = recent.get(index) else {
                bail!(
                    "There is no recent project {index}. The window lists {} under recent_projects.",
                    recent.len()
                );
            };
            let entry = entry.clone();
            view.open_project_for_command(ProjectAction::Recent(entry), cx)
        },
    )
    .arguments(&[Argument {
        name: "index",
        required: true,
        description: "The position in the window state's recent_projects, 0 for the most recent.",
    }])
    .switches_project(),
    Command::new(
        "project.open_example",
        "Open Door Game Example",
        ReviewWindow::project_switch_blocked,
        |view, _, _, cx| view.open_project_for_command(ProjectAction::Example, cx),
    )
    .switches_project(),
    Command::new(
        "project.upgrade",
        "Upgrade Project Files",
        ReviewWindow::project_switch_blocked,
        |view, arguments, _, cx| {
            let path = text(arguments, "path")?.map(folder).transpose()?;
            let dry_run = match arguments.get("dry_run") {
                None => false,
                Some(Value::Bool(dry_run)) => *dry_run,
                Some(_) => bail!("dry_run must be true or false."),
            };
            view.upgrade_project_files(path, dry_run, cx)
        },
    )
    .arguments(&[
        Argument {
            name: "path",
            required: false,
            description: "The absolute path of the project folder. Without it, the project that last failed to load, or else the open project.",
        },
        Argument {
            name: "dry_run",
            required: false,
            description: "List what would change without writing. Defaults to false.",
        },
    ])
    .switches_project(),
];

fn folder(path: &str) -> Result<PathBuf> {
    let path = PathBuf::from(path);
    ensure!(
        path.is_absolute(),
        "path must be absolute: {}",
        path.display()
    );
    ensure!(
        path.is_dir(),
        "{} is not a folder on this computer.",
        path.display()
    );
    Ok(path)
}

fn index(arguments: &Arguments) -> Result<usize> {
    match arguments.get("index") {
        Some(Value::Number(number)) => number
            .as_u64()
            .and_then(|index| usize::try_from(index).ok())
            .context("index must be a whole number from 0"),
        _ => bail!("index must be a whole number from 0."),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use gpui::{AppContext, Entity, HeadlessAppContext};
    use gpui_wgpu::CosmicTextSystem;
    use serde_json::{Value, json};

    use super::super::PROJECT_SWITCH_OFF;
    use crate::editor::{Project, ReviewWindow, starter};

    fn run(
        app: &mut HeadlessAppContext,
        view: &Entity<ReviewWindow>,
        id: &str,
        arguments: Value,
    ) -> anyhow::Result<Value> {
        let arguments = serde_json::from_value(arguments).unwrap();
        app.update(|cx| {
            view.update(cx, |view, cx| {
                view.agent_run_command(id, &arguments, None, cx)
            })
        })
    }

    fn command(listed: &Value, id: &str) -> Value {
        listed["commands"]
            .as_array()
            .unwrap()
            .iter()
            .find(|command| command["id"] == id)
            .unwrap()
            .clone()
    }

    #[test]
    fn agents_open_a_project_into_an_empty_window_only_when_allowed() -> anyhow::Result<()> {
        let parent = tempfile::tempdir()?;
        let created = starter::create(parent.path().to_owned(), "Recovered")?;
        let root = created.repo.clone();
        let mut app = HeadlessAppContext::new(Arc::new(CosmicTextSystem::new("sans-serif")));
        let view = app.new(|cx| {
            let mut view = ReviewWindow::new(Project::demo(crate::demo().unwrap()), cx);
            view.start_closed();
            view
        });
        let listed = app.update(|cx| view.read(cx).agent_commands());
        assert_eq!(
            command(&listed, "panel.objects")["disabled_reason"],
            "No project is open"
        );
        let open = command(&listed, "project.open");
        assert_eq!(open["enabled"], false);
        assert_eq!(open["disabled_reason"], PROJECT_SWITCH_OFF);
        assert_eq!(
            command(&listed, "panel.settings")["disabled_reason"],
            Value::Null
        );

        let path = json!({"path": root});
        let refused = run(&mut app, &view, "project.open", path.clone()).unwrap_err();
        assert_eq!(refused.to_string(), PROJECT_SWITCH_OFF);

        app.update(|cx| view.update(cx, |view, _| view.settings.agents.open_projects = true));
        for (arguments, issue) in [
            (json!({"path": "relative/folder"}), "absolute"),
            (json!({"path": root.join("missing")}), "not a folder"),
        ] {
            let error = run(&mut app, &view, "project.open", arguments).unwrap_err();
            assert!(error.to_string().contains(issue), "{error}");
        }
        for (index, issue) in [
            (json!(9999), "no recent project 9999"),
            (json!("0"), "whole number"),
        ] {
            let error = run(
                &mut app,
                &view,
                "project.open_recent",
                json!({"index": index}),
            )
            .unwrap_err();
            assert!(error.to_string().contains(issue), "{error}");
        }

        let opened = run(&mut app, &view, "project.open", path)?;
        assert_eq!(opened["state"]["busy"], true);
        let started = Instant::now();
        while app.update(|cx| view.read(cx).loading) {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "project did not load"
            );
            app.run_until_parked();
            std::thread::sleep(Duration::from_millis(10));
        }
        app.update(|cx| {
            let view = view.read(cx);
            assert!(!view.projects.closed, "{:?}", view.status);
            let (opened_root, _) = view.project.source.as_ref().unwrap();
            assert_eq!(opened_root, &root.canonicalize().unwrap());
        });
        Ok(())
    }
}
