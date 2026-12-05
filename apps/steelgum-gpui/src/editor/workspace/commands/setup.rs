//! The setup check's commands: check again, the problems window, Settings →
//! Setup, and the person's choices about each dependency. The window's
//! buttons and agents run the same operations.

use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};
use serde_json::Value;
use steelgum::dependencies::DependencyId;

use super::table::text;
use super::{Argument, Arguments, Command};

const DEPENDENCY: Argument = Argument {
    name: "dependency",
    required: true,
    description: "A dependency ID from the setup report in steelgum_status: git, gpu_driver, rustup, cargo, alsa, blender or sccache.",
};

pub(super) static COMMANDS: &[Command] = &[
    Command::new(
        "setup.check",
        "Setup: Check Again",
        |view| {
            view.setup
                .check
                .is_checking()
                .then_some("The setup check is running")
        },
        |view, _, _, cx| {
            view.check_setup_again(cx);
            Ok(())
        },
    ),
    Command::new(
        "setup.open",
        "Settings: Setup",
        |_| None,
        |view, _, _, cx| {
            view.open_setup_page(cx);
            Ok(())
        },
    ),
    Command::new(
        "setup.show_problems",
        "Setup: Show Problems",
        |view| {
            view.setup
                .check
                .is_open()
                .then_some("The problems window is open")
        },
        |view, _, _, cx| {
            view.show_setup_problems(cx);
            Ok(())
        },
    ),
    Command::new(
        "setup.close_problems",
        "Setup: Close Problems",
        |view| {
            (!view.setup.check.is_open()).then_some("The problems window is closed")
        },
        |view, _, _, cx| {
            view.close_setup_problems(cx);
            Ok(())
        },
    ),
    Command::new(
        "setup.dismiss",
        "Setup: Don't Show Again Until Needed",
        |_| None,
        |view, arguments, _, cx| view.dismiss_dependency(dependency(arguments)?, cx),
    )
    .arguments(&[DEPENDENCY]),
    Command::new(
        "setup.remind",
        "Setup: Show at Launch Again",
        |_| None,
        |view, arguments, _, cx| view.remind_dependency(dependency(arguments)?, cx),
    )
    .arguments(&[DEPENDENCY]),
    Command::new(
        "setup.set_path",
        "Setup: Set Path",
        |_| None,
        |view, arguments, _, cx| {
            let path = text(arguments, "path")?.context("path is required")?;
            view.set_dependency_path(dependency(arguments)?, Some(PathBuf::from(path)), cx)
        },
    )
    .arguments(&[
        DEPENDENCY,
        Argument {
            name: "path",
            required: true,
            description: "The absolute path of the dependency's program, or of its .pc file for a library.",
        },
    ]),
    Command::new(
        "setup.clear_path",
        "Setup: Search for It Again",
        |_| None,
        |view, arguments, _, cx| view.set_dependency_path(dependency(arguments)?, None, cx),
    )
    .arguments(&[DEPENDENCY]),
    Command::new(
        "setup.copy_command",
        "Setup: Copy Install Command",
        |view| {
            view.setup
                .check
                .report()
                .is_none()
                .then_some("No setup check has finished")
        },
        |view, arguments, _, cx| {
            let index = match arguments.get("index") {
                Some(Value::Number(number)) => number
                    .as_u64()
                    .and_then(|index| usize::try_from(index).ok())
                    .context("index must be a whole number from 0")?,
                _ => bail!("index must be a whole number from 0."),
            };
            view.copy_install_command(dependency(arguments)?, index, cx)
        },
    )
    .arguments(&[
        DEPENDENCY,
        Argument {
            name: "index",
            required: true,
            description: "The position in the dependency's install.commands in the setup report, 0 for the first.",
        },
    ]),
];

fn dependency(arguments: &Arguments) -> Result<DependencyId> {
    let name = text(arguments, "dependency")?.context("dependency is required")?;
    DependencyId::parse(name).with_context(|| {
        format!("{name} is not a dependency. The setup report in steelgum_status lists their IDs.")
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui::{AppContext, Entity, HeadlessAppContext};
    use gpui_wgpu::CosmicTextSystem;
    use serde_json::{Value, json};
    use steelgum::dependencies::DependencyId;

    use super::super::{all, find};
    use crate::editor::{Project, ReviewWindow};

    fn run(
        app: &mut HeadlessAppContext,
        view: &Entity<ReviewWindow>,
        id: &str,
        arguments: Value,
    ) -> anyhow::Result<Value> {
        let arguments = serde_json::from_value(arguments)?;
        app.update(|cx| {
            view.update(cx, |view, cx| {
                view.agent_run_command(id, &arguments, None, cx)
            })
        })
    }

    #[test]
    fn every_setup_action_is_a_registered_command() {
        for id in [
            "setup.check",
            "setup.open",
            "setup.show_problems",
            "setup.close_problems",
            "setup.dismiss",
            "setup.remind",
            "setup.set_path",
            "setup.clear_path",
            "setup.copy_command",
        ] {
            assert!(find(id).is_ok(), "{id} is registered");
        }
        assert!(all().any(|command| command.id == "setup.open" && command.takes_no_input()));
        assert!(!find("setup.set_path").unwrap().takes_no_input());
    }

    #[test]
    fn choices_are_saved_and_required_ones_cannot_be_dismissed() -> anyhow::Result<()> {
        let mut app = HeadlessAppContext::new(Arc::new(CosmicTextSystem::new("sans-serif")));
        let view = app.new(|cx| ReviewWindow::new(Project::demo(crate::demo().unwrap()), cx));
        let refused = run(
            &mut app,
            &view,
            "setup.dismiss",
            json!({"dependency": "git"}),
        )
        .expect_err("Git is required");
        assert!(refused.to_string().contains("Git is required"), "{refused}");
        let unknown = run(
            &mut app,
            &view,
            "setup.dismiss",
            json!({"dependency": "maya"}),
        )
        .expect_err("not a dependency");
        assert!(
            unknown.to_string().contains("maya is not a dependency"),
            "{unknown}"
        );
        run(
            &mut app,
            &view,
            "setup.dismiss",
            json!({"dependency": "blender"}),
        )?;
        let dismissed = app.update(|cx| view.read(cx).settings.setup.dismissed.clone());
        assert!(dismissed.contains(&DependencyId::Blender));
        let saved = crate::settings::Settings::setup(&crate::settings::Settings::path()?)?;
        assert!(saved.dismissed.contains(&DependencyId::Blender));
        run(
            &mut app,
            &view,
            "setup.remind",
            json!({"dependency": "blender"}),
        )?;
        assert!(app.update(|cx| view.read(cx).settings.setup.dismissed.is_empty()));
        let relative = run(
            &mut app,
            &view,
            "setup.set_path",
            json!({"dependency": "blender", "path": "blender"}),
        )
        .expect_err("a relative path");
        assert!(
            relative.to_string().contains("not an absolute path"),
            "{relative}"
        );
        let status = app.update(|cx| view.read(cx).agent_setup());
        assert_eq!(status["dismissed"], json!([]));
        assert_eq!(status["problems_window_open"], false);
        Ok(())
    }
}
