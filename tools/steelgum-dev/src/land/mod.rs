//! `cargo dev land BRANCH [--push] [--skip-verify] [--no-wait]
//! [--with-game GAME=BRANCH]` and `cargo dev land --check BRANCH`: rebase an
//! agent's branch onto `dev` in a temporary worktree, verify it and the
//! paired games, then fast-forward `dev` in the main checkout, move any
//! `--with-game` game branch after it and build the desktop app. `--check`
//! stops after verification.
//!
//! Landings take turns through the lock in `lock`, first come, first served;
//! checks run at once, each in its own worktree (`session`). The flow is the
//! state machine in `flow`; this file parses arguments, opens the session
//! and prints the summary.

pub(crate) mod claim;
mod conflicts;
pub(crate) mod flow;
mod game_advance;
mod game_audit;
pub(crate) mod games;
pub(crate) mod lock;
pub(crate) mod process;
pub(crate) mod queue;
mod repository;
pub(crate) mod session;
pub(crate) mod workspace;
pub(crate) mod worktree;

use std::ffi::OsString;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use flow::{Mode, Outcome, Request, Verification};
use game_audit::GameAudit;
use games::GameBranch;
use lock::Wait;
use repository::{Repository, Verifier, short};
use session::{Opening, Session};

pub const USAGE: &str =
    "       cargo dev land BRANCH [--push] [--skip-verify] [--no-wait] [--with-game GAME=BRANCH]...
       cargo dev land --check BRANCH [--skip-verify] [--with-game GAME=BRANCH]...
         --with-game verifies against the game's BRANCH instead of its main, and
         after dev moves fast-forwards the game's main to it (pushed with --push)";

/// A parsed command line: the landing, how it waits for the lock, and the
/// game branches that land with it.
#[derive(Debug, PartialEq)]
struct Invocation {
    request: Request,
    wait: Wait,
    game_branches: Vec<GameBranch>,
}

/// Most commits the summary lists before it counts the rest.
const LISTED_COMMITS: usize = 12;

