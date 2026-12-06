//! The `steelgum` command line. One table owns each command's flags, usage
//! line and handler, so `--help`, dispatch and the capability coverage test
//! read the same list.

use std::ffi::OsString;

use anyhow::{Context as _, Result, bail};

use crate::{
    asset_import, capabilities, documents_cli, editor, files_cli, live_bridge, mcp_supervisor,
    recipes, references_cli, setup, studio, updates, upgrade_cli,
};

pub(crate) const OPEN_USAGE: &str = "steelgum [WORKTREE [SCENE_PATH_RELATIVE_TO_ROOT]]";

pub(crate) struct CliCommand {
    /// The flags that start the command. The first is its name.
    pub(crate) flags: &'static [&'static str],
    /// The `--help` line, or `None` for a command only Steelgum itself runs.
    usage: Option<&'static str>,
    /// Runs with the whole command line, the flag included.
    run: fn(&[OsString]) -> Result<()>,
}

impl CliCommand {
    /// The command's name, for the capability index.
    pub(crate) fn name(&self) -> &'static str {
        self.flags[0]
    }

    /// The `--help` line, for the capability index.
    pub(crate) fn usage(&self) -> Option<&'static str> {
        self.usage
    }
}

pub(crate) static COMMANDS: &[CliCommand] = &[
    CliCommand {
        flags: &["--help", "-h"],
        usage: None,
        run: |_| {
            print_help();
            Ok(())
        },
    },
    CliCommand {
        flags: &["--agent"],
        usage: Some("steelgum --agent --help"),
        run: |arguments| editor::agent::run(&arguments[1..]),
    },
    CliCommand {
        flags: &["--live"],
        usage: Some("steelgum --live --help"),
        run: |arguments| live_bridge::cli::run_cli(&arguments[1..]),
    },
    CliCommand {
        flags: &["--mcp"],
        usage: Some("steelgum --mcp [--project PATH] [--engine-worktree PATH]"),
        run: |arguments| mcp_supervisor::run(&arguments[1..]),
    },
    CliCommand {
        flags: &[references_cli::FIND_FLAG],
        usage: Some(
            "steelgum --find-references [--project PATH] [--kind KIND] [--scene PATH] [--json] ID|UUID",
        ),
        run: |arguments| references_cli::run_find(&arguments[1..]),
    },
    CliCommand {
        flags: &[references_cli::RENAME_FLAG],
        usage: Some(
            "steelgum --rename-id [--project PATH] [--scene PATH] [--dry-run] [--allow-code-references] [--json] object|material FROM|UUID TO",
        ),
        run: |arguments| references_cli::run_rename(&arguments[1..]),
    },
    CliCommand {
        flags: &[documents_cli::EDIT_FLAG],
        usage: Some(documents_cli::EDIT_USAGE),
        run: |arguments| documents_cli::run_edit(&arguments[1..]),
    },
    CliCommand {
        flags: &[files_cli::ADOPT_FLAG],
        usage: Some(files_cli::ADOPT_USAGE),
        run: |arguments| files_cli::run_adopt(&arguments[1..]),
    },
    CliCommand {
        flags: &[upgrade_cli::UPGRADE_FLAG],
        usage: Some(upgrade_cli::UPGRADE_USAGE),
        run: |arguments| upgrade_cli::run_upgrade(&arguments[1..]),
    },
    CliCommand {
        flags: &["--version", "-V"],
        usage: Some("steelgum --version"),
        run: |arguments| updates::print_version(&arguments[1..]),
    },
    CliCommand {
        flags: &["--check-updates"],
        usage: Some("steelgum --check-updates"),
        run: |arguments| updates::check_cli(&arguments[1..]),
    },
    CliCommand {
        flags: &["--update"],
        usage: Some("steelgum --update"),
        run: |arguments| updates::update_cli(&arguments[1..]),
    },
    CliCommand {
        flags: &[setup::CLI_FLAG],
        usage: Some(setup::CLI_USAGE),
        run: |arguments| setup::run_cli(&arguments[1..]),
    },
    CliCommand {
        flags: &[studio::inspect::CLI_FLAG],
        usage: Some("steelgum --inspect-asset MODEL.glb [--joints-only] [--joint NAME]"),
        run: |arguments| studio::inspect::run_cli(&arguments[1..]),
    },
    CliCommand {
        flags: &[capabilities::CLI_FLAG],
        usage: Some(capabilities::USAGE),
        run: |arguments| capabilities::run_cli(&arguments[1..]),
    },
    CliCommand {
        flags: &[asset_import::CLI_FLAG],
        usage: Some(asset_import::USAGE),
        run: |arguments| asset_import::run_cli(&arguments[1..]),
    },
    CliCommand {
        flags: &[studio::rebuild_skeleton::CLI_FLAG],
        usage: Some(
            "steelgum --rebuild-skeleton ASSET.glb --skeleton REFERENCE.glb (--output OUT.glb [--overwrite] | --dry-run)",
        ),
        run: |arguments| studio::rebuild_skeleton::run_cli(&arguments[1..]),
    },
    CliCommand {
        flags: &[recipes::CLI_FLAG],
        usage: Some(recipes::USAGE),
        run: |arguments| recipes::run_cli(&arguments[1..]),
    },
    CliCommand {
        flags: &[studio::animation::CLI_FLAG],
        usage: Some("steelgum --animation-strip [--project PATH] REQUEST.json OUT_DIR"),
        run: |arguments| studio::animation::run_cli(&arguments[1..]),
    },
    CliCommand {
        flags: &[studio::animation::JOB_FLAG],
        usage: None,
        run: |arguments| studio::animation::run_job(&arguments[1..]),
    },
    CliCommand {
        flags: &[studio::JOB_FLAG],
        usage: None,
        run: |arguments| studio::run_job(&arguments[1..]),
    },
    CliCommand {
        flags: &["--scene", "--capture"],
        usage: Some("steelgum [--scene PATH] [--capture PATH]"),
        run: run_packaged_player,
    },
];

/// Run the command the first argument names, or `None` to open the window.
pub(crate) fn dispatch(arguments: &[OsString]) -> Option<Result<()>> {
    let first = arguments.first()?;
    let command = COMMANDS
        .iter()
        .find(|command| command.flags.iter().any(|flag| first == flag))?;
    Some((command.run)(arguments))
}

fn print_help() {
    println!("Usage: {OPEN_USAGE}");
    for usage in COMMANDS.iter().filter_map(|command| command.usage) {
        println!("       {usage}");
    }
}

/// `--scene` and `--capture` run the bundled player that ships beside the
/// packaged workspace.
fn run_packaged_player(arguments: &[OsString]) -> Result<()> {
    let player = crate::packaged_player().context(
        "Run the packaged workspace or use the Door Game Bevy runner for --scene and --capture",
    )?;
    let status = std::process::Command::new(player)
        .args(arguments)
        .status()?;
    if !status.success() {
        bail!("The bundled player exited with {status}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn flags_name_one_command_each() {
        let mut seen = HashSet::new();
        for command in COMMANDS {
            for flag in command.flags {
                assert!(seen.insert(*flag), "{flag} names two commands");
                assert!(flag.starts_with('-'), "{flag} is not a flag");
            }
        }
        assert!(dispatch(&[]).is_none());
        assert!(dispatch(&[OsString::from("../game")]).is_none());
    }
}
