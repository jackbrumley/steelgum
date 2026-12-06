//! `cargo dev clean [--apply] [--budget-gb N]`: the one owner of build
//! output and worktree removal.
//!
//! The default is a dry run that lists every worktree of the repository and
//! every land and check workspace, with its target folders' size, branch
//! and state, and what `--apply` would do. `--apply` removes landed, clean,
//! unlocked worktrees, stale land and check workspaces, and any single
//! target folder over the budget. It never removes a dirty or locked
//! worktree, the main checkout, a worktree with commits not on `dev`, or a
//! worktree or target folder a running process uses ([`in_use`]), and says
//! why it kept each one. `cargo dev land` calls
//! [`after_landing`] once a branch has landed.

mod in_use;
mod inventory;
mod plan;
pub mod targets;
mod workspaces;

use std::ffi::OsString;
use std::path::Path;

use crate::land::flow::Failure;
use crate::land::process;
use crate::land::session::Places;

use inventory::{Dev, State};
use plan::{Action, DEFAULT_BUDGET_BYTES, DEV, Line, Options};
use targets::human;

pub const USAGE: &str = "       cargo dev clean [--apply] [--budget-gb N]
         lists worktrees and build output; --apply removes landed worktrees, stale land and
         check workspaces, and target folders over the budget (default 25 GB)";

const BYTES_PER_GB: u64 = 1_000_000_000;

fn parse(arguments: &[OsString]) -> Result<Options, String> {
    let mut options = Options {
        apply: false,
        budget_bytes: DEFAULT_BUDGET_BYTES,
    };
    let mut arguments = arguments.iter().map(|argument| argument.to_string_lossy());
    while let Some(argument) = arguments.next() {
        match argument.as_ref() {
            "--apply" => options.apply = true,
            "--budget-gb" => {
                let value = arguments
                    .next()
                    .ok_or("--budget-gb needs a whole number of GB")?;
                let gigabytes: u64 = value
                    .parse()
                    .ok()
                    .filter(|gigabytes| *gigabytes > 0)
                    .ok_or_else(|| {
                        format!("--budget-gb needs a positive whole number, not {value:?}")
                    })?;
                options.budget_bytes = gigabytes
                    .checked_mul(BYTES_PER_GB)
                    .ok_or_else(|| format!("--budget-gb {gigabytes} is too large"))?;
            }
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(options)
}

pub fn run(arguments: &[OsString], usage: &str) -> Result<bool, Box<dyn std::error::Error>> {
    let options = parse(arguments).map_err(|problem| format!("{problem}\n{usage}"))?;
    let places = Places::find(Path::new("."))?;
    println!(
        "{} in {} (budget {} per target folder):",
        if options.apply { "Cleaning" } else { "Dry run" },
        places.main.display(),
        human(options.budget_bytes)
    );
    let lines = plan::clean(&places.main, options, &process::System)?;
    print_lines(&lines);
    let failed = lines
        .iter()
        .any(|line| matches!(line.action, Action::Failed(_)));
    let freeing: u64 = lines.iter().map(Line::freeing).sum();
    let measured: u64 = lines
        .iter()
        .filter(|line| line.kind != plan::TARGET)
        .map(|line| line.bytes)
        .sum();
    println!("Target folders found: {}.", human(measured));
    if options.apply {
        println!("Freed {}.", human(freeing));
    } else {
        println!(
            "--apply would free {}. Nothing was removed.",
            human(freeing)
        );
    }
    Ok(!failed)
}

/// After `branch` landed: remove its worktree if it is landed, clean,
/// unlocked and not in use by a running process, then wipe the land caches' target folders over the budget.
pub fn after_landing(main: &Path, branch: &str) -> Result<Vec<Line>, Failure> {
    let options = Options {
        apply: true,
        budget_bytes: DEFAULT_BUDGET_BYTES,
    };
    let dev = Dev::read(main, DEV)?;
    let mut lines = Vec::new();
    for entry in inventory::list(main)? {
        if entry.branch.as_deref() != Some(branch) {
            continue;
        }
        let state = inventory::classify(&entry, main, &dev)?;
        let bytes = plan::measure_all(&targets::target_folders(&entry.path)?)?
            .iter()
            .sum();
        let action = match &state {
            State::Landed(reason) => plan::landed_worktree(main, &entry.path, reason, true),
            state => Action::Keep(state.reason()),
        };
        lines.push(Line {
            kind: state.label().into(),
            path: entry.path,
            branch: entry.branch,
            bytes,
            action,
        });
    }
    let places = Places::find(main)?;
    let caches = places.land_caches();
    lines.extend(plan::over_budget(
        &[caches.steelgum, caches.games],
        options,
    )?);
    Ok(lines)
}

pub fn print_lines(lines: &[Line]) {
    for line in lines {
        let (verb, reason) = match &line.action {
            Action::Keep(reason) => ("keep", reason),
            Action::Remove(reason) => ("would remove", reason),
            Action::Removed(reason) => ("removed", reason),
            Action::Failed(problem) => ("COULD NOT REMOVE", problem),
        };
        let branch = line.branch.as_deref().unwrap_or("-");
        println!(
            "  {:<9} {:>9}  {:<28} {}\n      {verb}: {reason}",
            line.kind,
            human(line.bytes),
            branch,
            line.path.display()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn a_dry_run_is_the_default_and_the_budget_is_in_gigabytes() {
        assert_eq!(
            parse(&args(&[])),
            Ok(Options {
                apply: false,
                budget_bytes: 25_000_000_000
            })
        );
        assert_eq!(
            parse(&args(&["--apply", "--budget-gb", "40"])),
            Ok(Options {
                apply: true,
                budget_bytes: 40_000_000_000
            })
        );
        for bad in [
            &["--budget-gb"][..],
            &["--budget-gb", "0"],
            &["--budget-gb", "x"],
            &["--force"],
        ] {
            assert!(parse(&args(bad)).is_err(), "{bad:?}");
        }
    }
}