fn parse(arguments: &[OsString]) -> Result<Invocation, String> {
    let mut branch = None;
    let mut check = false;
    let mut push = false;
    let mut verify = true;
    let mut wait = Wait::Queue;
    let mut game_branches: Vec<GameBranch> = Vec::new();
    let mut arguments = arguments.iter().map(|argument| argument.to_string_lossy());
    while let Some(argument) = arguments.next() {
        match argument.as_ref() {
            "--with-game" => {
                let value = arguments
                    .next()
                    .ok_or("--with-game needs GAME=BRANCH, such as groundsector=formats-upgrade")?;
                let choice = GameBranch::parse(&value)?;
                if game_branches
                    .iter()
                    .any(|game| game.folder == choice.folder)
                {
                    return Err(format!("--with-game names {} twice", choice.folder));
                }
                game_branches.push(choice);
            }
            "--check" => check = true,
            "--push" => push = true,
            "--no-wait" => wait = Wait::FailFast,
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
    if mode == Mode::Check && wait == Wait::FailFast {
        return Err("--check takes no lock, so it never waits; drop --no-wait".into());
    }
    Ok(Invocation {
        request: Request {
            branch,
            mode,
            verify,
        },
        wait,
        game_branches,
    })
}

pub fn run(arguments: &[OsString], usage: &str) -> Result<bool, Box<dyn std::error::Error>> {
    let Invocation {
        request,
        wait,
        game_branches,
    } = parse(arguments).map_err(|problem| format!("{problem}\n{usage}"))?;
    // Ctrl+C stops the checks, which share the terminal, and lets land
    // leave the queue, remove its worktree and release its lock on the way
    // out. SIGTERM and SIGHUP do the same.
    let interrupted = Arc::new(AtomicBool::new(false));
    ctrlc::set_handler({
        let interrupted = Arc::clone(&interrupted);
        move || interrupted.store(true, Ordering::Relaxed)
    })?;
    let session = Session::open(&Opening {
        start: Path::new("."),
        branch: &request.branch,
        mode: request.mode,
        wait,
        games: games::PAIRED_GAMES,
        game_branches: &game_branches,
        interrupted: &interrupted,
        processes: &process::System,
    })?;
    let mut git = Repository { session: &session };
    let mut checks = Verifier {
        session: &session,
        branch: request.branch.clone(),
    };
    let outcome = flow::run(&request, &mut git, &mut checks)?;
    let main = session.main.clone();
    drop(session);
    print_summary(&request, &outcome);
    if interrupted.load(Ordering::Relaxed) {
        println!("Interrupted.");
        return Ok(false);
    }
    if matches!(outcome, Outcome::Landed { .. }) && outcome.succeeded() {
        // dev has moved (and been pushed when asked): the branch's own
        // worktree and the oversized build output go.
        println!("\nCleaning up after the landing:");
        crate::clean::print_lines(&crate::clean::after_landing(&main, &request.branch)?);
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

fn print_audits(audits: &[GameAudit]) {
    for audit in audits {
        println!("{}", audit.describe());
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
        Outcome::AuditFailed { commits, audits } => {
            println!(
                "Did not land {branch}: a paired game fails this branch's game audit. \
                 dev is unchanged."
            );
            print_commits(commits);
            print_audits(audits);
        }
        Outcome::VerifyFailed { commits, log } => {
            println!("Did not land {branch}: verification failed. dev is unchanged.");
            print_commits(commits);
            println!("Log: {}", log.display());
        }
        Outcome::Checked {
            commits,
            tip,
            audits,
            verification,
        } => {
            println!(
                "{branch} rebases cleanly onto dev as {} ({} commits):",
                short(tip),
                commits.len()
            );
            print_commits(commits);
            print_audits(audits);
            println!("{}", verification_line(verification));
            println!("dev was not moved (--check).");
        }
        Outcome::Landed {
            commits,
            dev,
            audits,
            verification,
            built,
            pushed,
            games,
        } => {
            println!("Landed {branch} on dev ({} commits):", commits.len());
            print_commits(commits);
            print_audits(audits);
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
            for game in games {
                println!("{}", game.describe());
            }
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
            Ok(Invocation {
                request: Request {
                    branch: "agent/doors".into(),
                    mode: Mode::Land { push: true },
                    verify: true
                },
                wait: Wait::Queue,
                game_branches: Vec::new()
            })
        );
        assert_eq!(
            parse(&args(&["--skip-verify", "doors", "--no-wait"])),
            Ok(Invocation {
                request: Request {
                    branch: "doors".into(),
                    mode: Mode::Land { push: false },
                    verify: false
                },
                wait: Wait::FailFast,
                game_branches: Vec::new()
            })
        );
    }

    #[test]
    fn parses_a_check() {
        assert_eq!(
            parse(&args(&["--check", "doors"])),
            Ok(Invocation {
                request: Request {
                    branch: "doors".into(),
                    mode: Mode::Check,
                    verify: true
                },
                wait: Wait::Queue,
                game_branches: Vec::new()
            })
        );
        assert!(
            parse(&args(&["--check", "--no-wait", "doors"]))
                .unwrap_err()
                .contains("never waits")
        );
    }

    #[test]
    fn parses_game_branches() {
        let parsed = parse(&args(&[
            "--check",
            "formats",
            "--with-game",
            "groundsector=formats-upgrade",
        ]))
        .unwrap();
        assert_eq!(
            parsed.game_branches,
            [GameBranch {
                folder: "groundsector".into(),
                branch: "formats-upgrade".into()
            }]
        );
        assert!(parse(&args(&["a", "--with-game"])).is_err());
        assert!(parse(&args(&["a", "--with-game", "groundsector"])).is_err());
        let twice = ["a", "--with-game", "g=x", "--with-game", "g=y"];
        assert_eq!(
            parse(&args(&twice)),
            Err("--with-game names g twice".into())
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
