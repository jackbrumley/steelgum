//! `cargo dev land BRANCH [--push] [--skip-verify]` and
//! `cargo dev land --check BRANCH`: rebase an agent's branch onto `dev` in a
//! temporary worktree, verify it, then fast-forward `dev` in the main
//! checkout and build the desktop app. `--check` stops after verification.
//!
//! The flow is the state machine in `flow`; this file parses arguments,
//! opens the session and prints the summary.

mod conflicts;
mod flow;
mod repository;
mod session;

use std::ffi::OsString;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use flow::{Mode, Outcome, Request, Verification};
use repository::{Repository, Verifier, short};
use session::Session;

pub const USAGE: &str = "       cargo dev land BRANCH [--push] [--skip-verify]
       cargo dev land --check BRANCH [--skip-verify]";

/// Most commits the summary lists before it counts the rest.
const LISTED_COMMITS: usize = 12;

fn parse(arguments: &[OsString]) -> Result<Request, String> {
    let mut branch = None;
    let mut check = false;
    let mut push = false;
    let mut verify = true;
    for argument in arguments {
        match argument.to_string_lossy().as_ref() {
            "--check" => check = true,
            "--push" => push = true,
            "--skip-verify" => verify = false,
            flag if flag.starts_with('-') => return Err(format!("unknown option {flag}")),
            name => {
                if branch.replace(name.to_owned()).is_some() {
                    return Err("name one branch to land".into());
                }
            }
        }
    }
    let branch = branch.ok_or("name the branch to land")?;
    let mode = match (check, push) {
        (true, true) => return Err("--check never moves dev, so it cannot --push".into()),
        (true, false) => Mode::Check,
        (false, push) => Mode::Land { push },
    };
    Ok(Request {
        branch,
        mode,
        verify,
    })
}

pub fn run(arguments: &[OsString], usage: &str) -> Result<bool, Box<dyn std::error::Error>> {
    let request = parse(arguments).map_err(|problem| format!("{problem}\n{usage}"))?;
    // Ctrl+C stops the checks, which share the terminal, and lets land
    // remove its worktree and release its lock on the way out.
    let interrupted = Arc::new(AtomicBool::new(false));
    ctrlc::set_handler({
        let interrupted = Arc::clone(&interrupted);
        move || interrupted.store(true, Ordering::Relaxed)
    })?;
    let session = Session::open()?;
    let mut git = Repository { session: &session };
    let mut checks = Verifier {
        session: &session,
        branch: request.branch.clone(),
    };
    let outcome = flow::run(&request, &mut git, &mut checks)?;
    drop(session);
    print_summary(&request, &outcome);
    if interrupted.load(Ordering::Relaxed) {
        println!("Interrupted.");
        return Ok(false);
    }
    Ok(outcome.succeeded())
}

fn print_commits(commits: &[String]) {
    for commit in commits.iter().take(LISTED_COMMITS) {
        println!("  {commit}");
    }
    if commits.len() > LISTED_COMMITS {
        println!("  …and {} more", commits.len() - LISTED_COMMITS);
    }
}

fn verification_line(verification: &Verification) -> String {
    match verification {
        Verification::Passed { log } => format!("Verify: passed. Log: {}", log.display()),
        Verification::Skipped => "Verify: skipped (--skip-verify).".into(),
    }
}

fn print_summary(request: &Request, outcome: &Outcome) {
    let branch = &request.branch;
    println!();
    match outcome {
        Outcome::Refused(reason) => println!("Did not land {branch}. {reason}"),
        Outcome::NothingToLand { dev } => {
            println!(
                "{branch} is already on dev ({}). Nothing to land.",
                short(dev)
            );
        }
        Outcome::Conflict(report) => println!("Did not land {branch}.\n{report}"),
        Outcome::VerifyFailed { commits, log } => {
            println!("Did not land {branch}: verification failed. dev is unchanged.");
            print_commits(commits);
            println!("Log: {}", log.display());
        }
        Outcome::Checked {
            commits,
            tip,
            verification,
        } => {
            println!(
                "{branch} rebases cleanly onto dev as {} ({} commits):",
                short(tip),
                commits.len()
            );
            print_commits(commits);
            println!("{}", verification_line(verification));
            println!("dev was not moved (--check).");
        }
        Outcome::Landed {
            commits,
            dev,
            verification,
            built,
            pushed,
        } => {
            println!("Landed {branch} on dev ({} commits):", commits.len());
            print_commits(commits);
            println!("{}", verification_line(verification));
            if *built {
                println!("Desktop build: passed.");
            } else {
                println!(
                    "Desktop build: FAILED in the main checkout. dev has moved; fix it on dev."
                );
            }
            let push = match (pushed, request.mode) {
                (true, _) => "pushed to origin",
                (false, Mode::Land { push: true }) => "not pushed, because the build failed",
                _ => "not pushed; run again with --push or `git push origin dev`",
            };
            println!("dev is now {} ({push}).", short(dev));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn parses_a_landing() {
        assert_eq!(
            parse(&args(&["agent/doors", "--push"])),
            Ok(Request {
                branch: "agent/doors".into(),
                mode: Mode::Land { push: true },
                verify: true
            })
        );
        assert_eq!(
            parse(&args(&["--skip-verify", "doors"])),
            Ok(Request {
                branch: "doors".into(),
                mode: Mode::Land { push: false },
                verify: false
            })
        );
    }

    #[test]
    fn parses_a_check() {
        assert_eq!(
            parse(&args(&["--check", "doors"])),
            Ok(Request {
                branch: "doors".into(),
                mode: Mode::Check,
                verify: true
            })
        );
    }

    #[test]
    fn rejects_bad_arguments() {
        assert_eq!(parse(&args(&[])), Err("name the branch to land".into()));
        assert_eq!(
            parse(&args(&["a", "b"])),
            Err("name one branch to land".into())
        );
        assert_eq!(
            parse(&args(&["--force", "a"])),
            Err("unknown option --force".into())
        );
        assert!(
            parse(&args(&["--check", "--push", "a"]))
                .unwrap_err()
                .contains("cannot --push")
        );
    }
}
